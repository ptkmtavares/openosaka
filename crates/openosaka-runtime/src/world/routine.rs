//! Per-profile continuity for unseeded modern play, independent of progress and presentation.

use std::time::{SystemTime, UNIX_EPOCH};

use openosaka_content::ContentStore;
use openosaka_sim::{
    original::DAY_SECONDS,
    scheduler::INTERVAL_MS,
    simulation::{RoutineError, Simulation},
    world::WorldClock,
};

use crate::persistence::ProfileStore;

const MAGIC: &[u8; 8] = b"OSAKART\0";
const VERSION: u32 = 1;
const HEADER_LEN: usize = 88;
/// Bound catch-up to two game hours (about 3,600 normal simulation updates with no presentation).
const MAX_SECONDS: f64 = 7200.0;

pub(super) struct Launch {
    identity: blake3::Hash,
    now_ms: u64,
    local_seconds: f32,
    former: Option<Record>,
    writable: bool,
}

struct Record {
    closed_ms: u64,
    seconds: f32,
    image: Vec<u8>,
}

impl Record {
    fn target_at(&self, now_ms: u64) -> (f32, f64) {
        let elapsed = now_ms.saturating_sub(self.closed_ms) as f64 / 1000.0;
        (add_seconds(self.seconds, elapsed), elapsed)
    }
}

impl Launch {
    pub(super) fn open(content: &ContentStore, store: &ProfileStore, hirahira: bool, initialize: bool) -> Option<Self> {
        let identity = match identity(content, hirahira) {
            Ok(identity) => identity,
            Err(error) => {
                eprintln!("warning: could not identify content for routine continuity: {error}");
                return None;
            }
        };
        let (former, writable) = match store.read_routine() {
            Ok(Some(bytes)) if future(&bytes) => {
                eprintln!("warning: preserving a routine written by a newer version");
                (None, false)
            }
            Ok(Some(_)) if initialize => (None, true),
            Ok(Some(bytes)) => {
                let record = store.current_image().and_then(|save| decode(bytes, &identity, &save));
                if record.is_none() {
                    eprintln!("warning: previous routine does not match this save or content; rebuilding the routine");
                }
                (record, true)
            }
            Ok(None) => (None, true),
            Err(error) => {
                eprintln!("warning: could not read saved routine: {error}");
                let writable = store.routine_prefix(12).is_ok_and(|prefix| !prefix.is_some_and(|bytes| future(&bytes)));
                (None, writable)
            }
        };
        let now_ms = now_ms();
        Some(Self { identity, now_ms, local_seconds: local_seconds(now_ms), former, writable })
    }

    pub(super) fn publisher(&self) -> Option<Publisher> {
        self.writable.then_some(Publisher(self.identity))
    }

    pub(super) fn start<'a, E>(
        &self,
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
                Err(error) => eprintln!("warning: could not resume previous routine: {error}"),
            }
        }
        let (mut sim, seconds) = match resumed {
            Some(sim) => (sim, elapsed),
            None => (build(Some(add_seconds(target, -MAX_SECONDS)))?, MAX_SECONDS),
        };
        // At normal callback speed the clock gains about two seconds per update. Advance whole callbacks, then
        // align the sub-callback remainder without running a truncated actor update or changing the supplier phase.
        let quantum = f64::from(WorldClock::default().ratio) * f64::from(INTERVAL_MS) / 1000.0;
        for _ in 0..(seconds / quantum).floor() as u32 {
            sim.step_routine(INTERVAL_MS)?;
        }
        if seconds > 0.0 {
            sim.set_world_seconds(target);
        }
        sim.begin_observed_routine();
        Ok(sim)
    }
}

pub(super) struct Publisher(blake3::Hash);

impl Publisher {
    pub(super) fn publish(&self, store: &mut ProfileStore, sim: &Simulation<'_>) {
        let Some(save) = store.current_image() else { return };
        let result = match sim.routine_image() {
            Ok(image) => store.write_routine(&encode(&self.0, &save, now_ms(), sim.clock().seconds, &image)),
            // If an offer, a consumable or the ending was in flight, keep the clock anchor but do not resume
            // the transaction. Start a new recent routine around that clock at the next visit.
            Err(RoutineError::UnsafeChain) => {
                store.write_routine(&encode(&self.0, &save, now_ms(), sim.clock().seconds, &[]))
            }
            Err(error) => {
                eprintln!("warning: routine cannot be resumed: {error}");
                store.invalidate_routine()
            }
        };
        if let Err(error) = result {
            eprintln!("warning: could not preserve routine: {error}");
        }
    }
}

pub(super) fn invalidate_after_initialize(store: &mut ProfileStore) {
    let result = store.routine_prefix(12).and_then(|prefix| match prefix {
        Some(bytes) if !future(&bytes) => store.invalidate_routine(),
        _ => Ok(()),
    });
    if let Err(error) = result {
        eprintln!("warning: could not clear previous routine: {error}");
    }
}

fn identity(content: &ContentStore, hirahira: bool) -> std::io::Result<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    for entry in [env!("CARGO_PKG_VERSION"), env!("OPENOSAKA_COMMIT"), env!("OPENOSAKA_TARGET")] {
        hash.update(entry.as_bytes());
        hash.update(&[0]);
    }
    hash.update(&[u8::from(hirahira)]);
    for (index, root) in content.roots().into_iter().enumerate() {
        for name in ["content.toml"].into_iter().chain((index != 0).then_some("build.toml")) {
            let bytes = openosaka_core::fs::read_bounded(&root.join(name), 16 << 20)?;
            hash.update(blake3::hash(&bytes).as_bytes());
        }
    }
    Ok(hash.finalize())
}

fn future(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
        && bytes.get(8..12).and_then(|raw| raw.try_into().ok()).is_some_and(|raw| u32::from_le_bytes(raw) > VERSION)
}

fn encode(identity: &blake3::Hash, save: &[u8], closed_ms: u64, seconds: f32, image: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_LEN + image.len() + blake3::OUT_LEN);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(identity.as_bytes());
    bytes.extend_from_slice(blake3::hash(save).as_bytes());
    bytes.extend_from_slice(&closed_ms.to_le_bytes());
    bytes.extend_from_slice(&seconds.to_le_bytes());
    bytes.extend_from_slice(image);
    let checksum = blake3::hash(&bytes);
    bytes.extend_from_slice(checksum.as_bytes());
    bytes
}

fn decode(mut bytes: Vec<u8>, identity: &blake3::Hash, save: &[u8]) -> Option<Record> {
    let end = bytes.len().checked_sub(blake3::OUT_LEN)?;
    if end < HEADER_LEN
        || bytes.get(..8)? != MAGIC
        || bytes.get(8..12)? != VERSION.to_le_bytes()
        || bytes.get(12..44)? != identity.as_bytes()
        || bytes.get(44..76)? != blake3::hash(save).as_bytes()
        || blake3::hash(bytes.get(..end)?).as_bytes() != bytes.get(end..)?
    {
        return None;
    }
    let closed_ms = u64::from_le_bytes(bytes.get(76..84)?.try_into().ok()?);
    let seconds = f32::from_le_bytes(bytes.get(84..88)?.try_into().ok()?);
    if !(0.0..DAY_SECONDS).contains(&seconds) {
        return None;
    }
    bytes.truncate(end);
    let image = bytes.split_off(HEADER_LEN);
    Some(Record { closed_ms, seconds, image })
}

fn add_seconds(start: f32, elapsed: f64) -> f32 {
    ((f64::from(start) + elapsed).rem_euclid(f64::from(DAY_SECONDS)) as f32).rem_euclid(DAY_SECONDS)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or(0)
}

fn local_seconds(now_ms: u64) -> f32 {
    local_clock_seconds(now_ms / 1000).unwrap_or_else(|| (now_ms / 1000 % DAY_SECONDS as u64) as f32)
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn local_clock_seconds(epoch: u64) -> Option<f32> {
    use std::ffi::{c_char, c_int, c_long};
    #[repr(C)]
    struct Tm {
        seconds: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        weekday: c_int,
        yearday: c_int,
        dst: c_int,
        offset: c_long,
        zone: *const c_char,
    }
    unsafe extern "C" {
        fn localtime_r(seconds: *const i64, output: *mut Tm) -> *mut Tm;
    }
    let seconds = i64::try_from(epoch).ok()?;
    let mut output = std::mem::MaybeUninit::uninit();
    // SAFETY: 64-bit Linux time_t and struct tm match these C layouts. `output` is writable; a non-null result
    // guarantees it was initialized, and the zone pointer is never dereferenced.
    let output = unsafe {
        if localtime_r(&seconds, output.as_mut_ptr()).is_null() {
            return None;
        }
        output.assume_init()
    };
    Some((output.hour * 3600 + output.minute * 60 + output.seconds) as f32)
}

#[cfg(windows)]
fn local_clock_seconds(_: u64) -> Option<f32> {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(output: *mut SystemTime);
    }
    let mut output = std::mem::MaybeUninit::uninit();
    // SAFETY: GetLocalTime initializes a writable SYSTEMTIME, laid out as eight consecutive WORDs.
    let output = unsafe {
        GetLocalTime(output.as_mut_ptr());
        output.assume_init()
    };
    Some(f32::from(output.hour) * 3600.0 + f32::from(output.minute) * 60.0 + f32::from(output.second))
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn local_clock_seconds(_: u64) -> Option<f32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routine_wall_time_wraps_at_midnight_and_never_runs_backwards() {
        let record = Record { closed_ms: 30_000, seconds: 86_395.0, image: Vec::new() };
        for (now, clock, elapsed) in [(29_999, 86_395.0, 0.0), (40_000, 5.0, 10.0), (90_040_000, 3605.0, 90_010.0)] {
            let (actual_clock, actual_elapsed) = record.target_at(now);
            assert_eq!((actual_clock, actual_elapsed), (clock, elapsed), "wall time {now}");
        }
    }
}
