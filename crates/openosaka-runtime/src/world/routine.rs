//! Per-profile continuity for unseeded modern play, independent of progress and presentation.

use openosaka_content::ContentStore;
use openosaka_sim::{
    Tables,
    original::DAY_SECONDS,
    scheduler::INTERVAL_MS,
    simulation::{Owed, RoutineError, Simulation},
    world::WorldClock,
};

use super::localtime::{self, now_ms};
use crate::persistence::{ProfileStore, StoreError};

/// First bytes of a routine file.
const MAGIC: &[u8; 8] = b"OSAKART\0";
/// Layout version of the routine file, including its checkpoint image. Newer versions are preserved by [`future`].
const VERSION: u32 = 5;
/// Length of [`MAGIC`].
const MAGIC_LEN: usize = MAGIC.len();
/// Length of the magic and the version: all a reader needs to tell a newer file from a damaged one.
const PREFIX_LEN: usize = MAGIC_LEN + size_of::<u32>();
/// End of the content identity hash that follows the prefix.
const IDENTITY_END: usize = PREFIX_LEN + blake3::OUT_LEN;
/// End of the hash of the save the routine belongs to.
const SAVE_HASH_END: usize = IDENTITY_END + blake3::OUT_LEN;
/// End of the wall-clock time (milliseconds) the routine was closed at.
const CLOSED_END: usize = SAVE_HASH_END + size_of::<u64>();
/// End of the game-day seconds at that time.
const SECONDS_END: usize = CLOSED_END + size_of::<f32>();
/// Length of the fixed header. What she owes follows it, after its length, then the simulation's routine image; a
/// checksum of everything before closes the file.
const HEADER_LEN: usize = SECONDS_END;
/// End of the length of what she owes.
const OWED_START: usize = HEADER_LEN + size_of::<u32>();
/// Bound catch-up to two game hours (about 3,600 normal simulation updates with no presentation).
const MAX_SECONDS: f64 = 7200.0;
/// Largest content manifest or build record read to identify the content.
const MAX_IDENTITY_FILE: u64 = 16 << 20;

/// How the game day of a run starts: from the previous routine of the profile when it matches, or from the local time
/// of day with a recent history simulated before it.
pub(super) struct Launch {
    /// Identity of this build and content: a routine of another identity is rebuilt.
    identity: blake3::Hash,
    /// Wall-clock time of the launch, milliseconds since the Unix epoch.
    now_ms: u64,
    /// Local time of day at the launch, in game-day seconds.
    local_seconds: f32,
    /// The previous run's routine, when it matches this save and identity.
    former: Option<Record>,
    /// Whether this run may write the routine back (`false` when a newer version's file is preserved).
    writable: bool,
}

/// A routine read back from the profile.
struct Record {
    /// Wall-clock time the previous run closed at, milliseconds since the Unix epoch.
    closed_ms: u64,
    /// Game-day seconds then.
    seconds: f32,
    /// What she owed then ([`Simulation::owed_image`]), which waits however long she was away.
    owed: Vec<u8>,
    /// The simulation's routine image; empty when the run closed with a transaction in flight (see
    /// [`Publisher::publish`]), which keeps only the clock anchor.
    image: Vec<u8>,
}

impl Record {
    /// The game-day seconds and the real seconds elapsed at wall-clock time `now_ms`; time never runs backwards.
    fn target_at(&self, now_ms: u64) -> (f32, f64) {
        let elapsed = now_ms.saturating_sub(self.closed_ms) as f64 / 1000.0;
        (add_seconds(self.seconds, elapsed), elapsed)
    }
}

impl Launch {
    /// Reads the routine the profile kept and decides how this run may use it. `initialize` drops a matching routine
    /// (the progression it belonged to is being reset). `None` when the content cannot be identified.
    pub(super) fn open(content: &ContentStore, store: &ProfileStore, hirahira: bool, initialize: bool) -> Option<Self> {
        let identity = match identity(content, hirahira) {
            Ok(identity) => identity,
            Err(error) => {
                crate::warning!("saves", "could not identify content for routine continuity: {error}");
                return None;
            }
        };
        let (former, writable) = match store.read_routine() {
            Ok(Some(bytes)) if future(&bytes) => {
                crate::warning!("saves", "preserving a routine written by a newer version");
                (None, false)
            }
            Ok(Some(_)) if initialize => (None, true),
            Ok(Some(bytes)) => {
                let record = store.current_image().and_then(|save| decode(bytes, &identity, &save));
                if record.is_none() {
                    crate::warning!(
                        "saves",
                        "previous routine does not match this save or content; rebuilding the routine"
                    );
                }
                (record, true)
            }
            Ok(None) => (None, true),
            Err(error) => {
                crate::warning!("saves", "could not read saved routine: {error}");
                let writable = store
                    .routine_prefix(PREFIX_LEN as u64)
                    .is_ok_and(|prefix| !prefix.is_some_and(|bytes| future(&bytes)));
                (None, writable)
            }
        };
        let now_ms = now_ms();
        Some(Self { identity, now_ms, local_seconds: localtime::at(now_ms).seconds, former, writable })
    }

    /// The writer for the end of the run, when this run may write the routine.
    pub(super) fn publisher(&self) -> Option<Publisher> {
        self.writable.then_some(Publisher(self.identity))
    }

    /// Builds the simulation of the run: resumed from the previous routine when it is recent enough, else started
    /// [`MAX_SECONDS`] of game time before the target clock and stepped up to it without presenting.
    pub(super) fn start<'a, E>(
        &self,
        tables: &Tables<'_>,
        mut build: impl FnMut(Option<f32>) -> Result<Simulation<'a>, E>,
    ) -> Result<Simulation<'a>, E>
    where
        E: From<openosaka_sim::simulation::SimulationError>,
    {
        let (target, elapsed) =
            self.former.as_ref().map_or((self.local_seconds, MAX_SECONDS), |record| record.target_at(self.now_ms));
        let mut resumed = None;
        if elapsed <= MAX_SECONDS
            && let Some(record) = &self.former
            && !record.image.is_empty()
        {
            let mut sim = build(None)?;
            match sim.restore_routine(&record.image) {
                Ok(()) => resumed = Some(sim),
                Err(error) => crate::warning!("saves", "could not resume previous routine: {error}"),
            }
        }
        let (mut sim, seconds) = match resumed {
            Some(sim) => (sim, elapsed),
            None => (build(Some(add_seconds(target, -MAX_SECONDS)))?, MAX_SECONDS),
        };
        // The catch-up runs without what she owes, so that it is not spent on time nobody sees. A resumed image holds
        // it too, and the record has it apart for the runs that resume none.
        drop(sim.take_owed());
        let owed = self.former.as_ref().map_or_else(Owed::default, |record| {
            sim.read_owed(&record.owed).unwrap_or_else(|error| {
                crate::warning!("saves", "could not read what was waiting from the previous routine: {error}");
                Owed::default()
            })
        });
        // One update advances the clock by `WorldClock::of(tables).ratio` game seconds at normal speed, which is the
        // `quantum` here. Advance whole callbacks, then align the sub-callback remainder without running a truncated
        // actor update or changing the supplier phase.
        let quantum = f64::from(WorldClock::of(tables).ratio) * f64::from(INTERVAL_MS) / 1000.0;
        for _ in 0..(seconds / quantum).floor() as u32 {
            sim.step_routine(INTERVAL_MS)?;
        }
        if seconds > 0.0 {
            sim.set_world_seconds(target);
        }
        sim.begin_observed_routine(owed);
        Ok(sim)
    }
}

/// Writes the routine of a run back at its end.
pub(super) struct Publisher(blake3::Hash);

impl Publisher {
    /// Writes the routine next to the save: what she owes and the simulation's image, or only what she owes and the clock
    /// anchor when a transaction was in flight. A failure is a `warning:`.
    pub(super) fn publish(&self, store: &mut ProfileStore, sim: &Simulation<'_>) {
        let Some(save) = store.current_image() else { return };
        let images = sim.owed_image().and_then(|owed| match sim.routine_image() {
            Ok(image) => Ok((owed, image)),
            // If an offer, a consumable or the ending was in flight, keep the clock anchor but do not resume
            // the transaction. Start a new recent routine around that clock at the next visit.
            Err(RoutineError::UnsafeChain) => Ok((owed, Vec::new())),
            Err(error) => Err(error),
        });
        let result = match images {
            Ok((owed, image)) => {
                store.write_routine(&encode(&self.0, &save, now_ms(), sim.clock().seconds, &owed, &image))
            }
            Err(error) => {
                crate::warning!("saves", "routine cannot be resumed: {error}");
                store.invalidate_routine()
            }
        };
        if let Err(error) = result {
            crate::warning!("saves", "could not preserve routine: {error}");
        }
    }
}

/// Drops the routine of a profile whose progression was just reset, unless a newer version wrote it.
pub(super) fn invalidate_after_initialize(store: &mut ProfileStore) -> Result<(), StoreError> {
    match store.routine_prefix(PREFIX_LEN as u64)? {
        Some(bytes) if !future(&bytes) => store.invalidate_routine(),
        _ => Ok(()),
    }
}

/// Hash of what a routine depends on besides the save: this build, the hirahira setting and the manifest (and, for a
/// mod layer, the build record) of every content root.
fn identity(content: &ContentStore, hirahira: bool) -> std::io::Result<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    for entry in [env!("CARGO_PKG_VERSION"), env!("OPENOSAKA_COMMIT"), env!("OPENOSAKA_TARGET")] {
        hash.update(entry.as_bytes());
        hash.update(&[0]);
    }
    hash.update(&[u8::from(hirahira)]);
    for (index, root) in content.roots().iter().enumerate() {
        for name in [openosaka_content::CONTENT_MANIFEST_FILE]
            .into_iter()
            .chain((index != 0).then_some(openosaka_content::BUILD_RECORD_FILE))
        {
            let bytes = openosaka_core::fs::read_bounded(&root.join(name), MAX_IDENTITY_FILE)?;
            hash.update(blake3::hash(&bytes).as_bytes());
        }
    }
    Ok(hash.finalize())
}

/// Whether `bytes` is a routine file of a newer version than this build writes.
fn future(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
        && bytes
            .get(MAGIC_LEN..PREFIX_LEN)
            .and_then(|raw| raw.try_into().ok())
            .is_some_and(|raw| u32::from_le_bytes(raw) > VERSION)
}

/// The routine file: header, `owed` after its length, `image`, then the checksum of all of it.
fn encode(identity: &blake3::Hash, save: &[u8], closed_ms: u64, seconds: f32, owed: &[u8], image: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(OWED_START + owed.len() + image.len() + blake3::OUT_LEN);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(identity.as_bytes());
    bytes.extend_from_slice(blake3::hash(save).as_bytes());
    bytes.extend_from_slice(&closed_ms.to_le_bytes());
    bytes.extend_from_slice(&seconds.to_le_bytes());
    bytes.extend_from_slice(&(owed.len() as u32).to_le_bytes());
    bytes.extend_from_slice(owed);
    bytes.extend_from_slice(image);
    let checksum = blake3::hash(&bytes);
    bytes.extend_from_slice(checksum.as_bytes());
    bytes
}

/// The record of a routine file, when it is intact, of this version, identity and save, and its clock is within the
/// day.
fn decode(mut bytes: Vec<u8>, identity: &blake3::Hash, save: &[u8]) -> Option<Record> {
    let end = bytes.len().checked_sub(blake3::OUT_LEN)?;
    if end < OWED_START
        || bytes.get(..MAGIC_LEN)? != MAGIC
        || bytes.get(MAGIC_LEN..PREFIX_LEN)? != VERSION.to_le_bytes()
        || bytes.get(PREFIX_LEN..IDENTITY_END)? != identity.as_bytes()
        || bytes.get(IDENTITY_END..SAVE_HASH_END)? != blake3::hash(save).as_bytes()
        || blake3::hash(bytes.get(..end)?).as_bytes() != bytes.get(end..)?
    {
        return None;
    }
    let closed_ms = u64::from_le_bytes(bytes.get(SAVE_HASH_END..CLOSED_END)?.try_into().ok()?);
    let seconds = f32::from_le_bytes(bytes.get(CLOSED_END..SECONDS_END)?.try_into().ok()?);
    if !(0.0..DAY_SECONDS).contains(&seconds) {
        return None;
    }
    let owed_len = u32::from_le_bytes(bytes.get(HEADER_LEN..OWED_START)?.try_into().ok()?);
    let image_start = OWED_START.checked_add(usize::try_from(owed_len).ok()?).filter(|&start| start <= end)?;
    bytes.truncate(end);
    let image = bytes.split_off(image_start);
    let owed = bytes.split_off(OWED_START);
    Some(Record { closed_ms, seconds, owed, image })
}

/// `start` moved by `elapsed` seconds, wrapped into the game day.
fn add_seconds(start: f32, elapsed: f64) -> f32 {
    ((f64::from(start) + elapsed).rem_euclid(f64::from(DAY_SECONDS)) as f32).rem_euclid(DAY_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routine_wall_time_wraps_at_midnight_and_never_runs_backwards() {
        let record = Record { closed_ms: 30_000, seconds: 86_395.0, owed: Vec::new(), image: Vec::new() };
        for (now, clock, elapsed) in [(29_999, 86_395.0, 0.0), (40_000, 5.0, 10.0), (90_040_000, 3605.0, 90_010.0)] {
            let (actual_clock, actual_elapsed) = record.target_at(now);
            assert_eq!((actual_clock, actual_elapsed), (clock, elapsed), "wall time {now}");
        }
    }

    const SAVE: &[u8] = b"a save image";

    fn content_identity() -> blake3::Hash {
        blake3::hash(b"content")
    }

    fn encoded(seconds: f32, image: &[u8]) -> Vec<u8> {
        encode(&content_identity(), SAVE, 42_000, seconds, b"owed", image)
    }

    #[test]
    fn a_record_survives_an_encode_decode_round_trip() {
        let record = decode(encoded(123.5, b"image"), &content_identity(), SAVE).unwrap();
        assert_eq!((record.closed_ms, record.seconds, record.image.as_slice()), (42_000, 123.5, b"image".as_slice()));
        assert_eq!(record.owed, b"owed");
        let anchor = decode(encoded(0.0, &[]), &content_identity(), SAVE).unwrap();
        assert!(anchor.image.is_empty(), "a clock anchor carries no image");
    }

    #[test]
    fn a_record_of_another_build_save_or_with_any_damaged_field_is_refused() {
        let good = encoded(10.0, b"image");
        let identity = content_identity();
        assert!(decode(good.clone(), &blake3::hash(b"other content"), SAVE).is_none(), "another build or content");
        assert!(decode(good.clone(), &identity, b"another save").is_none(), "another save");
        for (field, offset) in [
            ("magic", 0),
            ("version", MAGIC_LEN),
            ("identity", PREFIX_LEN),
            ("save hash", IDENTITY_END),
            ("closed time", SAVE_HASH_END),
            ("seconds", CLOSED_END),
            ("owed length", HEADER_LEN),
            ("owed", OWED_START),
        ] {
            let mut damaged = good.clone();
            damaged[offset] ^= 1;
            assert!(decode(damaged, &identity, SAVE).is_none(), "{field}");
        }
        assert!(decode(good[..OWED_START].to_vec(), &identity, SAVE).is_none(), "truncated");
        assert!(decode(Vec::new(), &identity, SAVE).is_none(), "empty");
    }

    #[test]
    fn a_clock_outside_the_game_day_is_refused() {
        for seconds in [-1.0, DAY_SECONDS, f32::NAN] {
            assert!(decode(encoded(seconds, b"image"), &content_identity(), SAVE).is_none(), "{seconds}");
        }
    }

    #[test]
    fn only_a_newer_version_of_the_file_is_in_the_future() {
        let mut newer = encoded(1.0, &[]);
        newer[MAGIC_LEN..PREFIX_LEN].copy_from_slice(&(VERSION + 1).to_le_bytes());
        assert!(future(&newer));
        assert!(!future(&encoded(1.0, &[])));
        assert!(!future(b"not a routine file"));
    }

    #[test]
    fn clock_seconds_wrap_around_the_end_of_the_day() {
        assert_eq!(add_seconds(86_395.0, 10.0), 5.0);
        assert_eq!(add_seconds(5.0, -10.0), 86_395.0);
        assert_eq!(add_seconds(100.0, 0.0), 100.0);
    }
}
