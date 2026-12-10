//! `openosaka doctor`: one line per environment check (build, settings, content, mods, profile, graphics, sound,
//! wallpaper plugin, session journal), each with the command that fixes it. Nothing is created or changed except a
//! short-lived probe file when the profile folder is checked for write access. `doctor --json` prints the same
//! checks for tools; the bug report embeds it ([`Report::to_json`]).
use std::{
    fs, io,
    path::{Path, PathBuf},
    process,
};

use openosaka_config::{
    Mode, SaveName, Settings,
    cli::{PersistenceArgs, SettingsArgs},
    default_state_dir,
};
use openosaka_content::ContentStore;
use openosaka_runtime::{
    journal::content_fingerprint,
    persistence::{BACKUP, LOCK, PRIMARY},
};
use serde_json::{Value, json};

use crate::{AppError, cli::DoctorArgs};

/// Side of the offscreen image the graphics check renders to.
#[cfg(feature = "window")]
const GPU_PROBE_SIZE: u32 = 64;
/// Bytes in a mebibyte, for the journal size.
const MIB: f64 = 1024.0 * 1024.0;

/// The outcome of one check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// Nothing to do.
    Ok,
    /// Works, but something deserves attention.
    Warn,
    /// The game cannot run (or this feature cannot work) as it is.
    Fail,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Ok => "[ ok ]",
            Self::Warn => "[warn]",
            Self::Fail => "[FAIL]",
        }
    }
}

/// One check of `doctor`.
#[derive(Clone, Debug)]
pub(crate) struct Check {
    /// What was checked (`build`, `settings`, `content`, ...).
    pub name: &'static str,
    /// The outcome.
    pub status: Status,
    /// What was found.
    pub detail: String,
    /// What to do about a warning or failure.
    pub fix: Option<String>,
}

impl Check {
    fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Self { name, status, detail: detail.into(), fix: None }
    }

    fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Ok, detail)
    }

    fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }
}

/// The checks of one `doctor` run.
#[derive(Clone, Debug)]
pub(crate) struct Report {
    /// The checks, in the order they ran.
    pub checks: Vec<Check>,
}

impl Report {
    /// Runs every check. `gpu` = false skips the graphics check (`doctor --no-gpu`, the bug report). A settings file
    /// that does not load fails the `settings` check and leaves out the checks that need the settings.
    pub(crate) fn collect(args: &SettingsArgs, gpu: bool) -> Self {
        let loaded = args.load_existing(Some(Mode::Window));
        let settings = loaded.as_ref().ok();
        let mut checks = vec![build_check(), settings_check(args, &loaded)];
        if let Some(settings) = settings {
            let content = settings.content_dir().map_err(|error| error.to_string());
            checks.push(content_check(&content));
            if let Ok(content) = &content {
                checks.push(mods_check(settings, content));
            }
            checks.push(profile_check(settings));
            #[cfg(feature = "window")]
            if gpu {
                checks.extend(gpu_checks(settings));
            }
            #[cfg(not(feature = "window"))]
            let _ = gpu;
            #[cfg(feature = "audio")]
            checks.push(audio_check(settings));
            if settings.mode == Mode::Wallpaper {
                checks.push(wallpaper_check());
            }
        }
        checks.push(journal_check(settings));
        Self { checks }
    }

    /// How many checks failed.
    pub(crate) fn failed(&self) -> usize {
        self.checks.iter().filter(|check| check.status == Status::Fail).count()
    }

    /// `{"build": {...}, "checks": [{"name", "status", "detail", "fix"}]}`.
    pub(crate) fn to_json(&self) -> Value {
        let info = crate::build_info();
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|check| {
                json!({
                    "name": check.name,
                    "status": check.status.name(),
                    "detail": check.detail,
                    "fix": check.fix,
                })
            })
            .collect();
        json!({ "build": info, "checks": checks })
    }

    fn print(&self) {
        for check in &self.checks {
            println!("{} {}: {}", check.status.tag(), check.name, check.detail);
            if let Some(fix) = &check.fix {
                println!("  fix: {fix}");
            }
        }
    }
}

/// `openosaka doctor`; fails (exit status 1) when any check failed.
pub(crate) fn run(args: &SettingsArgs, doctor: DoctorArgs) -> Result<(), AppError> {
    let report = Report::collect(args, !doctor.no_gpu);
    if doctor.json {
        println!("{}", serde_json::to_string_pretty(&report.to_json())?);
    } else {
        report.print();
    }
    match report.failed() {
        0 => Ok(()),
        failed => Err(format!("{failed} check(s) failed").into()),
    }
}

fn build_check() -> Check {
    let info = crate::build_info();
    let modified = if info.dirty == Some(true) { ", modified" } else { "" };
    Check::ok(
        "build",
        format!(
            "openosaka {} (commit {}{modified}, {}, {}); features: {}",
            info.version,
            info.commit,
            info.profile,
            info.target,
            info.features.join(" ")
        ),
    )
}

fn settings_check(args: &SettingsArgs, loaded: &io::Result<Settings>) -> Check {
    let default = || openosaka_config::default_path(openosaka_config::host_env, openosaka_config::IS_WINDOWS);
    let settings = match loaded {
        Ok(settings) => settings,
        Err(error) => {
            return Check::new("settings", Status::Fail, error.to_string()).with_fix(
                "`openosaka config edit` opens the file; `openosaka config reset --all` replaces it with the defaults",
            );
        }
    };
    if let Some(warning) = crate::old_format_warning(args) {
        let detail = warning.strip_prefix("warning: ").unwrap_or(&warning).to_owned();
        return Check::new("settings", Status::Warn, detail).with_fix(
            "set what you need again with `openosaka config set KEY VALUE` (`openosaka config explain` lists the keys)",
        );
    }
    match &settings.source {
        Some(path) => Check::ok("settings", format!("{} (valid)", path.display())),
        None => Check::ok(
            "settings",
            format!(
                "no settings file yet: the defaults are in use ({})",
                default().map_or_else(
                    || "no default location".to_owned(),
                    |path| format!("it is created at {}", path.display())
                )
            ),
        ),
    }
}

fn content_check(content: &Result<PathBuf, String>) -> Check {
    const IMPORT: &str = "openosaka import --game <original-game-dir>";
    let dir = match content {
        Ok(dir) => dir,
        Err(message) => return Check::new("content", Status::Fail, message.clone()).with_fix(IMPORT),
    };
    match content_fingerprint(dir) {
        Ok(fingerprint) => Check::ok("content", format!("{} (fingerprint blake3:{fingerprint})", dir.display())),
        Err(error) => Check::new("content", Status::Fail, error.to_string()).with_fix(IMPORT),
    }
}

fn mods_check(settings: &Settings, content: &Path) -> Check {
    let mods_dir = settings.mods_dir();
    let opened = match ContentStore::open_with_mods(content, &mods_dir) {
        Ok(store) => store,
        Err(error) => {
            return Check::new(
                "mods",
                Status::Fail,
                format!("opening the content with the mods in {}: {error}", mods_dir.display()),
            )
            .with_fix("`openosaka mod list` shows the installed mods; `openosaka import` rebuilds the content");
        }
    };
    // What a play applies: the mods whose rules do not load are left out, each with a warning.
    let resolution = match openosaka_rules::resolve(&opened) {
        Ok(resolution) => resolution,
        Err(error) => {
            return Check::new("mods", Status::Fail, format!("the rules of the mods in {}: {error}", mods_dir.display()))
                .with_fix("`openosaka mod list` shows the installed mods; `openosaka mod enable` and `disable` change which apply");
        }
    };
    let store = resolution.content(&opened);
    let rules = store.rules_fingerprint().map_or_else(String::new, |digest| format!(", rules blake3:{digest}"));
    let applied = match store.mods() {
        [] => "no mods applied".to_owned(),
        mods => format!(
            "{} applied: {}{rules}",
            mods.len(),
            mods.iter().map(|info| format!("{} {}", info.id, info.version)).collect::<Vec<_>>().join(", ")
        ),
    };
    if store.warnings().is_empty() {
        return Check::ok("mods", format!("{applied} ({})", mods_dir.display()));
    }
    Check::new("mods", Status::Warn, format!("{applied}; {}", store.warnings().join("; ")))
        .with_fix("`openosaka mod build <id>` converts a mod again; `openosaka mod list` shows what the game applies")
}

fn profile_check(settings: &Settings) -> Check {
    let persistence = settings.persistence(
        &PersistenceArgs::default(),
        false,
        openosaka_config::host_env,
        openosaka_config::IS_WINDOWS,
    );
    let persistence = match persistence {
        Ok(Some(persistence)) => persistence,
        Ok(None) => return Check::ok("profile", "progress is not saved (game.persistence = false)"),
        Err(error) => {
            return Check::new("profile", Status::Fail, error.to_string())
                .with_fix("set a folder with `openosaka config set paths.saves <dir>`");
        }
    };
    let dir = persistence.dir();
    if let Err(error) = writable(&dir) {
        return Check::new("profile", Status::Fail, format!("{} is not writable: {error}", dir.display()))
            .with_fix("pick a folder you can write to: `openosaka config set paths.saves <dir>`");
    }
    let save = match fs::metadata(dir.join(PRIMARY)) {
        Ok(meta) if meta.is_file() => format!("save `{}`, {PRIMARY} {} bytes", persistence.save, meta.len()),
        Ok(_) => {
            return Check::new("profile", Status::Fail, format!("{} is not a regular file", dir.join(PRIMARY).display()))
                .with_fix("the save file must be a readable regular file; `openosaka --set game.save=NAME play --recover-backup` restores the backup");
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if persistence.save.as_str() != SaveName::DEFAULT && !dir.join(BACKUP).exists() {
                let name = &persistence.save;
                return Check::new(
                    "profile",
                    Status::Fail,
                    format!("game.save is `{name}`, which is not a save in {}", persistence.saves.root.display()),
                )
                .with_fix(format!(
                    "`openosaka save create {name}` makes it, or `openosaka save use NAME` picks another save"
                ));
            }
            let earlier = persistence.saves.legacy.as_ref().filter(|legacy| legacy.join(PRIMARY).exists());
            match earlier {
                Some(legacy) => format!(
                    "save `{}`, no save yet; the profile in {} moves here at the next start",
                    persistence.save,
                    legacy.display()
                ),
                None => format!("save `{}`, no save yet", persistence.save),
            }
        }
        Err(error) => {
            return Check::new("profile", Status::Fail, format!("{}: {error}", dir.join(PRIMARY).display())).with_fix(
                "the save file must be a readable regular file; `openosaka --set game.save=NAME play --recover-backup` restores the backup",
            );
        }
    };
    let detail = format!("{} ({save})", dir.display());
    match lock_held(&dir.join(LOCK)) {
        Ok(true) => Check::new(
            "profile",
            Status::Warn,
            format!("{detail}; in use by another session ({LOCK} is held)"),
        )
        .with_fix(
            "close the other openosaka, or play with `--persistence off` or another save (`openosaka save list`)",
        ),
        Ok(false) => Check::ok("profile", detail),
        Err(error) => Check::new("profile", Status::Warn, format!("{detail}; could not test {LOCK}: {error}")),
    }
}

/// Whether `dir`, or the nearest folder above it that exists, accepts a new file (the profile folder is created at the
/// first play).
fn writable(dir: &Path) -> io::Result<()> {
    let mut existing = std::path::absolute(dir)?;
    while !existing.exists() {
        if !existing.pop() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no folder of the path exists"));
        }
    }
    let probe = existing.join(format!(".openosaka-doctor-{}", process::id()));
    fs::File::create_new(&probe)?;
    fs::remove_file(&probe)
}

/// Whether another process holds the lock file (the profile of a running session); absent = free.
fn lock_held(lock: &Path) -> io::Result<bool> {
    let file = match fs::File::open(lock) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(feature = "window")]
fn gpu_checks(settings: &Settings) -> Vec<Check> {
    let mut checks = vec![gpu_check(settings)];
    // A chosen adapter is written by name: list the ones wgpu sees, one per line.
    checks.extend(
        openosaka_render::adapter_listing(settings.graphics.backend).into_iter().map(|line| Check::ok("adapter", line)),
    );
    checks
}

#[cfg(feature = "window")]
fn gpu_check(settings: &Settings) -> Check {
    use openosaka_render::{GpuContext, GpuProfile, SceneQuality};
    // The presenter is bound last so it drops before its context.
    match GpuContext::headless(
        (GPU_PROBE_SIZE, GPU_PROBE_SIZE),
        settings.graphics.backend,
        GpuProfile::Interactive,
        &settings.graphics.gpu,
        SceneQuality::from_settings(settings),
    ) {
        Ok((context, _presenter)) => {
            let found = match context.samples() {
                1 => format!("{:?} on {}", context.backend(), context.device_name()),
                samples => format!("{:?} on {}, {samples}x multisampling", context.backend(), context.device_name()),
            };
            let warnings: Vec<&str> = context.warnings().collect();
            if warnings.is_empty() {
                return Check::ok("gpu", found);
            }
            let mut fixes = Vec::new();
            if context.adapter_warning().is_some() {
                fixes.push(
                    "write part of the name of an adapter listed below in `graphics.gpu`, or `openosaka config set graphics.gpu auto`",
                );
            }
            if context.samples_warning().is_some() {
                fixes.push(
                    "lower `graphics.antialiasing` to a level this adapter supports, or `openosaka config set graphics.antialiasing off`",
                );
            }
            Check::new("gpu", Status::Warn, format!("{found}; {}", warnings.join("; "))).with_fix(fixes.join("; "))
        }
        Err(error) => Check::new("gpu", Status::Fail, format!("no usable graphics adapter: {error}")).with_fix(
            "update the graphics driver, or try another backend: `openosaka config set graphics.backend opengl`",
        ),
    }
}

#[cfg(feature = "audio")]
fn audio_check(settings: &Settings) -> Check {
    match openosaka_runtime::probe_audio() {
        Ok(device) => Check::ok("audio", device),
        Err(error) if settings.audio.enabled == Some(false) => {
            Check::ok("audio", format!("sound is off (audio.enabled = false); no output device opens: {error}"))
        }
        Err(error) => Check::new("audio", Status::Warn, format!("no sound output opens: {error}"))
            .with_fix("check the sound server, or play without sound: `openosaka config set audio.enabled off`"),
    }
}

/// Checks that the companion is a file with at least one Linux execute bit; actual execution can still be denied.
#[cfg(feature = "wallpaper")]
fn wallpaper_file_available(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else { return false };
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        metadata.is_file()
    }
}

fn wallpaper_check() -> Check {
    #[cfg(feature = "wallpaper")]
    {
        let name = format!("openosaka-wallpaper{}", std::env::consts::EXE_SUFFIX);
        let plugin = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(&name)));
        match plugin {
            Some(path) if wallpaper_file_available(&path) => {
                Check::ok("wallpaper", format!("app.mode = \"wallpaper\"; plugin {}", path.display()))
            }
            _ => Check::new(
                "wallpaper",
                Status::Fail,
                format!("app.mode = \"wallpaper\" needs an executable {name} plugin next to openosaka"),
            )
            .with_fix(format!("install {name} in the folder of openosaka, or `openosaka config set app.mode window`")),
        }
    }
    #[cfg(not(feature = "wallpaper"))]
    Check::new(
        "wallpaper",
        Status::Warn,
        "app.mode = \"wallpaper\", but this build has no `wallpaper` feature: the game runs in a window",
    )
    .with_fix("use a build with the wallpaper feature, or `openosaka config set app.mode window`")
}

fn journal_check(settings: Option<&Settings>) -> Check {
    if settings.is_some_and(|settings| !settings.debug.journal) {
        return Check::ok("journal", "the session journal is off (debug.journal = false)");
    }
    let Some(state) = default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS) else {
        return Check::new(
            "journal",
            Status::Warn,
            "no state directory (XDG_STATE_HOME/HOME, LOCALAPPDATA): sessions are not recorded",
        );
    };
    let sessions = state.join(openosaka_runtime::journal::SESSIONS_DIR);
    match session_usage(&sessions) {
        Ok((0, _)) => Check::ok("journal", format!("no sessions recorded yet ({})", sessions.display())),
        Ok((count, bytes)) => {
            Check::ok("journal", format!("{count} session(s), {:.1} MiB ({})", bytes as f64 / MIB, sessions.display()))
        }
        Err(error) => Check::new("journal", Status::Warn, format!("{}: {error}", sessions.display()))
            .with_fix("`openosaka report --list` lists the recorded sessions"),
    }
}

/// The number of session folders under `sessions` and the bytes they hold; an absent folder is empty.
fn session_usage(sessions: &Path) -> io::Result<(usize, u64)> {
    let entries = match fs::read_dir(sessions) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((0, 0)),
        Err(error) => return Err(error),
    };
    let (mut count, mut bytes) = (0, 0);
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            count += 1;
            bytes += dir_bytes(&entry.path())?;
        }
    }
    Ok((count, bytes))
}

/// The bytes of the regular files under `dir` (symlinks are not followed).
fn dir_bytes(dir: &Path) -> io::Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            bytes += dir_bytes(&entry.path())?;
        } else if kind.is_file() {
            bytes += entry.metadata()?.len();
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    #[test]
    fn an_absent_sessions_folder_counts_as_no_sessions() {
        let scratch = Scratch::new("doctor-absent");
        assert_eq!(session_usage(&scratch.join("sessions")).expect("usage"), (0, 0));
    }

    #[test]
    fn sessions_are_counted_with_their_nested_bytes() {
        let scratch = Scratch::new("doctor-usage");
        let session = scratch.join("sessions/1-2");
        fs::create_dir_all(session.join("marks")).expect("dirs");
        fs::write(session.join("journal.jsonl"), [0_u8; 10]).expect("journal");
        fs::write(session.join("marks/mark-1.png"), [0_u8; 5]).expect("mark");
        fs::write(scratch.join("sessions/stray.txt"), b"x").expect("stray file");
        assert_eq!(session_usage(&scratch.join("sessions")).expect("usage"), (1, 15));
    }

    #[test]
    fn a_free_lock_file_is_not_held_and_an_absent_one_neither() {
        let scratch = Scratch::new("doctor-lock");
        assert!(!lock_held(&scratch.join(LOCK)).expect("absent"));
        let lock = scratch.join(LOCK);
        fs::write(&lock, b"").expect("lock file");
        assert!(!lock_held(&lock).expect("free"));
        let holder = fs::File::options().write(true).open(&lock).expect("open");
        holder.lock().expect("lock");
        assert!(lock_held(&lock).expect("held"));
    }

    #[test]
    fn the_fingerprint_is_the_blake3_hex_of_the_manifest() {
        let scratch = Scratch::new("doctor-fingerprint");
        fs::create_dir_all(scratch.join("base")).expect("base");
        fs::write(scratch.join("base/content.toml"), b"manifest").expect("manifest");
        assert_eq!(content_fingerprint(&scratch).expect("fingerprint"), blake3::hash(b"manifest").to_hex().to_string());
        assert!(content_fingerprint(&scratch.join("missing")).is_err());
    }

    #[test]
    fn a_probe_file_is_removed_and_a_new_profile_folder_is_writable_through_its_parent() {
        let scratch = Scratch::new("doctor-writable");
        writable(&scratch.join("not/yet/created")).expect("writable");
        assert_eq!(scratch.read_dir().expect("dir").count(), 0);
    }
}
