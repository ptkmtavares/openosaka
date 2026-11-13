//! Loads the decoded sound members from the open content (`sounds/<name>.opus`).
use std::path::{Path, PathBuf};

use openosaka_content::{AudioError, DecodedSound, MUSIC_MEMBER, Member};

/// Validates a decoded sound as a playable member: nonzero channels, rate and length.
fn member_from(sound: DecodedSound) -> Result<Member, AudioError> {
    if sound.channels == 0 || sound.sample_rate == 0 || sound.samples.is_empty() {
        return Err(AudioError::Wav(format!(
            "{}: channels={} sample_rate={} samples={} must be nonzero",
            sound.name,
            sound.channels,
            sound.sample_rate,
            sound.samples.len()
        )));
    }
    Ok(Member { name: sound.name, channels: sound.channels, sample_rate: sound.sample_rate, samples: sound.samples })
}

/// Decodes the Opus bytes of the member `name`.
fn decode_member(name: &str, bytes: &[u8]) -> Result<Member, AudioError> {
    member_from(openosaka_content::sound::decode_opus_sound(name, bytes).map_err(|e| AudioError::Pack(e.to_string()))?)
}

/// Loads one `sounds/<name>.opus` member from `store`.
fn load_member(store: &openosaka_content::ContentStore, name: &str) -> Result<Member, AudioError> {
    member_from(store.load_sound(name).map_err(|e| AudioError::Pack(e.to_string()))?)
}

/// A sound of a mod that fails to load never stops the others: it is reported on stderr and the member is what the
/// layers below the mod provide (the base sound, when the mod replaced one), or absent when they have none. A sound of
/// the base that fails is an error.
fn recover(
    store: &openosaka_content::ContentStore,
    name: &str,
    error: AudioError,
) -> Result<Option<Member>, AudioError> {
    let logical = format!("sounds/{name}");
    let origin = match store.origin(&logical) {
        Some("base") | None => return Err(error),
        Some(id) => id.to_owned(),
    };
    let Some(content_dir) = store.roots().first().and_then(|base| base.parent()) else { return Ok(None) };
    recover_below(content_dir, store.mods_dir(), name, origin, error)
}

/// The layers below the mod `origin`, whose sound `name` failed with `error`, from the top down: the first that
/// loads is the member, a failing base layer is an error, no layer left is `None`.
fn recover_below(
    content_dir: &Path,
    mods_dir: &Path,
    name: &str,
    mut origin: String,
    mut error: AudioError,
) -> Result<Option<Member>, AudioError> {
    let logical = format!("sounds/{name}");
    loop {
        eprintln!("mod `{origin}` sound `{name}` ignored: {error}");
        let Ok(below) = openosaka_content::ContentStore::open_before(content_dir, mods_dir, &origin) else {
            return Ok(None);
        };
        let Some(next) = below.origin(&logical).map(str::to_owned) else { return Ok(None) };
        match load_member(&below, name) {
            Ok(member) => return Ok(Some(member)),
            Err(e) if next == "base" => return Err(e),
            Err(e) => (origin, error) = (next, e),
        }
    }
}

/// Worker threads that decode sound members in parallel. Our choice: a fixed fan-out, not taken from the core count,
/// so the split is the same on every machine.
const DECODE_THREADS: usize = 6;

/// Loads every `sounds/<name>.opus` member of `store` except [`MUSIC_MEMBER`], validating that every member
/// required by [`CUES`](openosaka_content::CUES) is present and non-empty and that the music exists, while keeping any
/// extra sound members. The music is 24 MiB of PCM and is only needed by the ending: [`load_music_member`] decodes it
/// then. A sound a mod provides that cannot be loaded is skipped with a warning (see [`recover`]); one of the base is
/// an error.
pub fn load_content_members(store: &openosaka_content::ContentStore) -> Result<Vec<Member>, AudioError> {
    let all: Vec<&str> = store
        .list_prefix("sounds/")
        .into_iter()
        .map(|logical| logical.strip_prefix("sounds/").unwrap_or(logical))
        .collect();
    let has_music = all.contains(&MUSIC_MEMBER);
    let names: Vec<&str> = all.into_iter().filter(|&name| name != MUSIC_MEMBER).collect();
    let chunk = names.len().div_ceil(DECODE_THREADS).max(1);
    let results: Vec<(&str, Result<Member, AudioError>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = names
            .chunks(chunk)
            .map(|slice| {
                scope.spawn(move || slice.iter().map(|&name| (name, load_member(store, name))).collect::<Vec<_>>())
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    });
    let mut members = Vec::with_capacity(results.len());
    for (name, res) in results {
        match res {
            Ok(member) => members.push(member),
            Err(error) => members.extend(recover(store, name, error)?),
        }
    }
    for required in openosaka_content::CUES.iter().map(|&(_, member)| member) {
        if !members.iter().any(|m| m.name == required) {
            return Err(AudioError::MissingMember(required));
        }
    }
    if !has_music {
        return Err(AudioError::MissingMember(MUSIC_MEMBER));
    }
    Ok(members)
}

/// What decoding the ending track needs, copied out of the store: the store is borrowed and a thread needs owned
/// data, and reading the file is the only part that touches the store. [`MusicSource::decode`] then runs anywhere.
pub struct MusicSource {
    /// The track of the layer that provides it as read (a read failure is kept as its text).
    bytes: Result<Vec<u8>, String>,
    /// The layer that provides the track (`"base"` or a mod id), when the store knows it.
    origin: Option<String>,
    /// The content directory the layers below a mod are opened from (see [`recover_below`]).
    content_dir: Option<PathBuf>,
    /// The `mods` directory of the store.
    mods_dir: PathBuf,
}

impl MusicSource {
    /// Reads the ending track (about 2 MiB of Opus) from the layer of `store` that provides it.
    pub fn from_store(store: &openosaka_content::ContentStore) -> Self {
        let logical = format!("sounds/{MUSIC_MEMBER}");
        Self {
            bytes: store.read_bytes(&logical, "opus").map_err(|error| error.to_string()),
            origin: store.origin(&logical).map(str::to_owned),
            content_dir: store.roots().first().and_then(|base| base.parent()).map(Path::to_path_buf),
            mods_dir: store.mods_dir().to_path_buf(),
        }
    }

    /// Decodes [`MUSIC_MEMBER`], the ending track, with the loading rules of [`load_content_members`]: a mod's track
    /// that fails falls back to the layers below it, the base track that fails is an error.
    pub fn decode(self) -> Result<Member, AudioError> {
        let Self { bytes, origin, content_dir, mods_dir } = self;
        let error = match bytes.map_err(AudioError::Pack).and_then(|bytes| decode_member(MUSIC_MEMBER, &bytes)) {
            Ok(member) => return Ok(member),
            Err(error) => error,
        };
        let missing = AudioError::MissingMember(MUSIC_MEMBER);
        let Some(mod_id) = origin.filter(|id| id != "base") else { return Err(error) };
        let Some(content_dir) = content_dir else { return Err(missing) };
        recover_below(&content_dir, &mods_dir, MUSIC_MEMBER, mod_id, error)?.ok_or(missing)
    }
}

/// Decodes the ending track of `store` at once: [`MusicSource::from_store`] and [`MusicSource::decode`] on this thread.
pub fn load_music_member(store: &openosaka_content::ContentStore) -> Result<Member, AudioError> {
    MusicSource::from_store(store).decode()
}
