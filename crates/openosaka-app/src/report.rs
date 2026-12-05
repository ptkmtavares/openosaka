//! `openosaka report` and the crash report: a recorded play session (see `openosaka_runtime::journal`) packaged into one zip
//! to attach to a bug report.
//!
//! The zip holds the session folder as it is (`header.json`, `journal.jsonl`, `start.osaka`, `start.routine`,
//! `marks/*.png`, `crash.json`) plus the output of `doctor --json --no-gpu` as `doctor.json`. The settings the session
//! ran with, with `--set` and `--preset` applied, are the `settings` of `header.json`; the settings file on disk is not
//! included, because it may have changed since the session.
//! `debug replay` reads it back.
use std::{
    error::Error,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use openosaka_config::{REPORTS_DIR, cli::SettingsArgs, default_state_dir};
use openosaka_runtime::journal::{self, EntryKind, LOCK_FILE, SESSIONS_DIR};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{AppError, cli::ReportArgs, doctor};

/// The `doctor --json` output inside the zip.
const DOCTOR_ENTRY: &str = "doctor.json";
/// What the user is told about the zip's content.
const PRIVACY: &str = "It contains your settings, file paths and save progress; attach it to the bug report.";

/// The settings arguments of this process, kept for the crash hook (which has nothing else to find the settings with).
static ARGS: OnceLock<SettingsArgs> = OnceLock::new();
/// Distinguishes report stages created by this process.
static REPORT_STAGES: AtomicU64 = AtomicU64::new(0);

/// Remembers the settings arguments for [`on_crash`]; the first call wins.
pub(crate) fn remember(args: &SettingsArgs) {
    drop(ARGS.set(args.clone()));
}

/// `openosaka report`.
pub(crate) fn run(args: &SettingsArgs, report: ReportArgs) -> Result<(), AppError> {
    let state = default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS)
        .ok_or("no state directory (XDG_STATE_HOME/HOME, LOCALAPPDATA): no sessions are recorded")?;
    let root = state.join(SESSIONS_DIR);
    if report.list {
        return list(&root);
    }
    let session = report.session.as_deref().unwrap_or("latest");
    let dir = if session == "latest" {
        journal::sessions(&root).pop().ok_or_else(|| format!("no recorded sessions in {}", root.display()))?
    } else {
        let dir = root.join(session);
        if journal::session_id(session).is_none() || !dir.is_dir() {
            return Err(format!(
                "no session `{}` in {} (`openosaka report --list` lists them)",
                session,
                root.display()
            )
            .into());
        }
        dir
    };
    let out = match report.out {
        Some(out) => out,
        None => default_out(&dir).ok_or("the session folder has no state directory above it")?,
    };
    package(&dir, args, &out)?;
    println!("{}", out.display());
    println!("{PRIVACY}");
    Ok(())
}

/// The panic hook's `after`: packages the crashed session and says where the zip is.
pub(crate) fn on_crash(session: &Path) {
    let args = ARGS.get().cloned().unwrap_or_default();
    let Some(out) = default_out(session) else {
        crate::write_fatal(format_args!("openosaka crashed; the session journal is in {}", session.display()));
        return;
    };
    match package(session, &args, &out) {
        Ok(()) => {
            crate::write_fatal(format_args!("openosaka crashed; bug report saved to {}\n{PRIVACY}", out.display()))
        }
        Err(error) => crate::write_fatal(format_args!(
            "openosaka crashed; the bug report could not be saved ({error}); the session journal is in {}",
            session.display()
        )),
    }
}

/// Writes a screenshot of the in-game bug mark: an RGBA image of `size` as a PNG.
#[cfg(feature = "window")]
pub(crate) fn write_png(path: &Path, size: (u32, u32), rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let file = File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
    crate::png::encode(io::BufWriter::new(file), size, rgba).map_err(|error| format!("{}: {error}", path.display()))
}

/// `<state>/reports/openosaka-report-<id>.zip` for the session folder `<state>/sessions/<id>`.
fn default_out(session: &Path) -> Option<PathBuf> {
    let id = session.file_name()?.to_string_lossy();
    let state = session.parent()?.parent()?;
    Some(state.join(REPORTS_DIR).join(format!("openosaka-report-{id}.zip")))
}

/// One line per session folder, oldest first.
fn list(root: &Path) -> Result<(), AppError> {
    let sessions = journal::sessions(root);
    if sessions.is_empty() {
        println!("no recorded sessions in {}", root.display());
        return Ok(());
    }
    for dir in sessions {
        println!("{}", summary(&dir));
    }
    Ok(())
}

/// `<id>  started <unix>  <frontend>  seed <seed>  update <last>  marks <n>[  crashed][  running]`.
fn summary(dir: &Path) -> String {
    let id = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let mut line = match journal::read_dir(dir) {
        Ok((header, entries)) => {
            let last = entries.last().map_or(0, |entry| entry.u);
            let marks = entries.iter().filter(|entry| matches!(entry.kind, EntryKind::Mark { .. })).count();
            format!(
                "{id}  started {}  {}  seed {}  update {last}  marks {marks}",
                header.started_unix, header.frontend, header.seed
            )
        }
        Err(error) => format!("{id}  unreadable: {error}"),
    };
    if dir.join(journal::CRASH_FILE).is_file() {
        line.push_str("  crashed");
    }
    if journal::is_running(dir) {
        line.push_str("  running");
    }
    line
}

/// Zips the session folder `session` with the doctor report into `out`.
fn package(session: &Path, args: &SettingsArgs, out: &Path) -> Result<(), Box<dyn Error>> {
    let parent = out.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let session_root = session.canonicalize()?;
    if existing_ancestor(parent)?.starts_with(&session_root) {
        return Err(format!("report output must be outside the session: {}", out.display()).into());
    }
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    if parent.starts_with(&session_root) {
        return Err(format!("report output must be outside the session: {}", out.display()).into());
    }
    let name = out.file_name().ok_or("report output has no file name")?;
    let stage = parent.join(format!(
        ".{}.{}.{}.stage",
        name.to_string_lossy(),
        std::process::id(),
        REPORT_STAGES.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&stage)?;
    let result = write_zip(session, args, file).and_then(|()| {
        fs::rename(&stage, parent.join(name))?;
        Ok(())
    });
    if result.is_err() {
        drop(fs::remove_file(&stage));
    }
    result
}

/// Resolves the existing prefix before creating the remaining output directories.
fn existing_ancestor(path: &Path) -> io::Result<PathBuf> {
    let mut existing = std::path::absolute(path)?;
    loop {
        match fs::symlink_metadata(&existing) {
            Ok(_) => return existing.canonicalize(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !matches!(existing.components().next_back(), Some(std::path::Component::Normal(_))) {
                    return Err(error);
                }
                existing.pop();
            }
            Err(error) => return Err(error),
        }
    }
}

fn write_zip(session: &Path, args: &SettingsArgs, file: File) -> Result<(), Box<dyn Error>> {
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    add_dir(&mut zip, session, "", options)?;
    zip.start_file(DOCTOR_ENTRY, options)?;
    zip.write_all(serde_json::to_string_pretty(&doctor::Report::collect(args, false).to_json())?.as_bytes())?;
    zip.finish()?.sync_all()?;
    Ok(())
}

/// Adds every file under `dir` as `<prefix><relative path>`; the lock file is not part of a session's content.
fn add_dir(
    zip: &mut ZipWriter<File>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
) -> Result<(), Box<dyn Error>> {
    if fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(format!("session contains a symbolic link: {}", dir.display()).into());
    }
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(format!("session contains a symbolic link: {}", path.display()).into());
        }
        if file_type.is_dir() {
            add_dir(zip, &path, &format!("{prefix}{name}/"), options)?;
        } else if name != LOCK_FILE {
            zip.start_file(format!("{prefix}{name}"), options)?;
            io::copy(&mut File::open(&path)?, zip)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_packages_session_files() {
        use std::io::Read;

        let scratch = openosaka_testkit::Scratch::new("report-package");
        let session = scratch.join("session");
        fs::create_dir_all(session.join("marks")).unwrap();
        fs::write(session.join("header.json"), b"header").unwrap();
        fs::write(session.join("marks/mark.png"), b"image").unwrap();
        let out = scratch.join("report.zip");
        fs::write(&out, b"old report").unwrap();
        package(&session, &SettingsArgs::default(), &out).unwrap();

        let mut zip = zip::ZipArchive::new(File::open(out).unwrap()).unwrap();
        for (name, expected) in [("header.json", "header"), ("marks/mark.png", "image")] {
            let mut content = String::new();
            zip.by_name(name).unwrap().read_to_string(&mut content).unwrap();
            assert_eq!(content, expected);
        }
        assert!(zip.by_name(DOCTOR_ENTRY).is_ok());
        assert_eq!(fs::read_dir(&*scratch).unwrap().count(), 2);
        let nested = scratch.join("new/nested/report.zip");
        package(&session, &SettingsArgs::default(), &nested).unwrap();
        assert!(zip::ZipArchive::new(File::open(nested).unwrap()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn report_rejects_symlinks_and_removes_incomplete_zip() {
        use std::os::unix::fs::symlink;

        let scratch = openosaka_testkit::Scratch::new("report-symlinks");
        let session = scratch.join("session");
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("a-normal"), b"session").unwrap();
        let external = scratch.join("external");
        fs::write(&external, b"private").unwrap();
        let out = scratch.join("report.zip");
        fs::write(&out, b"previous report").unwrap();
        for (target, link) in [(&external, session.join("z-external")), (&session, session.join("z-cycle"))] {
            symlink(target, &link).unwrap();
            let error = package(&session, &SettingsArgs::default(), &out).unwrap_err();
            assert!(error.to_string().contains("symbolic link"), "{error}");
            assert!(error.to_string().contains(&link.display().to_string()), "{error}");
            assert_eq!(fs::read(&out).unwrap(), b"previous report");
            fs::remove_file(link).unwrap();
        }
        let root_link = scratch.join("linked-session");
        symlink(&session, &root_link).unwrap();
        assert!(package(&root_link, &SettingsArgs::default(), &out).unwrap_err().to_string().contains("symbolic link"));
        assert_eq!(fs::read(&out).unwrap(), b"previous report");
        assert_eq!(fs::read(&external).unwrap(), b"private");
        assert_eq!(fs::read_dir(&*scratch).unwrap().count(), 4);
    }

    #[test]
    fn report_rejects_output_inside_session() {
        let scratch = openosaka_testkit::Scratch::new("report-inside-session");
        let session = scratch.join("session");
        fs::create_dir_all(session.join("marks")).unwrap();
        let out = session.join("marks/report.zip");
        fs::write(&out, b"old report").unwrap();
        assert!(package(&session, &SettingsArgs::default(), &out).is_err());
        assert_eq!(fs::read(&out).unwrap(), b"old report");
        assert!(package(&session, &SettingsArgs::default(), &session.join("new/nested/report.zip")).is_err());
        assert!(!session.join("new").exists());
        assert_eq!(fs::read_dir(session.join("marks")).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn report_rejects_output_through_a_link_to_session() {
        use std::os::unix::fs::symlink;

        let scratch = openosaka_testkit::Scratch::new("report-linked-output");
        let session = scratch.join("session");
        fs::create_dir_all(&session).unwrap();
        let alias = scratch.join("alias");
        symlink(&session, &alias).unwrap();
        assert!(package(&session, &SettingsArgs::default(), &alias.join("new/nested/report.zip")).is_err());
        assert_eq!(fs::read_dir(&session).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn crash_reporting_tolerates_unwritable_stderr() {
        const CHILD: &str = "OPENOSAKA_TEST_CRASH_STDERR_CHILD";
        if std::env::var_os(CHILD).is_some() {
            on_crash(Path::new(""));
            return;
        }
        let scratch = openosaka_testkit::Scratch::new("crash-stderr");
        let path = scratch.join("read-only");
        fs::write(&path, b"").unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "report::tests::crash_reporting_tolerates_unwritable_stderr"])
            .env(CHILD, "1")
            .stderr(File::open(path).unwrap())
            .output()
            .unwrap();
        assert!(output.status.success(), "child failed: {:?}", output.status);
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "child ran no test");
    }

    #[test]
    fn the_default_report_goes_where_the_trays_open_the_reports_folder() {
        let scratch = openosaka_testkit::Scratch::new("report-path");
        let root = scratch.join("state");
        for (windows, variable) in [(false, "XDG_STATE_HOME"), (true, "LOCALAPPDATA")] {
            let env = |key: &str| (key == variable).then(|| root.as_os_str().to_owned());
            let state = default_state_dir(env, windows).unwrap();
            let session = state.join(SESSIONS_DIR).join("1700000000-42");
            let out = default_out(&session).unwrap();
            assert_eq!(out.parent(), openosaka_config::default_reports_dir(env, windows).as_deref());
            assert_eq!(out.file_name().unwrap(), "openosaka-report-1700000000-42.zip");
        }
    }
}
