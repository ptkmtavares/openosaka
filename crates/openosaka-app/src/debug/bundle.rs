//! A recorded session read into memory: what `debug replay` and the `world_replay` tool replay.
//!
//! A bundle is either a session folder (`<state>/sessions/<id>/`) or the zip `openosaka report` made of one (the same
//! files at the zip's root, plus `settings.toml` and `doctor.json`). See `openosaka_runtime::journal` for the files.
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use openosaka_config::{Settings, keys};
use openosaka_runtime::journal::{
    self, CRASH_FILE, Entry, EntryKind, HEADER_FILE, Header, JOURNAL_FILE, START_ROUTINE_FILE, UNSET,
};
use serde_json::Value;
use zip::{ZipArchive, result::ZipError};

/// The most bytes one file of a bundle may have; a zip is untrusted input, so a bigger member is refused instead of
/// being read into memory.
const MAX_MEMBER_BYTES: u64 = 1 << 30;
/// The resolved start routine is bounded independently of other report members.
const MAX_START_ROUTINE_BYTES: u64 = openosaka_runtime::MAX_ROUTINE_IMAGE_SIZE as u64;
/// Total uncompressed bytes read from a bundle, limiting memory used by many individually valid members.
const MAX_BUNDLE_BYTES: u64 = MAX_MEMBER_BYTES;

/// One in-game bug mark (`controls.report_key`).
pub(super) struct Mark {
    /// 1-based number of the mark in its session.
    pub index: u32,
    /// The update the marked frame was at.
    pub update: u64,
    /// The screenshot the player's window took; `None` when no window took one or the file is missing.
    pub screenshot: Option<Vec<u8>>,
}

/// A recorded session.
pub(super) struct Bundle {
    /// The session id (`<unix>-<pid>`) or the zip's name without extension.
    pub name: String,
    pub header: Header,
    /// The journal's entries in the order a replay feeds them: by update, and at one update the state check before
    /// the inputs (the check is taken after the update that ends at `u`; the inputs are for the update that starts at
    /// `u`). The journal file itself has the check of update `u + 1` before the input of update `u`.
    pub entries: Vec<Entry>,
    /// The native save the world started from; `None` for a fresh start.
    pub start_image: Option<Vec<u8>>,
    /// The resolved start state if the session ran a modern routine.
    pub start_routine: Option<Arc<[u8]>>,
    pub marks: Vec<Mark>,
    /// `crash.json`, when the session ended with a panic.
    pub crash: Option<Value>,
}

/// Where the files of a bundle are read from.
struct Source {
    kind: SourceKind,
    remaining: u64,
}

enum SourceKind {
    Dir(PathBuf),
    Zip(ZipArchive<File>),
}

impl Source {
    /// The file `name` (a `/`-separated path inside the bundle); `None` when it is not there.
    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.read_bounded(name, MAX_MEMBER_BYTES)
    }

    fn read_bounded(&mut self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
        if name.is_empty() || !Path::new(name).components().all(|part| matches!(part, Component::Normal(_))) {
            return Err(format!("invalid session member path {name:?}"));
        }
        let limit = limit.min(self.remaining);
        let result = match &mut self.kind {
            SourceKind::Dir(dir) => {
                let path = dir.join(name);
                match path.canonicalize() {
                    Ok(resolved) => {
                        let root = dir.canonicalize().map_err(|error| format!("{}: {error}", dir.display()))?;
                        if !resolved.starts_with(root) {
                            return Err(format!("session member {} is outside the session folder", path.display()));
                        }
                        let file = File::open(&resolved).map_err(|error| format!("{}: {error}", path.display()))?;
                        read_limited(file, &path.display().to_string(), limit).map(Some)
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(error) => Err(format!("{}: {error}", path.display())),
                }
            }
            SourceKind::Zip(archive) => match archive.by_name(name) {
                Ok(file) => read_limited(file, name, limit).map(Some),
                Err(ZipError::FileNotFound) => Ok(None),
                Err(error) => Err(format!("{name}: {error}")),
            },
        }?;
        if let Some(bytes) = &result {
            self.remaining -= bytes.len() as u64;
        }
        Ok(result)
    }

    fn require(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.read(name)?.ok_or_else(|| format!("no {name} in the session"))
    }
}

/// All of `reader`, up to `limit`.
fn read_limited(reader: impl Read, what: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).map_err(|error| format!("{what}: {error}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{what}: larger than {limit} bytes"));
    }
    Ok(bytes)
}

impl Bundle {
    /// Reads the session folder or report zip at `path`. A journal of another format is refused.
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        let kind =
            if path.is_dir() {
                SourceKind::Dir(path.to_path_buf())
            } else {
                let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
                SourceKind::Zip(ZipArchive::new(file).map_err(|error| {
                    format!("{}: neither a session folder nor a report zip ({error})", path.display())
                })?)
            };
        let mut source = Source { kind, remaining: MAX_BUNDLE_BYTES };
        let name = path
            .file_stem()
            .or_else(|| path.file_name())
            .map_or_else(|| "session".to_owned(), |name| name.to_string_lossy().into_owned());

        let header_bytes = source.require(HEADER_FILE)?;
        let header = journal::parse_header(&header_bytes).map_err(|error| error.to_string())?;
        let mut entries = journal::parse_entries(source.require(JOURNAL_FILE)?).map_err(|error| error.to_string())?;
        // Stable: the entries of one update keep their file order, the state check first.
        entries.sort_by_key(|entry| (entry.u, !matches!(entry.kind, EntryKind::Check { .. })));

        let start_image = match &header.profile.start_image {
            Some(file) => Some(source.require(file).map_err(|error| format!("{error} (header.profile.start_image)"))?),
            None => None,
        };
        let start_routine = if header.start_routine {
            let bytes = source
                .read_bounded(START_ROUTINE_FILE, MAX_START_ROUTINE_BYTES)?
                .ok_or_else(|| format!("no {START_ROUTINE_FILE} in the session (header.start_routine)"))?;
            Some(Arc::from(bytes))
        } else {
            None
        };
        let mut marks = Vec::new();
        for entry in &entries {
            if let EntryKind::Mark { index, screenshot } = &entry.kind {
                let screenshot = match screenshot {
                    Some(file) => source.read(file)?,
                    None => None,
                };
                marks.push(Mark { index: *index, update: entry.u, screenshot });
            }
        }
        let crash = match source.read(CRASH_FILE)? {
            Some(bytes) => Some(serde_json::from_slice(&bytes).map_err(|error| format!("{CRASH_FILE}: {error}"))?),
            None => None,
        };
        Ok(Self { name, header, entries, start_image, start_routine, marks, crash })
    }

    /// The update of the last journal entry: where a replay without a target ends.
    pub(super) fn end_update(&self) -> u64 {
        self.entries.last().map_or(0, |entry| entry.u)
    }

    /// How the recorded session ended: its `End` entry, if it wrote one (a crash or a kill does not).
    pub(super) fn end(&self) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| matches!(entry.kind, EntryKind::End { .. }))
    }

    /// The effective settings from the header. The `paths.*` keys name files on the recorder's system and are skipped.
    pub(super) fn settings(&self) -> Result<Settings, String> {
        let mut settings = Settings::default();
        for (name, literal) in &self.header.settings {
            if let Some(option) = name.strip_prefix(journal::MOD_OPTION) {
                settings.mod_options.insert(option.to_owned(), literal.clone());
                continue;
            }
            let key = keys::key(name).ok_or_else(|| format!("unknown header setting `{name}`"))?;
            if literal == UNSET || key.section() == "paths" {
                continue;
            }
            let value = literal_value(literal).map_err(|error| format!("header setting `{name}`: {error}"))?;
            key.apply(&mut settings, &value, Path::new(""))
                .map_err(|error| format!("header setting `{name}`: {error}"))?;
        }
        if let Some(key) = keys::keys().find(|key| !self.header.settings.contains_key(key.name)) {
            return Err(format!("missing header setting `{}`", key.name));
        }
        Ok(settings)
    }
}

/// A TOML literal (`"vulkan"`, `true`, `[1.0, 2.0]`) as a value.
pub(super) fn literal_value(literal: &str) -> Result<toml::Value, String> {
    let mut table: toml::Table = format!("value = {literal}").parse().map_err(|error| format!("{literal}: {error}"))?;
    table.remove("value").ok_or_else(|| format!("{literal}: not a value"))
}

#[cfg(test)]
mod tests {
    use super::{Bundle, Source, SourceKind, literal_value};

    #[test]
    fn directory_members_cannot_escape_the_session() {
        let scratch = openosaka_testkit::Scratch::fixture("bundle-path");
        let root = scratch.join("session");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(scratch.join("secret"), b"secret").unwrap();
        std::fs::write(root.join("inside"), b"inside").unwrap();
        let mut source = Source { kind: SourceKind::Dir(root.clone()), remaining: 1024 };
        assert_eq!(source.read("inside").unwrap().unwrap(), b"inside");
        assert!(source.read("../secret").is_err());
        assert!(source.read(scratch.join("secret").to_str().unwrap()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(scratch.join("secret"), root.join("link")).unwrap();
            assert!(source.read("link").is_err());
        }
    }

    #[test]
    fn bundle_members_share_a_size_budget() {
        let scratch = openosaka_testkit::Scratch::fixture("bundle-budget");
        std::fs::write(scratch.join("one"), b"123").unwrap();
        std::fs::write(scratch.join("two"), b"456").unwrap();
        let mut source = Source { kind: SourceKind::Dir(scratch.to_path_buf()), remaining: 5 };
        assert_eq!(source.read("one").unwrap().unwrap(), b"123");
        assert!(source.read("two").is_err());
    }

    #[test]
    fn a_bundle_keeps_entries_before_a_torn_utf8_character() {
        use openosaka_runtime::journal::{EntryKind, Header, JOURNAL_FILE, Journal};
        use std::io::Write;

        let scratch = openosaka_testkit::Scratch::fixture("bundle-torn-utf8");
        let root = scratch.join("session");
        let header =
            Header::new("headless", openosaka_runtime::build_info(&[]), &openosaka_config::Settings::default());
        let journal = Journal::create(&root, &header, None).unwrap();
        journal.record(1, EntryKind::Paused(true));
        drop(journal);
        let path = root.join(JOURNAL_FILE);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend_from_slice(b"{\"u\":2,\"end\":{\"reason\":\"error\",\"message\":\"\xe3\x81");
        std::fs::write(&path, &bytes).unwrap();

        let zip_path = scratch.join("session.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        for name in [super::HEADER_FILE, JOURNAL_FILE] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(&std::fs::read(root.join(name)).unwrap()).unwrap();
        }
        zip.finish().unwrap();
        for path in [&root, &zip_path] {
            let bundle = Bundle::open(path).unwrap();
            assert_eq!(bundle.entries.len(), 1, "{}", path.display());
            assert!(matches!(bundle.entries[0].kind, EntryKind::Paused(true)));
        }
    }

    #[test]
    fn a_recorded_routine_requires_its_start_state() {
        use openosaka_runtime::journal::{Header, Journal};

        let scratch = openosaka_testkit::Scratch::fixture("bundle-missing-routine");
        let mut header =
            Header::new("window", openosaka_runtime::build_info(&[]), &openosaka_config::Settings::default());
        header.start_routine = true;
        let journal = Journal::create(scratch.as_ref(), &header, None).unwrap();
        let error = Bundle::open(scratch.as_ref()).err().unwrap();
        assert!(error.contains("no start.routine in the session"), "{error}");

        journal.write_start_routine(b"resolved").unwrap();
        assert_eq!(Bundle::open(scratch.as_ref()).unwrap().start_routine.as_deref(), Some(&b"resolved"[..]));
    }

    #[test]
    fn header_literals_read_back_as_toml_values() {
        assert_eq!(literal_value("\"vulkan\"").unwrap().as_str(), Some("vulkan"));
        assert_eq!(literal_value("true").unwrap().as_bool(), Some(true));
        assert_eq!(literal_value("[1.0, 2.0]").unwrap().as_array().map(Vec::len), Some(2));
        assert!(literal_value("nonsense here").is_err());
    }

    #[test]
    fn invalid_header_settings_name_the_key() {
        let header = openosaka_runtime::journal::Header::new(
            "headless",
            openosaka_runtime::build_info(&[]),
            &openosaka_config::Settings::default(),
        );
        let mut bundle = Bundle {
            name: "session".into(),
            header,
            entries: Vec::new(),
            start_image: None,
            start_routine: None,
            marks: Vec::new(),
            crash: None,
        };
        for (name, value) in [("game.speed", "\"fast\""), ("game.unknown", "true")] {
            bundle.header.settings.insert(name.into(), value.into());
            let error = bundle.settings().unwrap_err();
            assert!(error.contains(&format!("header setting `{name}`")), "{error}");
            bundle.header.settings.remove(name);
        }
        let error = bundle.settings().unwrap_err();
        assert!(error.contains("missing header setting `game.speed`"), "{error}");
    }
}
