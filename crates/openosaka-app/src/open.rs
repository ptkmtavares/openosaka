//! `openosaka PATH...`: what dropping files on the program's icon, "Open with" or a file manager hands the program. What
//! each path is comes from what is in it: the original game (a folder or `.zip` that holds `tsu_han.exe`: the guided
//! import), a mod (a folder or `.zip` that holds `mod.toml`: `mod add`) or a saved game of the original (`tsu_han.dat`:
//! `import --save`). The result goes to the standard streams, and to a box when no terminal is there to read them.

use std::error::Error;
use std::fs::File;
use std::path::{Path, PathBuf};

use openosaka_config::cli::SettingsArgs;
use openosaka_import::GameSource;
use zip::ZipArchive;

use crate::cli::ImportArgs;

/// The manifest every mod holds at its root (`openosaka_import::modpack`).
const MOD_MANIFEST: &str = "mod.toml";

/// What a path handed to the program is.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    /// The original game.
    Game,
    /// A mod.
    Mod,
    /// A saved game of the original (`tsu_han.dat`).
    Save,
}

/// Whether the folder or `.zip` at `path` holds a mod manifest at its root.
fn holds_mod_manifest(path: &Path) -> bool {
    if path.is_dir() {
        return path.join(MOD_MANIFEST).is_file();
    }
    File::open(path)
        .ok()
        .and_then(|file| ZipArchive::new(file).ok())
        .is_some_and(|mut archive| archive.by_name(MOD_MANIFEST).is_ok())
}

/// What `path` is, or why it is none of the three.
fn classify(path: &Path) -> Result<Kind, String> {
    if !path.exists() {
        return Err("no such file or folder, and not a command either (`openosaka --help` lists them)".to_owned());
    }
    if path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dat")) {
        return Ok(Kind::Save);
    }
    if GameSource::open(path).is_ok() {
        return Ok(Kind::Game);
    }
    if holds_mod_manifest(path) {
        return Ok(Kind::Mod);
    }
    Err("not the original game (no tsu_han.exe in it), a mod (no mod.toml in it) or a saved game (a .dat file)"
        .to_owned())
}

/// Opens every path, then says what happened. The first failure does not stop the others; any failure is the error.
pub(crate) fn run(settings: &SettingsArgs, paths: &[PathBuf]) -> Result<(), Box<dyn Error>> {
    let mut lines = Vec::new();
    let mut failures = 0usize;
    for path in paths {
        match open_one(settings, path) {
            Ok(Some(line)) => {
                println!("{line}");
                lines.push(line);
            }
            Ok(None) => {}
            Err(error) => {
                failures += 1;
                let line = format!("{}: {error}", path.display());
                eprintln!("openosaka: {line}");
                lines.push(line);
            }
        }
    }
    // A word that is no path (a mistyped command) has nobody to show a box to: only files that exist were handed over.
    #[cfg(feature = "wizard")]
    if !lines.is_empty() && paths.iter().any(|path| path.exists()) {
        use openosaka_desktop::dialogs::Level;
        crate::wizard::tell(if failures > 0 { Level::Error } else { Level::Info }, &lines.join("\n"));
    }
    if failures > 0 { Err(format!("{failures} of {} could not be opened", paths.len()).into()) } else { Ok(()) }
}

/// Opens one path; the line that says what happened, or `None` when the guided import already told the user.
fn open_one(settings: &SettingsArgs, path: &Path) -> Result<Option<String>, Box<dyn Error>> {
    match classify(path)? {
        Kind::Game => open_game(settings, path),
        Kind::Save => {
            let args = ImportArgs { save: Some(path.to_path_buf()), ..ImportArgs::default() };
            crate::import::run(&args, settings)?;
            Ok(Some(format!("{}: the saved game was imported", path.display())))
        }
        Kind::Mod => install_mod(settings, path),
    }
}

/// The original game: the guided import when the desktop can show it (it asks about the save and settings, and tells
/// the result), else the plain import.
fn open_game(settings: &SettingsArgs, path: &Path) -> Result<Option<String>, Box<dyn Error>> {
    #[cfg(feature = "wizard")]
    if let Some(result) = crate::wizard::guided(settings, Some(path.to_path_buf())) {
        return Ok(match result? {
            crate::wizard::Outcome::Imported => None,
            crate::wizard::Outcome::Cancelled => {
                Some(format!("{}: not imported, the setup was cancelled", path.display()))
            }
        });
    }
    let args = ImportArgs { game: Some(path.to_path_buf()), ..ImportArgs::default() };
    crate::import::run(&args, settings)?;
    Ok(Some(format!("{}: the original game was imported", path.display())))
}

#[cfg(feature = "mods")]
fn install_mod(settings: &SettingsArgs, path: &Path) -> Result<Option<String>, Box<dyn Error>> {
    crate::mods::run(settings, crate::cli::ModCommand::Add { path: path.to_path_buf() })?;
    Ok(Some(format!("{}: the mod was installed", path.display())))
}

#[cfg(not(feature = "mods"))]
fn install_mod(settings: &SettingsArgs, path: &Path) -> Result<Option<String>, Box<dyn Error>> {
    let _ = settings;
    Err(format!("{} is a mod, and this build has no `mods` feature to install it", path.display()).into())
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

    #[test]
    fn a_path_is_what_is_in_it() {
        let scratch = Scratch::new("open-classify");
        let save = scratch.join("TSU_HAN.DAT");
        std::fs::write(&save, b"x").unwrap();
        let cases: Vec<(PathBuf, Result<Kind, ()>)> = vec![
            (folder_with(&scratch, "game", &["tsu_han.exe"]), Ok(Kind::Game)),
            (zip_with(&scratch, "game.zip", &["Osaka/tsu_han.exe"]), Ok(Kind::Game)),
            (folder_with(&scratch, "mod", &["mod.toml"]), Ok(Kind::Mod)),
            (zip_with(&scratch, "mod.zip", &["mod.toml", "textures/a.png"]), Ok(Kind::Mod)),
            (save, Ok(Kind::Save)),
            (folder_with(&scratch, "other", &["notes.txt"]), Err(())),
            (zip_with(&scratch, "other.zip", &["notes.txt"]), Err(())),
            (scratch.join("missing"), Err(())),
        ];
        for (path, expected) in cases {
            assert_eq!(classify(&path).map_err(|_| ()), expected, "{}", path.display());
        }
    }

    #[test]
    fn a_folder_that_is_both_prefers_the_game() {
        let scratch = Scratch::new("open-both");
        let both = folder_with(&scratch, "both", &["tsu_han.exe", "mod.toml"]);
        assert_eq!(classify(&both), Ok(Kind::Game));
    }
}
