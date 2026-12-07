//! `openosaka PATH...`: what dropping files on the program's icon, "Open with" or a file manager hands the program. What
//! each path is comes from what is in it: the original game (a folder or `.zip` that holds `tsu_han.exe`: the guided
//! import), a mod (a folder or `.zip` that holds `mod.toml`: `mod add`) or a saved game of the original (`tsu_han.dat`:
//! `import --save`). The result goes to the standard streams, and to a box when no terminal is there to read them.

use std::fs::File;
use std::path::{Path, PathBuf};

use openosaka_config::cli::SettingsArgs;
use openosaka_import::GameSource;
use zip::ZipArchive;

use crate::cli::ImportArgs;
use crate::import::{self, Carry, SaveImport};

/// What a path handed to the program is. The order is the order they are opened in: a mod needs the game's content, so
/// the game comes first whatever order a file manager lists a selection in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// The original game.
    Game,
    /// A saved game of the original (`tsu_han.dat`).
    Save,
    /// A mod.
    Mod,
}

/// Whether the folder or `.zip` at `path` holds a mod manifest at its root. Only a lowercase `.zip` is an archive, as
/// for `mod add` (`openosaka_import::modpack`).
fn holds_mod_manifest(path: &Path) -> bool {
    if path.is_dir() {
        return path.join(openosaka_content::MANIFEST_FILE).is_file();
    }
    path.extension().is_some_and(|extension| extension == "zip")
        && File::open(path)
            .ok()
            .and_then(|file| ZipArchive::new(file).ok())
            .is_some_and(|mut archive| archive.by_name(openosaka_content::MANIFEST_FILE).is_ok())
}

/// What `path` is, or why it is none of the three. The game and the mod are told by what is in them first: a `.dat` is
/// a saved game only when it is no archive of either.
fn classify(path: &Path) -> Result<Kind, String> {
    if !path.exists() {
        return Err(if path.to_string_lossy().starts_with('-') {
            "not an option here: the options go before the paths".to_owned()
        } else {
            "no such file or folder".to_owned()
        });
    }
    if GameSource::open(path).is_ok() {
        return Ok(Kind::Game);
    }
    if holds_mod_manifest(path) {
        return Ok(Kind::Mod);
    }
    if path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dat")) {
        return Ok(Kind::Save);
    }
    Err("not the original game (no tsu_han.exe in it), a mod (a folder or a lowercase .zip with mod.toml in it) or a \
         saved game (a .dat file)"
        .to_owned())
}

/// What to do with the paths handed over.
struct Plan<'a> {
    /// The paths to open, in the order to open them.
    opens: Vec<(&'a Path, Kind)>,
    /// The paths that are nothing, each with why.
    refused: Vec<(&'a Path, String)>,
}

fn plan(paths: &[PathBuf]) -> Plan<'_> {
    let mut plan = Plan { opens: Vec::new(), refused: Vec::new() };
    for path in paths {
        match classify(path) {
            Ok(kind) => plan.opens.push((path.as_path(), kind)),
            Err(reason) => plan.refused.push((path.as_path(), reason)),
        }
    }
    plan.opens.sort_by_key(|(_, kind)| *kind);
    plan
}

/// How opening one path ended.
enum Ended {
    /// Done: the line says what happened. `None` when the guided import already told the user in its own boxes.
    Done(Option<String>),
    /// Not done. `told` when a box already showed the reason.
    Failed { reason: String, told: bool },
}

impl Ended {
    fn failed(reason: impl ToString) -> Self {
        Self::Failed { reason: reason.to_string(), told: false }
    }
}

/// Whether a path can contribute to a desktop summary.
fn dialog_candidate(path: &Path) -> bool {
    cfg!(windows) || path.exists()
}

/// Opens every path, then says what happened; false when any could not be opened. A failure does not stop the others.
/// Results go to the standard streams and, for a desktop start without a terminal, one summary dialog.
/// On non-Windows platforms only existing paths are candidates for this dialog.
pub(crate) fn run(settings: &SettingsArgs, paths: &[PathBuf]) -> bool {
    let Plan { opens, refused } = plan(paths);
    let mut failures = 0usize;
    // What the summary still needs to explain; guided import may have already explained some failures.
    let mut lines: Vec<String> = Vec::new();
    for (path, reason) in &refused {
        failures += 1;
        let line = format!("{}: {reason}", path.display());
        crate::write_fatal(format_args!("openosaka: {line}"));
        if dialog_candidate(path) {
            lines.push(line);
        }
    }
    for (path, kind) in opens {
        match open_one(settings, path, kind) {
            Ended::Done(Some(line)) => {
                println!("{line}");
                lines.push(line);
            }
            Ended::Done(None) => {}
            Ended::Failed { reason, told } => {
                failures += 1;
                let line = format!("{}: {reason}", path.display());
                crate::write_fatal(format_args!("openosaka: {line}"));
                if !told {
                    lines.push(line);
                }
            }
        }
    }
    #[cfg(feature = "wizard")]
    {
        use openosaka_desktop::dialogs::Level;
        let shown = !lines.is_empty()
            && paths.iter().any(|path| dialog_candidate(path))
            && crate::wizard::tell(if failures > 0 { Level::Error } else { Level::Info }, &lines.join("\n"));
        if failures > 0 && (shown || lines.is_empty()) {
            crate::desktop_error_shown();
        }
    }
    #[cfg(all(windows, not(feature = "wizard")))]
    if failures > 0 && !lines.is_empty() {
        crate::windows_error::show_if_unavailable(&lines.join("\n"));
    }
    failures == 0
}

/// Opens one path of the given kind.
fn open_one(settings: &SettingsArgs, path: &Path, kind: Kind) -> Ended {
    match kind {
        Kind::Game => open_game(settings, path),
        Kind::Save => open_save(settings, path),
        Kind::Mod => install_mod(settings, path),
    }
}

/// The original game: the guided import when the desktop can show it and nobody reads a terminal (it asks about the
/// save and settings, and tells the result), else the plain import.
fn open_game(settings: &SettingsArgs, path: &Path) -> Ended {
    #[cfg(feature = "wizard")]
    if crate::wizard::nobody_reads_the_terminal()
        && let Some(outcome) = crate::wizard::guided(settings, Some(path.to_path_buf()))
    {
        return match outcome {
            crate::wizard::Outcome::Imported => Ended::Done(None),
            crate::wizard::Outcome::Cancelled => {
                Ended::Failed { reason: "not imported, the setup was cancelled".to_owned(), told: true }
            }
            crate::wizard::Outcome::Failed(reason) => Ended::Failed { reason, told: true },
        };
    }
    let args = ImportArgs { game: Some(path.to_path_buf()), ..ImportArgs::default() };
    match import::run(&args, settings) {
        Ok(()) => Ended::Done(Some(format!("{}: the original game was imported", path.display()))),
        Err(error) => Ended::failed(error),
    }
}

/// A saved game of the original: what became of it is said as it is, not "imported" when the profile kept its own.
fn open_save(settings: &SettingsArgs, path: &Path) -> Ended {
    let args = ImportArgs { save: Some(path.to_path_buf()), ..ImportArgs::default() };
    match import::run_carrying(&args, settings, Carry::ALL) {
        Ok(SaveImport::Installed) => Ended::Done(Some(format!("{}: the saved game was imported", path.display()))),
        Ok(SaveImport::Kept) => Ended::Done(Some(format!(
            "{}: not imported, the profile already has a save, which was kept",
            path.display()
        ))),
        Ok(SaveImport::PersistenceOff) => {
            Ended::Done(Some(format!("{}: not imported, saving is off in the settings", path.display())))
        }
        Ok(SaveImport::Absent) => Ended::Done(Some(format!("{}: there is no saved game in it", path.display()))),
        Err(error) => Ended::failed(error),
    }
}

#[cfg(feature = "mods")]
fn install_mod(settings: &SettingsArgs, path: &Path) -> Ended {
    match crate::mods::run(settings, crate::cli::ModCommand::Add { path: path.to_path_buf() }) {
        Ok(()) => Ended::Done(Some(format!("{}: the mod was installed", path.display()))),
        Err(error) => Ended::failed(error),
    }
}

#[cfg(not(feature = "mods"))]
fn install_mod(settings: &SettingsArgs, path: &Path) -> Ended {
    let _ = (settings, path);
    crate::compiled_out("mods", "installing a mod");
    Ended::failed("this build has no `mods` feature to install a mod with")
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::Write;

    use openosaka_testkit::Scratch;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn zip_with(scratch: &Scratch, name: &str, entries: &[&str]) -> PathBuf {
        let path = scratch.join(name);
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for entry in entries {
            zip.start_file(*entry, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn folder_with(scratch: &Scratch, name: &str, files: &[&str]) -> PathBuf {
        let dir = scratch.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        dir
    }

    fn file(scratch: &Scratch, name: &str) -> PathBuf {
        let path = scratch.join(name);
        std::fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn a_path_is_what_is_in_it() {
        let scratch = Scratch::new("open-classify");
        let cases: Vec<(PathBuf, Option<Kind>)> = vec![
            (folder_with(&scratch, "game", &["tsu_han.exe"]), Some(Kind::Game)),
            (zip_with(&scratch, "game.zip", &["Osaka/tsu_han.exe"]), Some(Kind::Game)),
            (folder_with(&scratch, "mod", &["mod.toml"]), Some(Kind::Mod)),
            (zip_with(&scratch, "mod.zip", &["mod.toml", "textures/a.png"]), Some(Kind::Mod)),
            (file(&scratch, "TSU_HAN.DAT"), Some(Kind::Save)),
            // Both, or an archive named like a save: what is inside decides.
            (folder_with(&scratch, "both", &["tsu_han.exe", "mod.toml"]), Some(Kind::Game)),
            (zip_with(&scratch, "game.dat", &["tsu_han.exe"]), Some(Kind::Game)),
            // `mod add` takes only a lowercase `.zip`; a mod it would refuse is not offered to it.
            (zip_with(&scratch, "Mod.ZIP", &["mod.toml"]), None),
            (zip_with(&scratch, "nested.zip", &["inner/mod.toml"]), None),
            (folder_with(&scratch, "other", &["notes.txt"]), None),
            (zip_with(&scratch, "other.zip", &["notes.txt"]), None),
            (file(&scratch, "notes.txt"), None),
            (scratch.join("missing"), None),
            (PathBuf::from("--content"), None),
        ];
        for (path, expected) in cases {
            assert_eq!(classify(&path).ok(), expected, "{}", path.display());
        }
    }

    #[test]
    fn the_game_is_opened_before_the_mods_whatever_the_order_given() {
        let scratch = Scratch::new("open-plan");
        let mod_dir = folder_with(&scratch, "a-mod", &["mod.toml"]);
        let save = file(&scratch, "old.dat");
        let game = folder_with(&scratch, "z-game", &["tsu_han.exe"]);
        let nothing = file(&scratch, "notes.txt");
        let paths = [mod_dir.clone(), save.clone(), nothing.clone(), game.clone()];
        let Plan { opens, refused } = plan(&paths);
        let order: Vec<&Path> = opens.iter().map(|(path, _)| *path).collect();
        assert_eq!(order, [game.as_path(), save.as_path(), mod_dir.as_path()]);
        assert_eq!(refused.iter().map(|(path, _)| *path).collect::<Vec<_>>(), [nothing.as_path()]);
    }
}
