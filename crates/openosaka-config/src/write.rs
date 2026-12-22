//! Safe in-place update of the modern settings file (never the original `tsu_han.cfg`).
//!
//! Single-writer, whole-file publication: lock `<file>.lock` (advisory, never waited on), read the
//! current bytes, edit only the requested `key = value` lines of their `[section]` (comments, other keys,
//! indentation and line endings are kept; a commented-out default line is replaced in place, a key that is in
//! neither form is inserted at the end of its section, a missing section is appended; a file that spells a table or
//! key any other way, such as `[ audio ]` or a quoted key, is refused rather than edited), validate the result with
//! the real [`parse`], stage it next to the file (`create_new`, synced), re-read the file to detect an outside
//! writer, then publish (Unix: atomic `rename`, new file: no-replace hard link) and request a directory sync.
//! The lock file stays beside the settings file: deleting it while another writer holds it would let two writers
//! lock different files.
//! Supported local filesystems only; no defence against a hostile same-user process racing the
//! directory, no claim of power-loss durability, and a hard link to a protected file is not detected.
use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};

use openosaka_core::fs::{Outcome, StepError, publish_stage, stage_file, sync_dir};

use super::{IS_WINDOWS, Settings, SettingsError, default_path, default_settings_text, host_env, keys, parse};
use crate::mod_options;
use crate::{Address, Mode, locate};

/// One requested edit of the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change<'a> {
    /// Set `section.key` to command-line text (`on`, `40`, `vulkan`, `0.5,1,2`); the text is validated and turned
    /// into a TOML literal by [`keys::Key::parse_cli`].
    Set(&'a str, &'a str),
    /// Put `section.key` back to its default: its line is commented out again with the default value.
    Reset(&'a str),
    /// Choose the word of the option `<mod>:<slug>` in `[mod_options]`, or take the line out, which leaves the option at
    /// the default its mod gives it.
    ModOption(&'a str, Option<&'a str>),
}

impl Change<'_> {
    fn name(&self) -> &str {
        match self {
            Change::Set(name, _) | Change::Reset(name) | Change::ModOption(name, _) => name,
        }
    }
}

/// What to do with the text of the settings file.
#[derive(Clone, Copy)]
enum Op<'a> {
    /// Edit the lines of the given keys.
    Changes(&'a [Change<'a>]),
    /// Replace the whole text.
    Replace(&'a str),
}

/// What is known about the settings file after a failed write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// The previous file is untouched; an unpublished stage may remain.
    NotPublished,
    /// The new content is in place; only a follow-up step (directory sync, stage cleanup) failed.
    Published,
    /// Windows rename error: neither published nor rolled back is claimed; the stage is left in place.
    StateUnverified,
}

impl fmt::Display for Publication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotPublished => "the previous file is untouched",
            Self::Published => "the new file is in place",
            Self::StateUnverified => "the file may or may not have been replaced",
        })
    }
}

/// Why a settings update was refused before anything was written.
#[derive(Debug)]
pub enum Rejection {
    /// A change names no key, or a key with surrounding whitespace or control characters.
    BadKey {
        /// The key as given.
        name: String,
    },
    /// A change value with surrounding whitespace or control characters.
    BadValue {
        /// The key of the change.
        name: String,
        /// The value as given.
        value: String,
    },
    /// Two changes name the same key.
    DuplicateChange {
        /// The key.
        name: String,
    },
    /// The file states the key's table or the key in a form the line editor does not follow (`[ audio ]`, a quoted or
    /// dotted key, an inline table), so editing would state it twice.
    Unsupported {
        /// The key of the change.
        name: String,
    },
    /// The registry refuses the key or its value.
    Change {
        /// What is wrong.
        source: Box<SettingsError>,
    },
    /// The file as it is now is not valid UTF-8 or does not parse.
    CurrentFile {
        /// What is wrong.
        source: Box<SettingsError>,
    },
    /// The text the changes would produce does not parse.
    Result {
        /// What is wrong.
        source: Box<SettingsError>,
    },
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadKey { name } => write!(f, "bad key {name:?}"),
            Self::BadValue { name, value } => {
                write!(f, "bad value {value:?} for {name}: surrounding whitespace or control characters")
            }
            Self::DuplicateChange { name } => write!(f, "duplicate change for {name:?}"),
            Self::Unsupported { name } => write!(
                f,
                "{name}: the file states its table or key in a form the settings writer cannot edit; use `[table]` and `key = value`"
            ),
            Self::Change { source } => write!(f, "{source}"),
            Self::CurrentFile { source } => write!(f, "current {source}"),
            Self::Result { source } => write!(f, "result rejected: {source}"),
        }
    }
}

impl std::error::Error for Rejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Change { source } | Self::CurrentFile { source } | Self::Result { source } => Some(source.as_ref()),
            _ => None,
        }
    }
}

/// Why a settings write failed; each variant says what is known about the file afterwards.
#[derive(Debug)]
pub enum SettingsWriteError {
    /// No loaded file and no default location (`XDG_CONFIG_HOME`/`HOME`, `APPDATA`).
    NoPath,
    /// Rejected change, or the current/resulting text does not parse; nothing was written.
    Invalid {
        /// Why the change or the text was rejected.
        reason: Rejection,
    },
    /// Symlink, special entry, `tsu_han.cfg`, or inside/aliasing a protected root.
    UnsafePath {
        /// Path that was refused.
        path: PathBuf,
        /// Why the path was refused.
        reason: &'static str,
    },
    /// Another updater holds `<file>.lock` (never retried).
    Busy {
        /// Settings file whose lock is held.
        path: PathBuf,
    },
    /// The file changed between read and publication (outside writer); nothing was written.
    Conflict {
        /// Settings file that changed.
        path: PathBuf,
    },
    /// An I/O step failed.
    Io {
        /// Settings file the operation was on.
        path: PathBuf,
        /// Operation that failed, e.g. `"create directory"`.
        operation: &'static str,
        /// Underlying I/O error.
        error: io::Error,
        /// What is known about the file after the failure.
        publication: Publication,
    },
}

impl fmt::Display for SettingsWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPath => write!(f, "no settings file loaded and no default settings location"),
            Self::Invalid { reason } => write!(f, "settings update rejected: {reason}"),
            Self::UnsafePath { path, reason } => write!(f, "refusing settings path {}: {reason}", path.display()),
            Self::Busy { path } => write!(f, "settings file is being updated by another session ({})", path.display()),
            Self::Conflict { path } => {
                write!(f, "settings file {} changed during the update; not written", path.display())
            }
            Self::Io { path, operation, error, publication } => {
                write!(f, "settings {operation} {}: {error} ({publication})", path.display())
            }
        }
    }
}

impl std::error::Error for SettingsWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Invalid { reason } => Some(reason),
            Self::Io { error, .. } => Some(error),
            _ => None,
        }
    }
}

fn invalid(reason: Rejection) -> SettingsWriteError {
    SettingsWriteError::Invalid { reason }
}

/// The registry's refusal of a change.
fn bad_change(source: SettingsError) -> SettingsWriteError {
    invalid(Rejection::Change { source: Box::new(source) })
}

/// A refusal of the file as it is now.
fn current_file(source: SettingsError) -> SettingsWriteError {
    invalid(Rejection::CurrentFile { source: Box::new(source) })
}

/// A refusal of the text the changes would produce.
fn bad_result(source: SettingsError) -> SettingsWriteError {
    invalid(Rejection::Result { source: Box::new(source) })
}

/// A refusal of the settings path itself.
fn unsafe_path(path: &Path, reason: &'static str) -> SettingsWriteError {
    SettingsWriteError::UnsafePath { path: path.to_owned(), reason }
}

/// A failed I/O step on `path` and what is known about the file afterwards.
pub(crate) fn io_err(
    path: &Path,
    operation: &'static str,
    error: io::Error,
    publication: Publication,
) -> SettingsWriteError {
    SettingsWriteError::Io { path: path.to_owned(), operation, error, publication }
}

#[cfg(test)]
thread_local! { static BEFORE_PUBLISH: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) }; }

impl Settings {
    /// Apply verified changes to the settings file this value was loaded from (or the default-location file when
    /// none was loaded, created if absent) and return the settings parsed from the published text, with `source`
    /// set. CLI overrides are not part of the file: re-apply them with [`Settings::with_overrides`].
    ///
    /// Contract: keys are the registry names (`frame.present_mode`, see [`keys`]); values are command-line text; a
    /// change replaces the existing line (or the commented-out default line) of its section, or is inserted; a value
    /// must be exactly its trimmed form without control characters; duplicate keys in `changes` are rejected; the edit
    /// is rolled back (never published) unless the whole resulting file parses. The file is re-read under the lock, so
    /// fields of `self` do not need to be fresh and other keys are never lost. `protected` are the
    /// content/original roots the settings file must not live in or alias; `self.content` is always added.
    /// Empty `changes` and changes that leave the file text identical return without touching the
    /// filesystem (`self.clone()` for empty). A default path that is not absolute is `NoPath`. A
    /// read-only settings file is refused (`UnsafePath`). The returned settings use the same path
    /// base as [`Settings::load`], so they equal a reload of the file.
    pub fn update(&self, changes: &[Change<'_>], protected: &[PathBuf]) -> Result<Settings, SettingsWriteError> {
        if changes.is_empty() {
            return Ok(self.clone());
        }
        let path = self.write_path()?;
        update_file_from(&path, "", Op::Changes(changes), &self.roots(protected), self.surface)
    }

    /// Replaces the whole settings file with [`default_settings_text`] (every key commented out with its default),
    /// under the same lock, protection and publication rules as [`Settings::update`]. An existing file that no longer
    /// parses is replaced too.
    pub fn reset_all(&self, protected: &[PathBuf]) -> Result<Settings, SettingsWriteError> {
        let path = self.write_path()?;
        update_file_from(&path, "", Op::Replace(&default_settings_text()), &self.roots(protected), self.surface)
    }

    /// The file the writer targets: the loaded file, else the default-location file.
    fn write_path(&self) -> Result<PathBuf, SettingsWriteError> {
        match &self.source {
            Some(path) => Ok(path.clone()),
            None => {
                default_path(host_env, IS_WINDOWS).filter(|path| path.is_absolute()).ok_or(SettingsWriteError::NoPath)
            }
        }
    }

    /// The roots the settings file must not live in: `protected` and the loaded content directory.
    fn roots(&self, protected: &[PathBuf]) -> Vec<PathBuf> {
        let mut roots = protected.to_vec();
        roots.extend(self.content.iter().cloned());
        roots
    }
}

/// Writes the commented default settings to `path` when no file exists there yet; never replaces a file.
pub(crate) fn create_default(path: &Path) -> Result<(), SettingsWriteError> {
    update_file_from(path, &default_settings_text(), Op::Changes(&[]), &[], None).map(drop)
}

/// [`Settings::update`] where an absent file starts from the text `initial`.
fn update_file_from(
    path: &Path,
    initial: &str,
    op: Op<'_>,
    protected: &[PathBuf],
    surface: Option<Mode>,
) -> Result<Settings, SettingsWriteError> {
    // Same base as `Settings::load`, so the result equals a reload of the published file.
    let base = path.parent().unwrap_or(Path::new(""));
    check_op(op)?;
    let dest = resolve(path, protected)?;
    let dir = dest.parent().ok_or_else(|| unsafe_path(&dest, "settings path has no parent"))?;
    let name = dest.file_name().ok_or_else(|| unsafe_path(&dest, "settings path has no file name"))?.to_string_lossy();
    if matches!(fs::symlink_metadata(&dest), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        // absent file: reject an unparsable result before creating any directory or lock
        parse(&apply(initial, op, surface)?, base, surface).map_err(bad_result)?;
    }
    fs::create_dir_all(dir).map_err(|e| io_err(dir, "create directory", e, Publication::NotPublished))?;

    let lock = acquire_lock(dir, &name)?;
    let original = read_writable(&dest)?;
    let text = current_text(&dest, original.as_deref(), op, initial)?;
    if matches!(op, Op::Changes(_)) {
        parse(text, base, surface)
            .map_err(|source| current_file(SettingsError::File { path: dest.clone(), source: Box::new(source) }))?;
    }
    let updated = apply(text, op, surface)?;
    let mut settings = parse(&updated, base, surface).map_err(bad_result)?;
    settings.source = Some(path.to_owned());
    if original.is_some() && updated == text {
        return Ok(settings); // nothing to change: no stage, no publication
    }
    publish_update(dir, &updated, &dest, original.as_deref())?;
    drop(lock);
    Ok(settings)
}

/// Takes the advisory `<name>.lock` of the settings file in `dir`, creating it; a held lock is never waited on.
fn acquire_lock(dir: &Path, name: &str) -> Result<fs::File, SettingsWriteError> {
    let lock_path = dir.join(format!("{name}.lock"));
    check_entry(&lock_path)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| io_err(&lock_path, "open lock", e, Publication::NotPublished))?;
    if !lock.metadata().map_err(|e| io_err(&lock_path, "inspect lock", e, Publication::NotPublished))?.is_file() {
        return Err(unsafe_path(&lock_path, "not a regular file"));
    }
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(fs::TryLockError::WouldBlock) => Err(SettingsWriteError::Busy { path: lock_path }),
        Err(fs::TryLockError::Error(e)) => Err(io_err(&lock_path, "lock", e, Publication::NotPublished)),
    }
}

/// The bytes of the settings file, `None` when it is absent; a read-only file is refused.
fn read_writable(dest: &Path) -> Result<Option<Vec<u8>>, SettingsWriteError> {
    let original = read_current(dest)?;
    if original.is_some()
        && fs::metadata(dest)
            .map_err(|e| io_err(dest, "inspect", e, Publication::NotPublished))?
            .permissions()
            .readonly()
    {
        return Err(unsafe_path(dest, "settings file is read-only"));
    }
    Ok(original)
}

/// The text an update starts from: the file as it is, else `initial`.
fn current_text<'a>(
    dest: &Path,
    original: Option<&'a [u8]>,
    op: Op<'_>,
    initial: &'a str,
) -> Result<&'a str, SettingsWriteError> {
    match (original, op) {
        // A reset replaces whatever is there, even a file that no longer parses.
        (Some(bytes), Op::Replace(_)) => Ok(std::str::from_utf8(bytes).unwrap_or("")),
        (Some(bytes), Op::Changes(_)) => {
            std::str::from_utf8(bytes).map_err(|_| current_file(SettingsError::NotUtf8 { path: dest.to_owned() }))
        }
        (None, _) => Ok(initial),
    }
}

/// Stages `updated`, checks that no outside writer touched the file since `original` was read, and publishes it.
fn publish_update(dir: &Path, updated: &str, dest: &Path, original: Option<&[u8]>) -> Result<(), SettingsWriteError> {
    let stage = stage(dest, updated.as_bytes(), original.is_some())?;
    #[cfg(test)]
    BEFORE_PUBLISH.with(|h| h.borrow().as_ref().map(|f| f()));
    match read_current(dest) {
        Ok(now) if now.as_deref() == original => {}
        other => {
            let _ = fs::remove_file(&stage); // our own unique stage
            return Err(match other {
                Ok(_) => SettingsWriteError::Conflict { path: dest.to_owned() },
                Err(error) => error,
            });
        }
    }
    publish(&stage, dest, original.is_some())?;
    sync_dir(dir).map_err(|e| io_err(dir, "sync directory", e, Publication::Published))
}

/// Absolute, canonical-parent settings path outside every protected root.
pub(crate) fn resolve(path: &Path, protected: &[PathBuf]) -> Result<PathBuf, SettingsWriteError> {
    let abs = std::path::absolute(path).map_err(|e| io_err(path, "resolve path", e, Publication::NotPublished))?;
    let name = match abs.components().next_back() {
        Some(Component::Normal(name)) => name.to_owned(),
        _ => return Err(unsafe_path(&abs, "not a file path")),
    };
    if name.to_string_lossy().eq_ignore_ascii_case("tsu_han.cfg") {
        return Err(unsafe_path(&abs, "the original tsu_han.cfg is never written"));
    }
    check_entry(&abs)?;
    let parent = abs.parent().ok_or_else(|| unsafe_path(&abs, "no parent directory"))?;
    match fs::symlink_metadata(parent) {
        Ok(m) if m.is_symlink() => return Err(unsafe_path(parent, "settings directory is a symlink")),
        Ok(m) if !m.is_dir() => return Err(unsafe_path(parent, "settings directory is not a directory")),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(parent, "inspect directory", e, Publication::NotPublished)),
    }
    let mut existing = parent.to_owned();
    let mut tail = Vec::new();
    while fs::symlink_metadata(&existing).is_err() {
        match existing.components().next_back() {
            Some(Component::Normal(part)) => tail.push(part.to_owned()),
            _ => return Err(unsafe_path(&abs, "unresolvable path component")),
        }
        existing.pop();
    }
    let mut canonical = existing
        .canonicalize()
        .map_err(|e| io_err(&existing, "canonicalize directory", e, Publication::NotPublished))?;
    canonical.extend(tail.iter().rev());
    canonical.push(&name);
    for root in protected {
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_err(root, "canonicalize protected path", e, Publication::NotPublished)),
        };
        if canonical.starts_with(&root) {
            return Err(unsafe_path(&canonical, "inside or aliasing a protected path"));
        }
    }
    Ok(canonical)
}

/// Refuse symlink/special/directory entries; absent is fine.
fn check_entry(path: &Path) -> Result<(), SettingsWriteError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(m) if m.is_symlink() => {
            Err(unsafe_path(path, "is a symlink (settings files are never written through links)"))
        }
        Ok(_) => Err(unsafe_path(path, "not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(path, "inspect", e, Publication::NotPublished)),
    }
}

fn read_current(path: &Path) -> Result<Option<Vec<u8>>, SettingsWriteError> {
    check_entry(path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err(path, "read", e, Publication::NotPublished)),
    }
}

/// Pure request checks; run before any filesystem side effect.
fn check_op(op: Op<'_>) -> Result<(), SettingsWriteError> {
    match op {
        Op::Replace(_) => Ok(()),
        Op::Changes(changes) => check_changes(changes),
    }
}

fn check_changes(changes: &[Change<'_>]) -> Result<(), SettingsWriteError> {
    for (i, change) in changes.iter().enumerate() {
        let name = change.name();
        if name.is_empty() || name != name.trim() || name.chars().any(char::is_control) {
            return Err(invalid(Rejection::BadKey { name: name.to_owned() }));
        }
        if let Change::ModOption(_, word) = change {
            if !mod_options::is_name(name) {
                return Err(invalid(Rejection::BadKey { name: name.to_owned() }));
            }
            if let Some(word) = word.filter(|word| !mod_options::is_word(word)) {
                return Err(invalid(Rejection::BadValue { name: name.to_owned(), value: word.to_owned() }));
            }
        } else {
            let key = locate(name).map_err(bad_change)?.key;
            if let Change::Set(_, value) = change {
                if *value != value.trim() || value.chars().any(char::is_control) {
                    return Err(invalid(Rejection::BadValue { name: name.to_owned(), value: (*value).to_owned() }));
                }
                key.parse_cli(value).map_err(bad_change)?;
            }
        }
        if changes[..i].iter().any(|earlier| earlier.name() == name) {
            return Err(invalid(Rejection::DuplicateChange { name: name.to_owned() }));
        }
    }
    Ok(())
}

/// The text `op` produces from `text`. `op` must have passed [`check_op`].
fn apply(text: &str, op: Op<'_>, surface: Option<Mode>) -> Result<String, SettingsWriteError> {
    match op {
        Op::Replace(replacement) => Ok(replacement.to_owned()),
        Op::Changes(changes) => edit(text, changes, surface),
    }
}

/// Plans every change against the lines of `text` and applies them in one pass; everything else is kept byte for
/// byte.
fn edit(text: &str, changes: &[Change<'_>], surface: Option<Mode>) -> Result<String, SettingsWriteError> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut spelling = Spelling { text, parsed: None };
    let mut edits = Edits::default();
    for change in changes {
        match change {
            Change::ModOption(name, word) => plan_mod_option(&lines, name, *word, eol, &mut spelling, &mut edits)?,
            Change::Set(name, value) => plan_one(&lines, name, Some(value), eol, surface, &mut spelling, &mut edits)?,
            Change::Reset(name) => plan_one(&lines, name, None, eol, surface, &mut spelling, &mut edits)?,
        }
    }
    Ok(edits.render(&lines, eol))
}

/// `[table]` at the start of the line (after whitespace): the table name, which is dotted for the table of a frontend
/// (`wallpaper.controls`).
fn section_header(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('[')?;
    let length = rest.bytes().take_while(|byte| byte.is_ascii_lowercase() || matches!(byte, b'_' | b'.')).count();
    (length > 0 && rest[length..].starts_with(']')).then(|| &rest[..length])
}

/// Whether `line` starts with `key`, optional whitespace and `=`.
fn assigns(line: &str, key: &str) -> bool {
    line.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('='))
}

/// Where a key is in one table of the file, as line indexes.
#[derive(Default)]
struct Found {
    /// The uncommented `key = value` line.
    live: Option<usize>,
    /// The commented-out `# key = value` line.
    commented: Option<usize>,
    /// The last non-empty line of the table, or its header.
    last: Option<usize>,
    /// Whether the table's header is in the file.
    table_seen: bool,
}

fn find(lines: &[&str], table: &str, short: &str) -> Found {
    let mut found = Found::default();
    let mut current: Option<&str> = None;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if let Some(header) = section_header(line) {
            current = Some(header);
            if header == table {
                found.table_seen = true;
                found.last = Some(index);
            }
            continue;
        }
        if current != Some(table) {
            continue;
        }
        if !line.is_empty() {
            found.last = Some(index);
        }
        if found.live.is_none() && assigns(line, short) {
            found.live = Some(index);
        } else if found.commented.is_none()
            && line.strip_prefix('#').is_some_and(|rest| assigns(rest.trim_start(), short))
        {
            found.commented = Some(index);
        }
    }
    found
}

/// What the changes do to the lines of the file, decided against the original lines.
#[derive(Default)]
struct Edits {
    /// Lines that become another line (`Some`) or disappear (`None`), by index.
    lines: BTreeMap<usize, Option<String>>,
    /// Lines inserted after a line, by index, in change order.
    after: BTreeMap<usize, String>,
    /// Tables the file lacks with their lines, appended in change order.
    tables: Vec<(String, String)>,
}

impl Edits {
    /// Adds `line` to `table`: after its last line `at`, or with the table where the file has none.
    fn add(&mut self, table: &str, at: Option<usize>, line: &str) {
        match at {
            Some(at) => self.after.entry(at).or_default().push_str(line),
            None => match self.tables.iter_mut().find(|(name, _)| name == table) {
                Some((_, body)) => body.push_str(line),
                None => self.tables.push((table.to_owned(), line.to_owned())),
            },
        }
    }

    /// The file's lines with the edits applied.
    fn render(&self, lines: &[&str], eol: &str) -> String {
        let mut out = String::new();
        let end_line = |out: &mut String| {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(eol);
            }
        };
        for (index, raw) in lines.iter().enumerate() {
            match self.lines.get(&index) {
                Some(Some(line)) => out.push_str(line),
                Some(None) => {}
                None => out.push_str(raw),
            }
            if let Some(added) = self.after.get(&index) {
                end_line(&mut out);
                out.push_str(added);
            }
        }
        for (table, body) in &self.tables {
            if !out.is_empty() {
                end_line(&mut out);
                out.push_str(eol);
            }
            out.push('[');
            out.push_str(table);
            out.push(']');
            out.push_str(eol);
            out.push_str(body);
        }
        out
    }
}

/// The file as TOML, parsed on first use: it shows what the line scan cannot see.
struct Spelling<'a> {
    text: &'a str,
    parsed: Option<toml::Table>,
}

impl Spelling<'_> {
    /// Refuses a change whose key the line scan did not find although the file states it (or its table) in a
    /// spelling the scan does not follow, because the edit would state it a second time.
    fn check(&mut self, name: &str, table: &str, short: &str, table_seen: bool) -> Result<(), SettingsWriteError> {
        if self.parsed.is_none() {
            self.parsed =
                Some(self.text.parse::<toml::Table>().map_err(|error| current_file(SettingsError::Syntax(error)))?);
        }
        let Some(mut node) = self.parsed.as_ref() else { return Ok(()) };
        for part in table.split('.') {
            match node.get(part).and_then(toml::Value::as_table) {
                Some(next) => node = next,
                None => return Ok(()),
            }
        }
        // A table only implied by its sub-tables (`[wallpaper.controls]`) holds no values of its own.
        let spelled_elsewhere =
            if table_seen { node.contains_key(short) } else { node.values().any(|value| !value.is_table()) };
        if spelled_elsewhere { Err(invalid(Rejection::Unsupported { name: name.to_owned() })) } else { Ok(()) }
    }
}

/// One option of a mod: replace or remove its line in `[mod_options]`, or add one.
fn plan_mod_option(
    lines: &[&str],
    name: &str,
    word: Option<&str>,
    eol: &str,
    spelling: &mut Spelling<'_>,
    edits: &mut Edits,
) -> Result<(), SettingsWriteError> {
    let table = mod_options::SECTION;
    // The key has a `:`, so TOML takes it quoted.
    let short = toml::Value::String(name.to_owned()).to_string();
    let Found { live, last, table_seen, .. } = find(lines, table, &short);
    if live.is_none() {
        spelling.check(name, table, name, table_seen)?;
    }
    match (word.map(|word| toml::Value::String(word.to_owned())), live) {
        (Some(literal), Some(index)) => {
            let raw = lines[index];
            let ending = &raw[raw.trim_end_matches(['\r', '\n']).len()..];
            edits.lines.insert(index, Some(format!("{short} = {literal}{ending}")));
        }
        (None, Some(index)) => {
            edits.lines.insert(index, None);
        }
        (None, None) => {}
        (Some(literal), None) => edits.add(table, last.filter(|_| table_seen), &format!("{short} = {literal}{eol}")),
    }
    Ok(())
}

/// One change: replace the key's line in its table, else its commented-out line, else insert it at the end of the
/// table, else append the table. The value that `surface` reads is the one changed: when the file states the key in
/// the table of that frontend (`[wallpaper.controls]`), a change of the shared key goes there, because a change to
/// the shared table would not reach it. Resetting a key in the table of a frontend removes its line, so the frontend
/// reads the shared value again.
fn plan_one(
    lines: &[&str],
    name: &str,
    value: Option<&str>,
    eol: &str,
    surface: Option<Mode>,
    spelling: &mut Spelling<'_>,
    edits: &mut Edits,
) -> Result<(), SettingsWriteError> {
    let mut address = locate(name).map_err(bad_change)?;
    let key = address.key;
    let short = key.short_name();
    let literal = match value {
        Some(value) => Some(key.parse_cli(value).map_err(bad_change)?.to_string()),
        None => None,
    };
    if address.mode.is_none()
        && let Some(mode) = surface
        && key.scope.overridable()
    {
        let own = Address { mode: Some(mode), key };
        if find(lines, &own.table(), short).live.is_some() {
            address = own;
        }
    }
    let table = address.table();
    let Found { live, commented, last, table_seen } = find(lines, &table, short);
    if live.is_none() {
        spelling.check(name, &table, short, table_seen)?;
    }
    let rewritten = |index: usize, line: &str| {
        let raw = lines[index];
        let indent = &raw[..raw.len() - raw.trim_start().len()];
        let ending = &raw[raw.trim_end_matches(['\r', '\n']).len()..];
        format!("{indent}{line}{ending}")
    };
    match (&literal, live, commented) {
        (Some(literal), Some(index), _) | (Some(literal), None, Some(index)) => {
            edits.lines.insert(index, Some(rewritten(index, &format!("{short} = {literal}"))));
        }
        (None, Some(index), _) if address.mode.is_some() => {
            edits.lines.insert(index, None);
        }
        (None, Some(index), _) => {
            edits.lines.insert(index, Some(rewritten(index, &keys::commented_default(key))));
        }
        (None, None, _) => {}
        (Some(literal), None, None) => {
            edits.add(&table, last.filter(|_| table_seen), &format!("{short} = {literal}{eol}"));
        }
    }
    Ok(())
}

/// Core's step error in the settings writer's terms.
fn step(error: StepError) -> SettingsWriteError {
    if error.operation == "publish" && error.error.kind() == io::ErrorKind::AlreadyExists {
        return SettingsWriteError::Conflict { path: error.path };
    }
    let publication = match error.outcome {
        Outcome::Untouched => Publication::NotPublished,
        Outcome::Published => Publication::Published,
        Outcome::Unverified => Publication::StateUnverified,
    };
    io_err(&error.path, error.operation, error.error, publication)
}

/// Owned stage next to `dest`, fully written and synced; removed again on failure.
pub(crate) fn stage(dest: &Path, bytes: &[u8], replace: bool) -> Result<PathBuf, SettingsWriteError> {
    stage_file(dest, bytes, replace).map_err(step)
}

/// `replace`: rename over the existing file; otherwise no-replace hard link + stage unlink.
pub(crate) fn publish(stage: &Path, dest: &Path, replace: bool) -> Result<(), SettingsWriteError> {
    publish_stage(stage, dest, replace).map_err(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{Backend, Binding, BoundKey};
    use openosaka_testkit::Scratch as Shared;

    /// A scratch directory with the file helpers of these tests.
    struct Scratch(Shared);
    impl Scratch {
        fn new(name: &str) -> Self {
            Self(Shared::new(name))
        }
        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn entries(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&*self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    fn at(path: &Path) -> Settings {
        Settings { source: Some(path.to_owned()), ..Settings::default() }
    }

    const VOLUME_5: &[Change<'static>] = &[Change::Set("audio.volume", "5")];

    /// Runs `run` with `hook` called between the staging and the publication of every update inside it; the hook is
    /// cleared again even when `run` panics.
    fn with_hook<T>(hook: impl Fn() + 'static, run: impl FnOnce() -> T) -> T {
        struct Disarm;
        impl Drop for Disarm {
            fn drop(&mut self) {
                BEFORE_PUBLISH.with(|h| *h.borrow_mut() = None);
            }
        }
        BEFORE_PUBLISH.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
        let _disarm = Disarm;
        run()
    }

    #[test]
    fn a_mods_option_is_chosen_changed_and_left_to_its_default() {
        let s = Scratch::new("mod-options");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 10\n[mod_options]\n\"a:loud\" = false\n").unwrap();
        assert_eq!(Settings::load(Some(&f), None).unwrap().mod_options["a:loud"], "off", "a boolean reads as a word");
        let choose = |changes: &[Change<'_>]| at(&f).update(changes, &[]).unwrap().mod_options;
        let chosen = choose(&[Change::ModOption("a:loud", Some("on")), Change::ModOption("b:often", Some("rare"))]);
        assert_eq!((chosen["a:loud"].as_str(), chosen["b:often"].as_str()), ("on", "rare"));
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "[audio]\nvolume = 10\n[mod_options]\n\"a:loud\" = \"on\"\n\"b:often\" = \"rare\"\n"
        );
        assert_eq!(choose(&[Change::ModOption("a:loud", None)]).keys().collect::<Vec<_>>(), ["b:often"]);
        for bad in [Change::ModOption("loud", Some("on")), Change::ModOption("a:loud", Some(""))] {
            assert!(at(&f).update(&[bad], &[]).is_err());
        }
    }

    #[test]
    fn replaces_and_inserts_keeping_comments_order_and_other_keys() {
        let s = Scratch::new("edit");
        let f = s.file("settings.toml");
        fs::write(&f, "# head\n[audio]\nvolume = 10\n\n[frame]\n  latency = 2\r\n# tail").unwrap();
        let out = at(&f).update(&[Change::Set("audio.volume", "55"), Change::Set("frame.max_fps", "30")], &[]).unwrap();
        assert_eq!(
            (out.audio.volume, out.frame.max_fps, out.frame.latency, out.source.as_deref()),
            (55, Some(30), 2, Some(f.as_path()))
        );
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "# head\n[audio]\nvolume = 55\n\n[frame]\n  latency = 2\r\n# tail\r\nmax_fps = 30\r\n"
        );
        assert_eq!(Settings::load(Some(&f), None).unwrap(), out);
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"], "no stage left behind");
    }

    #[test]
    fn absent_file_is_created_with_its_directory() {
        let s = Scratch::new("create");
        let f = s.file("new/dir/settings.toml");
        let out = at(&f).update(&[Change::Set("frame.max_fps", "60")], &[]).unwrap();
        assert_eq!(out.frame.max_fps, Some(60));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[frame]\nmax_fps = 60\n");
    }

    /// A set replaces the commented-out default line of the generated file in place, and a reset puts it back.
    #[test]
    fn set_replaces_the_commented_default_and_reset_puts_it_back() {
        let s = Scratch::new("generated");
        let f = s.file("settings.toml");
        fs::write(&f, default_settings_text()).unwrap();
        let out = at(&f)
            .update(&[Change::Set("graphics.backend", "vulkan"), Change::Set("audio.volume", "40")], &[])
            .unwrap();
        assert_eq!((out.graphics.backend, out.audio.volume), (Backend::Vulkan, 40));
        let text = fs::read_to_string(&f).unwrap();
        assert!(text.contains("\nbackend = \"vulkan\"\n") && text.contains("\nvolume = 40\n"), "{text}");
        assert!(!text.contains("# backend =") && !text.contains("# volume ="), "{text}");
        let back = at(&f).update(&[Change::Reset("graphics.backend"), Change::Reset("audio.volume")], &[]).unwrap();
        assert_eq!((back.graphics.backend, back.audio.volume), (Backend::Auto, Settings::default().audio.volume));
        assert_eq!(fs::read_to_string(&f).unwrap(), default_settings_text());
        // Resetting what is already at its default changes nothing.
        at(&f).update(&[Change::Reset("graphics.backend")], &[]).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), default_settings_text());
    }

    #[test]
    fn a_reset_comments_the_live_line_out_with_the_default() {
        let s = Scratch::new("reset-live");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 5\nenabled = false\n").unwrap();
        let out = at(&f).update(&[Change::Reset("audio.volume")], &[]).unwrap();
        assert_eq!((out.audio.volume, out.audio.enabled), (Settings::default().audio.volume, Some(false)));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\n# volume = 50\nenabled = false\n");
        // A key with no default is commented out bare.
        fs::write(&f, "[game]\nseed = 7\n").unwrap();
        at(&f).update(&[Change::Reset("game.seed")], &[]).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "[game]\n# seed =\n");
    }

    #[test]
    fn keys_go_to_the_end_of_their_section_and_missing_sections_are_appended() {
        let s = Scratch::new("sections");
        let f = s.file("settings.toml");
        fs::write(&f, "[frame]\nlatency = 2\n\n[audio]\nvolume = 1\n").unwrap();
        at(&f).update(&[Change::Set("frame.max_fps", "30")], &[]).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "[frame]\nlatency = 2\nmax_fps = 30\n\n[audio]\nvolume = 1\n");
        at(&f).update(&[Change::Set("wallpaper.idle_pause_s", "60")], &[]).unwrap();
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "[frame]\nlatency = 2\nmax_fps = 30\n\n[audio]\nvolume = 1\n\n[wallpaper]\nidle_pause_s = 60\n"
        );
        // A key of another section with the same short name is left alone.
        fs::write(&f, "[wallpaper]\nidle_pause_s = 5\n[frame]\npresent_mode = \"immediate\"\n").unwrap();
        let out = at(&f).update(&[Change::Set("frame.present_mode", "mailbox")], &[]).unwrap();
        assert!(out.frame.present_mode == crate::PresentMode::Mailbox && out.wallpaper.idle_pause_s == 5);
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "[wallpaper]\nidle_pause_s = 5\n[frame]\npresent_mode = \"mailbox\"\n"
        );
    }

    #[test]
    fn values_are_written_as_toml_literals() {
        let s = Scratch::new("literals");
        let f = s.file("settings.toml");
        let out = at(&f)
            .update(
                &[
                    Change::Set("game.speed_presets", "0.5,1,2"),
                    Change::Set("paths.content", "my content"),
                    Change::Set("game.autobuy", "on"),
                    Change::Set("controls.speed_key", "q"),
                ],
                &[],
            )
            .unwrap();
        assert_eq!(out.game.speed_presets, [500, 1000, 2000]);
        assert!(out.game.autobuy);
        assert_eq!(out.controls.speed, Some(Binding::key(BoundKey::Q)));
        let text = fs::read_to_string(&f).unwrap();
        assert!(text.contains("speed_presets = [0.5, 1.0, 2.0]\n"), "{text}");
        assert!(text.contains("content = \"my content\"\n") && text.contains("autobuy = true\n"), "{text}");
        assert!(text.contains("speed_key = \"q\"\n"), "{text}");
        assert_eq!(Settings::load(Some(&f), None).unwrap(), out);
    }

    #[test]
    fn reset_all_replaces_the_file_even_when_it_no_longer_parses() {
        let s = Scratch::new("reset-all");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 5\n").unwrap();
        let out = at(&f).reset_all(&[]).unwrap();
        assert_eq!((out.audio.volume, out.source.as_deref()), (Settings::default().audio.volume, Some(f.as_path())));
        assert_eq!(fs::read_to_string(&f).unwrap(), default_settings_text());
        fs::write(&f, "volume=1\nvolume=2\n").unwrap();
        at(&f).reset_all(&[]).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), default_settings_text());
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"]);
    }

    #[test]
    fn rejected_changes_leave_the_file_byte_identical() {
        let s = Scratch::new("reject");
        let f = s.file("settings.toml");
        let before = "# keep\n[audio]\nvolume = 10\n";
        fs::write(&f, before).unwrap();
        for changes in [
            &[Change::Set("audio.volume", "101")][..],
            &[Change::Set("audio.nope", "1")],
            &[Change::Reset("nope")],
            &[Change::Set("audio.volume", "5"), Change::Reset("audio.volume")],
            &[Change::Set("audio.volume", " 5")],
            &[Change::Set("audio.volume", "5\n[display]")],
            &[Change::Set("audio.vol=ume", "5")],
            &[Change::Set("frame.present_mode", "maybe")],
            &[Change::Set("window.width", "640")], // width needs height
        ] {
            assert!(matches!(at(&f).update(changes, &[]), Err(SettingsWriteError::Invalid { .. })), "{changes:?}");
            assert_eq!(fs::read_to_string(&f).unwrap(), before, "{changes:?}");
        }
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"]);
    }

    #[test]
    fn an_already_invalid_file_is_refused_not_repaired() {
        let s = Scratch::new("broken");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\nvolume = 2\n").unwrap();
        assert!(matches!(
            at(&f).update(&[Change::Set("frame.present_mode", "mailbox")], &[]),
            Err(SettingsWriteError::Invalid { .. })
        ));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 1\nvolume = 2\n");
    }

    #[test]
    fn original_cfg_and_protected_roots_are_refused() {
        let s = Scratch::new("protected");
        let assets = s.file("assets");
        fs::create_dir_all(&assets).unwrap();
        let cfg = s.file("tsu_han.cfg");
        assert!(matches!(at(&cfg).update(VOLUME_5, &[]), Err(SettingsWriteError::UnsafePath { .. })));
        assert!(matches!(at(&s.file("TSU_HAN.CFG")).update(VOLUME_5, &[]), Err(SettingsWriteError::UnsafePath { .. })));
        let inside = assets.join("settings.toml");
        assert!(matches!(
            at(&inside).update(VOLUME_5, std::slice::from_ref(&assets)),
            Err(SettingsWriteError::UnsafePath { .. })
        ));
        assert!(matches!(
            at(&assets.join("x/settings.toml")).update(VOLUME_5, &[assets]),
            Err(SettingsWriteError::UnsafePath { .. })
        ));
        assert!(!s.file("tsu_han.cfg").exists() && !inside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_file_directory_and_aliases_are_refused() {
        use std::os::unix::fs::symlink;
        let s = Scratch::new("symlink");
        let real = s.file("real.toml");
        fs::write(&real, "[audio]\nvolume = 1\n").unwrap();
        symlink(&real, s.file("link.toml")).unwrap();
        assert!(matches!(at(&s.file("link.toml")).update(VOLUME_5, &[]), Err(SettingsWriteError::UnsafePath { .. })));
        fs::create_dir_all(s.file("d")).unwrap();
        symlink(s.file("d"), s.file("dlink")).unwrap();
        assert!(matches!(
            at(&s.file("dlink/settings.toml")).update(VOLUME_5, &[]),
            Err(SettingsWriteError::UnsafePath { .. })
        ));
        // a symlinked ancestor into a protected root is caught by canonicalization
        let assets = s.file("assets");
        fs::create_dir_all(&assets).unwrap();
        symlink(&assets, s.file("viaparent")).unwrap();
        assert!(matches!(
            at(&s.file("viaparent/new/settings.toml")).update(VOLUME_5, &[assets]),
            Err(SettingsWriteError::UnsafePath { .. })
        ));
        assert_eq!(fs::read_to_string(&real).unwrap(), "[audio]\nvolume = 1\n");
        assert!(!s.file("assets/new").exists());
    }

    #[test]
    fn a_held_lock_reports_busy_without_touching_the_file() {
        let s = Scratch::new("busy");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        let lock =
            fs::File::options().write(true).create(true).truncate(false).open(s.file("settings.toml.lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(matches!(at(&f).update(VOLUME_5, &[]), Err(SettingsWriteError::Busy { .. })));
        drop(lock);
        assert_eq!(at(&f).update(VOLUME_5, &[]).unwrap().audio.volume, 5);
    }

    #[test]
    fn an_outside_writer_between_read_and_publish_is_a_conflict_and_is_not_overwritten() {
        let s = Scratch::new("conflict");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        let theirs = f.clone();
        let result =
            with_hook(move || fs::write(&theirs, "[audio]\nvolume = 2\n").unwrap(), || at(&f).update(VOLUME_5, &[]));
        assert!(matches!(result, Err(SettingsWriteError::Conflict { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 2\n");
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"], "stage removed on conflict");
    }

    #[test]
    fn a_file_created_by_someone_else_during_first_publication_is_a_conflict() {
        let s = Scratch::new("conflict-new");
        let f = s.file("settings.toml");
        let theirs = f.clone();
        let result =
            with_hook(move || fs::write(&theirs, "[audio]\nvolume = 2\n").unwrap(), || at(&f).update(VOLUME_5, &[]));
        assert!(matches!(result, Err(SettingsWriteError::Conflict { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 2\n");
    }

    #[cfg(unix)]
    #[test]
    fn replacing_keeps_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("mode");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
        at(&f).update(VOLUME_5, &[]).unwrap();
        assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o640);
    }

    #[test]
    fn empty_and_unchanged_updates_never_write_or_create() {
        let s = Scratch::new("noop");
        let f = s.file("new/settings.toml");
        assert_eq!(at(&f).update(&[], &[]).unwrap(), at(&f));
        assert!(!s.file("new").exists());
        let g = s.file("settings.toml");
        fs::write(&g, "# c\n[audio]\nvolume = 10\n").unwrap();
        let before = fs::metadata(&g).unwrap().modified().unwrap();
        assert_eq!(at(&g).update(&[Change::Set("audio.volume", "10")], &[]).unwrap().audio.volume, 10);
        assert_eq!(fs::metadata(&g).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_to_string(&g).unwrap(), "# c\n[audio]\nvolume = 10\n");
    }

    #[test]
    fn rejected_update_of_an_absent_file_creates_no_directory_or_lock() {
        let s = Scratch::new("absent-reject");
        let f = s.file("new/settings.toml");
        assert!(matches!(
            at(&f).update(&[Change::Set("window.width", "640")], &[]),
            Err(SettingsWriteError::Invalid { .. })
        ));
        assert!(matches!(
            at(&f).update(&[Change::Set("audio.volume", "999")], &[]),
            Err(SettingsWriteError::Invalid { .. })
        ));
        assert!(!s.file("new").exists());
    }

    #[test]
    fn the_loaded_content_root_is_protected_without_the_caller_passing_it() {
        let s = Scratch::new("self-content");
        let content = s.file("content");
        fs::create_dir_all(&content).unwrap();
        let settings = Settings { content: Some(content.clone()), ..at(&content.join("settings.toml")) };
        assert!(matches!(settings.update(VOLUME_5, &[]), Err(SettingsWriteError::UnsafePath { .. })));
        assert!(!content.join("settings.toml").exists());
    }

    #[test]
    fn result_equals_a_reload_for_relative_path_keys() {
        let s = Scratch::new("reload");
        let f = s.file("settings.toml");
        fs::write(&f, "[paths]\ncontent = \"./content\"\n").unwrap();
        let out = at(&f).update(&[Change::Set("paths.saves", "saves")], &[]).unwrap();
        assert_eq!(Settings::load(Some(&f), None).unwrap(), out);
    }

    #[test]
    fn a_failing_pre_publish_reread_removes_the_stage_and_publishes_nothing() {
        let s = Scratch::new("reread");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        let theirs = f.clone();
        let result = with_hook(
            move || {
                fs::remove_file(&theirs).unwrap();
                fs::create_dir(&theirs).unwrap();
            },
            || at(&f).update(VOLUME_5, &[]),
        );
        assert!(matches!(result, Err(SettingsWriteError::UnsafePath { .. })));
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"], "no orphan stage");
    }

    #[cfg(unix)]
    #[test]
    fn read_only_files_are_refused_and_the_stage_is_never_world_readable_first() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("readonly");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(matches!(at(&f).update(VOLUME_5, &[]), Err(SettingsWriteError::UnsafePath { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 1\n");
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let probe = seen.clone();
        let dir = f.parent().unwrap().to_owned();
        with_hook(
            move || {
                for e in fs::read_dir(&dir).unwrap().map(Result::unwrap) {
                    if e.file_name().to_string_lossy().ends_with(".stage") {
                        probe.set(e.metadata().unwrap().permissions().mode() & 0o777);
                    }
                }
            },
            || at(&f).update(VOLUME_5, &[]).unwrap(),
        );
        assert_eq!(seen.get(), 0o600);
    }

    /// A file that states a table or key in a spelling the line editor does not follow is refused, never edited into
    /// a duplicate.
    #[test]
    fn other_spellings_of_a_table_or_key_are_refused_untouched() {
        let s = Scratch::new("spelling");
        let f = s.file("settings.toml");
        for before in [
            "[ audio ]\nvolume = 1\n",
            "[\"audio\"]\nvolume = 1\n",
            "[audio]\n\"volume\" = 1\n",
            "audio = { volume = 1 }\n",
        ] {
            fs::write(&f, before).unwrap();
            let result = at(&f).update(VOLUME_5, &[]);
            assert!(
                matches!(&result, Err(SettingsWriteError::Invalid { reason: Rejection::Unsupported { .. } })),
                "{before:?}: {result:?}"
            );
            assert_eq!(fs::read_to_string(&f).unwrap(), before, "{before:?}");
        }
        // A table that only exists through its sub-tables is appended, not refused.
        fs::write(&f, "[wallpaper.controls]\ncamera_key = \"q\"\n").unwrap();
        at(&f).update(&[Change::Set("wallpaper.idle_pause_s", "9")], &[]).unwrap();
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "[wallpaper.controls]\ncamera_key = \"q\"\n\n[wallpaper]\nidle_pause_s = 9\n"
        );
    }

    /// Several changes are planned against the original lines: keys of one table keep their order, and a table
    /// the file lacks is appended once with all its keys.
    #[test]
    fn many_changes_share_tables_and_keep_order() {
        let s = Scratch::new("many");
        let f = s.file("settings.toml");
        fs::write(&f, "[frame]\nlatency = 2\n\n[audio]\nvolume = 1").unwrap();
        at(&f)
            .update(
                &[
                    Change::Set("frame.max_fps", "30"),
                    Change::Set("wallpaper.idle_pause_s", "9"),
                    Change::Set("audio.enabled", "off"),
                    Change::Set("frame.present_mode", "mailbox"),
                    Change::Set("wallpaper.pause_on_battery", "off"),
                    Change::Reset("audio.volume"),
                ],
                &[],
            )
            .unwrap();
        assert_eq!(
            fs::read_to_string(&f).unwrap(),
            "[frame]\nlatency = 2\nmax_fps = 30\npresent_mode = \"mailbox\"\n\n[audio]\n# volume = 50\nenabled = false\n\n[wallpaper]\nidle_pause_s = 9\npause_on_battery = false\n"
        );
    }

    #[test]
    fn a_publication_state_reads_as_a_sentence() {
        for (publication, text) in [
            (Publication::NotPublished, "the previous file is untouched"),
            (Publication::Published, "the new file is in place"),
            (Publication::StateUnverified, "the file may or may not have been replaced"),
        ] {
            let error = io_err(Path::new("/x/settings.toml"), "replace", io::Error::other("denied"), publication);
            assert!(error.to_string().ends_with(&format!("denied ({text})")), "{error}");
        }
    }
}
