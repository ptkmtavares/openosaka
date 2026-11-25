//! Safe in-place update of the modern settings file (never the original `tsu_han.cfg`).
//!
//! Single-writer, whole-file publication: lock `<file>.lock` (advisory, never waited on), read the
//! current bytes, edit only the requested `key = value` lines of their `[section]` (comments, other keys,
//! indentation and line endings are kept; a commented-out default line is replaced in place, a key that is in
//! neither form is inserted at the end of its section, a missing section is appended), validate the result with the real [`parse`], stage
//! it next to the file (`create_new`, synced), re-read the file to detect an outside writer, then
//! publish (Unix: atomic `rename`, new file: no-replace hard link) and request a directory sync.
//! Supported local filesystems only; no defence against a hostile same-user process racing the
//! directory, no claim of power-loss durability, and a hard link to a protected file is not detected.
#[cfg(unix)]
use std::fs::File;
use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use super::{Settings, default_path, default_settings_text, keys, parse};
use crate::{Address, Mode, locate};

/// One requested edit of the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change<'a> {
    /// Set `section.key` to command-line text (`on`, `40`, `vulkan`, `0.5,1,2`); the text is validated and turned
    /// into a TOML literal by [`keys::Key::parse_cli`].
    Set(&'a str, &'a str),
    /// Put `section.key` back to its default: its line is commented out again with the default value.
    Reset(&'a str),
}

impl Change<'_> {
    fn name(&self) -> &str {
        match self {
            Change::Set(name, _) | Change::Reset(name) => name,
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
    /// The previous file is untouched (our own stage was removed).
    NotPublished,
    /// The new content is in place; only a follow-up step (directory sync, stage cleanup) failed.
    Published,
    /// Windows rename error: neither published nor rolled back is claimed; the stage is left in place.
    StateUnverified,
}

#[derive(Debug)]
/// Why a settings write failed; each variant says what is known about the file afterwards.
pub enum SettingsWriteError {
    /// No loaded file and no default location (`XDG_CONFIG_HOME`/`HOME`, `APPDATA`).
    NoPath,
    /// Rejected change, or the current/resulting text does not parse; nothing was written.
    Invalid {
        /// Why the change or the resulting text was rejected.
        message: String,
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
            Self::Invalid { message } => write!(f, "settings update rejected: {message}"),
            Self::UnsafePath { path, reason } => write!(f, "refusing settings path {}: {reason}", path.display()),
            Self::Busy { path } => write!(f, "settings file is being updated by another session ({})", path.display()),
            Self::Conflict { path } => {
                write!(f, "settings file {} changed during the update; not written", path.display())
            }
            Self::Io { path, operation, error, publication } => {
                write!(f, "settings {operation} {}: {error} ({publication:?})", path.display())
            }
        }
    }
}

impl std::error::Error for SettingsWriteError {}

use SettingsWriteError as E;

fn invalid(message: impl fmt::Display) -> E {
    E::Invalid { message: message.to_string() }
}
fn unsafe_path(path: &Path, reason: &'static str) -> E {
    E::UnsafePath { path: path.to_owned(), reason }
}
fn io_err(path: &Path, operation: &'static str, error: io::Error, publication: Publication) -> E {
    E::Io { path: path.to_owned(), operation, error, publication }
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
        let path = self.write_path()?;
        if changes.is_empty() {
            return Ok(self.clone()); // no-op: never creates or rewrites a file
        }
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
    fn write_path(&self) -> Result<PathBuf, E> {
        match &self.source {
            Some(path) => Ok(path.clone()),
            None => default_path(|key| std::env::var_os(key), cfg!(windows))
                .filter(|path| path.is_absolute())
                .ok_or(E::NoPath),
        }
    }

    fn roots(&self, protected: &[PathBuf]) -> Vec<PathBuf> {
        let mut roots = protected.to_vec();
        roots.extend(self.content.iter().cloned());
        roots
    }
}

/// Writes the commented default settings to `path` when no file exists there yet; never replaces a file.
pub(crate) fn create_default(path: &Path) -> Result<(), E> {
    update_file_from(path, &default_settings_text(), Op::Changes(&[]), &[], None).map(drop)
}

/// [`Settings::update`] where an absent file starts from the text `initial`.
fn update_file_from(
    path: &Path,
    initial: &str,
    op: Op<'_>,
    protected: &[PathBuf],
    surface: Option<Mode>,
) -> Result<Settings, E> {
    // Same base as `Settings::load`, so the result equals a reload of the published file.
    let base = path.parent().unwrap_or(Path::new(""));
    check_op(op)?;
    let dest = resolve(path, protected)?;
    let dir = dest.parent().ok_or_else(|| unsafe_path(&dest, "settings path has no parent"))?.to_owned();
    let name = dest
        .file_name()
        .ok_or_else(|| unsafe_path(&dest, "settings path has no file name"))?
        .to_string_lossy()
        .into_owned();
    if matches!(fs::symlink_metadata(&dest), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        // absent file: reject an unparsable result before creating any directory or lock
        parse(&apply(initial, op, surface)?, base, surface).map_err(|m| invalid(format!("result rejected: {m}")))?;
    }
    fs::create_dir_all(&dir).map_err(|e| io_err(&dir, "create directory", e, Publication::NotPublished))?;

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
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Err(E::Busy { path: lock_path }),
        Err(fs::TryLockError::Error(e)) => return Err(io_err(&lock_path, "lock", e, Publication::NotPublished)),
    }

    let original = read_current(&dest)?;
    if original.is_some()
        && fs::metadata(&dest)
            .map_err(|e| io_err(&dest, "inspect", e, Publication::NotPublished))?
            .permissions()
            .readonly()
    {
        return Err(unsafe_path(&dest, "settings file is read-only"));
    }
    let text = match (&original, op) {
        // A reset replaces whatever is there, even a file that no longer parses.
        (Some(bytes), Op::Replace(_)) => std::str::from_utf8(bytes).unwrap_or(""),
        (Some(bytes), Op::Changes(_)) => {
            std::str::from_utf8(bytes).map_err(|_| invalid(format!("{}: not valid UTF-8", dest.display())))?
        }
        (None, _) => initial,
    };
    if matches!(op, Op::Changes(_)) {
        parse(text, base, surface).map_err(|m| invalid(format!("current file {}: {m}", dest.display())))?;
    }
    let updated = apply(text, op, surface)?;
    let mut settings = parse(&updated, base, surface).map_err(|m| invalid(format!("result rejected: {m}")))?;
    settings.source = Some(path.to_owned());
    if original.is_some() && updated == text {
        return Ok(settings); // nothing to change: no stage, no publication
    }

    let stage = stage(&dir, &name, updated.as_bytes(), &dest, original.is_some())?;
    #[cfg(test)]
    BEFORE_PUBLISH.with(|h| h.borrow().as_ref().map(|f| f()));
    match read_current(&dest) {
        Ok(now) if now == original => {}
        other => {
            let _ = fs::remove_file(&stage); // our own unique stage
            return Err(match other {
                Ok(_) => E::Conflict { path: dest },
                Err(error) => error,
            });
        }
    }
    publish(&stage, &dest, original.is_some())?;
    #[cfg(unix)]
    File::open(&dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| io_err(&dir, "sync directory", e, Publication::Published))?;
    drop(lock);
    Ok(settings)
}

/// Absolute, canonical-parent settings path outside every protected root.
pub(crate) fn resolve(path: &Path, protected: &[PathBuf]) -> Result<PathBuf, E> {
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
fn check_entry(path: &Path) -> Result<(), E> {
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

fn read_current(path: &Path) -> Result<Option<Vec<u8>>, E> {
    check_entry(path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err(path, "read", e, Publication::NotPublished)),
    }
}

/// Pure request checks; run before any filesystem side effect.
fn check_op(op: Op<'_>) -> Result<(), E> {
    match op {
        Op::Replace(_) => Ok(()),
        Op::Changes(changes) => check_changes(changes),
    }
}

fn check_changes(changes: &[Change<'_>]) -> Result<(), E> {
    for (i, change) in changes.iter().enumerate() {
        let name = change.name();
        if name.is_empty() || name != name.trim() || name.chars().any(char::is_control) {
            return Err(invalid(format!("bad key {name:?}")));
        }
        let key = locate(name).map_err(invalid)?.key;
        if let Change::Set(_, value) = change {
            if *value != value.trim() || value.chars().any(char::is_control) {
                return Err(invalid(format!(
                    "bad value {value:?} for {name}: surrounding whitespace or control characters"
                )));
            }
            key.parse_cli(value).map_err(invalid)?;
        }
        if changes[..i].iter().any(|earlier| earlier.name() == name) {
            return Err(invalid(format!("duplicate change for {name:?}")));
        }
    }
    Ok(())
}

/// The text `op` produces from `text`. `op` must have passed [`check_op`].
fn apply(text: &str, op: Op<'_>, surface: Option<Mode>) -> Result<String, E> {
    match op {
        Op::Replace(replacement) => Ok(replacement.to_owned()),
        Op::Changes(changes) => edit(text, changes, surface),
    }
}

/// Applies the changes one after another; everything else is kept byte for byte.
fn edit(text: &str, changes: &[Change<'_>], surface: Option<Mode>) -> Result<String, E> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = text.to_owned();
    for change in changes {
        out = edit_one(&out, change, eol, surface)?;
    }
    Ok(out)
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

/// One change: replace the key's line in its table, else its commented-out line, else insert it at the end of the
/// table, else append the table. The value that `surface` reads is the one changed: when the file states the key in
/// the table of that frontend (`[wallpaper.controls]`), a change of the shared key goes there, because a change to
/// the shared table would not reach it. Resetting a key in the table of a frontend removes its line, so the frontend
/// reads the shared value again.
fn edit_one(text: &str, change: &Change<'_>, eol: &str, surface: Option<Mode>) -> Result<String, E> {
    let name = change.name();
    let mut address = locate(name).map_err(invalid)?;
    let key = address.key;
    let short = key.short_name();
    let literal = match change {
        Change::Set(_, value) => Some(key.parse_cli(value).map_err(invalid)?.to_string()),
        Change::Reset(_) => None,
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if address.mode.is_none()
        && let Some(mode) = surface
        && key.scope.overridable()
    {
        let own = Address { mode: Some(mode), key };
        if find(&lines, &own.table(), short).live.is_some() {
            address = own;
        }
    }
    let table = address.table();
    let Found { live, commented, last, table_seen } = find(&lines, &table, short);
    let replace_line = |index: usize, line: String| {
        let raw = lines[index];
        let indent = &raw[..raw.len() - raw.trim_start().len()];
        let ending = &raw[raw.trim_end_matches(['\r', '\n']).len()..];
        let mut out = lines[..index].concat();
        out.push_str(&format!("{indent}{line}{ending}"));
        out.push_str(&lines[index + 1..].concat());
        out
    };
    Ok(match (&literal, live, commented) {
        (Some(literal), Some(index), _) | (Some(literal), None, Some(index)) => {
            replace_line(index, format!("{short} = {literal}"))
        }
        (None, Some(index), _) if address.mode.is_some() => {
            let mut out = lines[..index].concat();
            out.push_str(&lines[index + 1..].concat());
            out
        }
        (None, Some(index), _) => replace_line(index, keys::commented_default(key)),
        (None, None, _) => text.to_owned(),
        (Some(literal), None, None) => match last.filter(|_| table_seen) {
            Some(at) => {
                let mut out = lines[..=at].concat();
                if !out.ends_with('\n') {
                    out.push_str(eol);
                }
                out.push_str(&format!("{short} = {literal}{eol}"));
                out.push_str(&lines[at + 1..].concat());
                out
            }
            None => {
                let mut out = text.to_owned();
                if !out.is_empty() {
                    if !out.ends_with('\n') {
                        out.push_str(eol);
                    }
                    out.push_str(eol);
                }
                out.push_str(&format!("[{table}]{eol}{short} = {literal}{eol}"));
                out
            }
        },
    })
}

static STAGES: AtomicU64 = AtomicU64::new(0);

/// Owned `create_new` stage, fully written and synced; removed again on failure.
pub(crate) fn stage(dir: &Path, name: &str, bytes: &[u8], dest: &Path, replace: bool) -> Result<PathBuf, E> {
    let path = dir.join(format!(".{name}.{}.{}.stage", std::process::id(), STAGES.fetch_add(1, Ordering::Relaxed)));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if replace {
        // never more permissive than the file being replaced while content is written
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(&path).map_err(|e| io_err(&path, "create stage", e, Publication::NotPublished))?;
    let result = (|| {
        if replace {
            // keep the mode of the file being replaced, before any content is written
            let perms = fs::metadata(dest).map_err(|e| ("inspect settings file", e))?.permissions();
            fs::set_permissions(&path, perms).map_err(|e| ("set stage permissions", e))?;
        }
        file.write_all(bytes).map_err(|e| ("write stage", e))?;
        file.sync_all().map_err(|e| ("sync stage", e))
    })();
    drop(file);
    if let Err((operation, e)) = result {
        let _ = fs::remove_file(&path);
        return Err(io_err(&path, operation, e, Publication::NotPublished));
    }
    Ok(path)
}

/// `replace`: std rename over the existing file; otherwise no-replace hard link + stage unlink.
pub(crate) fn publish(stage: &Path, dest: &Path, replace: bool) -> Result<(), E> {
    if replace {
        return fs::rename(stage, dest).map_err(|e| {
            if cfg!(windows) {
                return io_err(dest, "replace", e, Publication::StateUnverified);
            }
            let _ = fs::remove_file(stage);
            io_err(dest, "replace", e, Publication::NotPublished)
        });
    }
    if let Err(e) = fs::hard_link(stage, dest) {
        let _ = fs::remove_file(stage);
        return Err(if e.kind() == io::ErrorKind::AlreadyExists {
            E::Conflict { path: dest.to_owned() }
        } else {
            io_err(dest, "publish", e, Publication::NotPublished)
        });
    }
    fs::remove_file(stage).map_err(|e| io_err(stage, "remove stage", e, Publication::Published))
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

    #[test]
    fn replaces_and_inserts_keeping_comments_order_and_other_keys() {
        let s = Scratch::new("edit");
        let f = s.file("settings.toml");
        fs::write(&f, "# head\n[audio]\nvolume = 10\n\n[frame]\n  latency = 2\r\n# tail").unwrap();
        let out = at(&f).update(&[Change::Set("audio.volume", "55"), Change::Set("frame.max_fps", "30")], &[]).unwrap();
        assert_eq!(
            (out.volume, out.frame.max_fps, out.frame.latency, out.source.as_deref()),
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
        assert_eq!((out.graphics.backend, out.volume), (Backend::Vulkan, 40));
        let text = fs::read_to_string(&f).unwrap();
        assert!(text.contains("\nbackend = \"vulkan\"\n") && text.contains("\nvolume = 40\n"), "{text}");
        assert!(!text.contains("# backend =") && !text.contains("# volume ="), "{text}");
        let back = at(&f).update(&[Change::Reset("graphics.backend"), Change::Reset("audio.volume")], &[]).unwrap();
        assert_eq!((back.graphics.backend, back.volume), (Backend::Auto, 100));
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
        assert_eq!((out.volume, out.audio), (100, Some(false)));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\n# volume = 100\nenabled = false\n");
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
        assert!(out.frame.present_mode == crate::PresentMode::Mailbox && out.wallpaper_idle_pause == 5);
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
        assert_eq!(out.speed_presets, [500, 1000, 2000]);
        assert!(out.autobuy);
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
        assert_eq!((out.volume, out.source.as_deref()), (100, Some(f.as_path())));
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
            assert!(matches!(at(&f).update(changes, &[]), Err(E::Invalid { .. })), "{changes:?}");
            assert_eq!(fs::read_to_string(&f).unwrap(), before, "{changes:?}");
        }
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"]);
    }

    #[test]
    fn an_already_invalid_file_is_refused_not_repaired() {
        let s = Scratch::new("broken");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\nvolume = 2\n").unwrap();
        assert!(matches!(at(&f).update(&[Change::Set("frame.present_mode", "mailbox")], &[]), Err(E::Invalid { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 1\nvolume = 2\n");
    }

    #[test]
    fn original_cfg_and_protected_roots_are_refused() {
        let s = Scratch::new("protected");
        let assets = s.file("assets");
        fs::create_dir_all(&assets).unwrap();
        let cfg = s.file("tsu_han.cfg");
        assert!(matches!(at(&cfg).update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
        assert!(matches!(at(&s.file("TSU_HAN.CFG")).update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
        let inside = assets.join("settings.toml");
        assert!(matches!(at(&inside).update(VOLUME_5, std::slice::from_ref(&assets)), Err(E::UnsafePath { .. })));
        assert!(matches!(at(&assets.join("x/settings.toml")).update(VOLUME_5, &[assets]), Err(E::UnsafePath { .. })));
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
        assert!(matches!(at(&s.file("link.toml")).update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
        fs::create_dir_all(s.file("d")).unwrap();
        symlink(s.file("d"), s.file("dlink")).unwrap();
        assert!(matches!(at(&s.file("dlink/settings.toml")).update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
        // a symlinked ancestor into a protected root is caught by canonicalization
        let assets = s.file("assets");
        fs::create_dir_all(&assets).unwrap();
        symlink(&assets, s.file("viaparent")).unwrap();
        assert!(matches!(
            at(&s.file("viaparent/new/settings.toml")).update(VOLUME_5, &[assets]),
            Err(E::UnsafePath { .. })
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
        assert!(matches!(at(&f).update(VOLUME_5, &[]), Err(E::Busy { .. })));
        drop(lock);
        assert_eq!(at(&f).update(VOLUME_5, &[]).unwrap().volume, 5);
    }

    #[test]
    fn an_outside_writer_between_read_and_publish_is_a_conflict_and_is_not_overwritten() {
        let s = Scratch::new("conflict");
        let f = s.file("settings.toml");
        fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
        let theirs = f.clone();
        BEFORE_PUBLISH
            .with(|h| *h.borrow_mut() = Some(Box::new(move || fs::write(&theirs, "[audio]\nvolume = 2\n").unwrap())));
        let result = at(&f).update(VOLUME_5, &[]);
        BEFORE_PUBLISH.with(|h| *h.borrow_mut() = None);
        assert!(matches!(result, Err(E::Conflict { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 2\n");
        assert_eq!(s.entries(), ["settings.toml", "settings.toml.lock"], "stage removed on conflict");
    }

    #[test]
    fn a_file_created_by_someone_else_during_first_publication_is_a_conflict() {
        let s = Scratch::new("conflict-new");
        let f = s.file("settings.toml");
        let theirs = f.clone();
        BEFORE_PUBLISH
            .with(|h| *h.borrow_mut() = Some(Box::new(move || fs::write(&theirs, "[audio]\nvolume = 2\n").unwrap())));
        let result = at(&f).update(VOLUME_5, &[]);
        BEFORE_PUBLISH.with(|h| *h.borrow_mut() = None);
        assert!(matches!(result, Err(E::Conflict { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 2\n");
    }

    #[test]
    fn replacing_keeps_file_permissions() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let s = Scratch::new("mode");
            let f = s.file("settings.toml");
            fs::write(&f, "[audio]\nvolume = 1\n").unwrap();
            fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
            at(&f).update(VOLUME_5, &[]).unwrap();
            assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o640);
        }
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
        assert_eq!(at(&g).update(&[Change::Set("audio.volume", "10")], &[]).unwrap().volume, 10);
        assert_eq!(fs::metadata(&g).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_to_string(&g).unwrap(), "# c\n[audio]\nvolume = 10\n");
    }

    #[test]
    fn rejected_update_of_an_absent_file_creates_no_directory_or_lock() {
        let s = Scratch::new("absent-reject");
        let f = s.file("new/settings.toml");
        assert!(matches!(at(&f).update(&[Change::Set("window.width", "640")], &[]), Err(E::Invalid { .. })));
        assert!(matches!(at(&f).update(&[Change::Set("audio.volume", "999")], &[]), Err(E::Invalid { .. })));
        assert!(!s.file("new").exists());
    }

    #[test]
    fn the_loaded_content_root_is_protected_without_the_caller_passing_it() {
        let s = Scratch::new("self-content");
        let content = s.file("content");
        fs::create_dir_all(&content).unwrap();
        let settings = Settings { content: Some(content.clone()), ..at(&content.join("settings.toml")) };
        assert!(matches!(settings.update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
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
        BEFORE_PUBLISH.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || {
                fs::remove_file(&theirs).unwrap();
                fs::create_dir(&theirs).unwrap();
            }))
        });
        let result = at(&f).update(VOLUME_5, &[]);
        BEFORE_PUBLISH.with(|h| *h.borrow_mut() = None);
        assert!(matches!(result, Err(E::UnsafePath { .. })));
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
        assert!(matches!(at(&f).update(VOLUME_5, &[]), Err(E::UnsafePath { .. })));
        assert_eq!(fs::read_to_string(&f).unwrap(), "[audio]\nvolume = 1\n");
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        let theirs = f.clone();
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let probe = seen.clone();
        BEFORE_PUBLISH.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || {
                for e in fs::read_dir(theirs.parent().unwrap()).unwrap().map(Result::unwrap) {
                    if e.file_name().to_string_lossy().ends_with(".stage") {
                        probe.set(e.metadata().unwrap().permissions().mode() & 0o777);
                    }
                }
            }))
        });
        at(&f).update(VOLUME_5, &[]).unwrap();
        BEFORE_PUBLISH.with(|h| *h.borrow_mut() = None);
        assert_eq!(seen.get(), 0o600);
    }
}
