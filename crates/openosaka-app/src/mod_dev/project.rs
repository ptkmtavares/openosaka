//! The folder `mod dev` works on: which of its files are the mod, whether they changed, and the mods directories it is
//! built into, away from the player's.
//!
//! A build never touches the mods directory the open window reads: there are two, taken in turn. Each gets the mods the
//! folder's mod `requires`, copied from the player's installed mods, and then the mod itself.
use std::{
    collections::HashSet,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use openosaka_content::{MANIFEST_FILE, hash_file, mods::ModManifest};
use openosaka_import::modpack::{self, ListReport};

/// The files of the mod, `/`-separated and sorted, each with the digest of its bytes: two equal ones build the same.
type Snapshot = Vec<(String, String)>;

/// Whether a file or folder of this name belongs to an editor or the desktop and not to the mod: dot files, the backup,
/// swap and temporary files of editors and exporters (`4913` is what vim writes to try a folder), and what the file
/// managers leave.
fn ignored(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.ends_with('~')
        || (name.starts_with('#') && name.ends_with('#'))
        || ["4913", "thumbs.db", "desktop.ini"].contains(&lower.as_str())
        || [".swp", ".swo", ".swx", ".tmp", ".temp", ".bak", ".part", ".crdownload"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
}

fn snapshot(folder: &Path) -> Result<Snapshot, Box<dyn Error>> {
    let mut files = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = pending.pop() {
        let unreadable = |error| format!("{}: {error}", directory.display());
        for entry in fs::read_dir(&directory).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(format!("{}: file name {name:?} is not UTF-8", directory.display()).into());
            };
            if ignored(name) {
                continue;
            }
            let relative = format!("{prefix}{name}");
            let kind = entry.file_type().map_err(unreadable)?;
            if kind.is_dir() {
                pending.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                let digest = hash_file(&entry.path()).map_err(|error| format!("{relative}: {error}"))?;
                files.push((relative, digest));
            } else {
                return Err(format!("{relative}: symbolic links and special files are not supported").into());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// One of the two mods directories.
#[derive(Default)]
struct Slot {
    /// The sources of the required mods installed in it, in load order; `None` before they are.
    requirements: Option<Vec<PathBuf>>,
    /// The id of the folder's mod once it is installed in it.
    id: Option<String>,
}

/// What a look at the folder found.
pub(super) enum Refresh {
    /// Nothing that is part of the mod changed since the last look.
    Unchanged,
    Built(Built),
}

/// A mods directory that holds the folder's mod as it is now.
pub(super) struct Built {
    pub(super) id: String,
    pub(super) mods: PathBuf,
    pub(super) warnings: Vec<String>,
}

pub(super) struct Project {
    folder: PathBuf,
    content: PathBuf,
    /// The player's mods directory, which is only read.
    installed: PathBuf,
    /// The directory of this run, for the copy of the folder and the two mods directories.
    work: PathBuf,
    /// What the last look saw, built or not.
    seen: Option<Snapshot>,
    slots: [Slot; 2],
}

impl Project {
    pub(super) fn new(folder: PathBuf, content: PathBuf, installed: PathBuf, work: PathBuf) -> Self {
        Self { folder, content, installed, work, seen: None, slots: Default::default() }
    }

    /// Builds the folder when its mod changed since the last call, into the mods directory that is not `shown`. A build
    /// that fails is not made again until something changes.
    ///
    /// # Errors
    /// The folder cannot be read, or the mod does not build: the message says why. `shown` is as it was.
    pub(super) fn refresh(&mut self, shown: Option<&Path>) -> Result<Refresh, Box<dyn Error>> {
        let files = snapshot(&self.folder)?;
        if self.seen.as_ref() == Some(&files) {
            return Ok(Refresh::Unchanged);
        }
        let source = self.stage(&files)?;
        self.seen = Some(files);
        let index = usize::from(shown == Some(&self.mods(0)));
        self.build(index, &source).map(Refresh::Built)
    }

    fn mods(&self, index: usize) -> PathBuf {
        self.work.join(format!("mods-{index}"))
    }

    /// A copy of the mod's files alone: what an editor keeps beside them would be refused by the build.
    fn stage(&self, files: &Snapshot) -> Result<PathBuf, Box<dyn Error>> {
        let source = self.work.join("source");
        remove(&source)?;
        fs::create_dir(&source).map_err(|error| format!("{}: {error}", source.display()))?;
        for (relative, _) in files {
            let target = source.join(relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
            }
            fs::copy(self.folder.join(relative), &target).map_err(|error| format!("{relative}: {error}"))?;
        }
        Ok(source)
    }

    fn build(&mut self, index: usize, source: &Path) -> Result<Built, Box<dyn Error>> {
        let manifest = fs::read_to_string(source.join(MANIFEST_FILE))
            .map_err(|error| format!("{}: {error}", self.folder.join(MANIFEST_FILE).display()))?;
        let manifest = ModManifest::parse(&manifest)?;
        let requirements = self.requirements(&manifest)?;
        let mods = self.mods(index);
        let slot = &mut self.slots[index];
        if slot.requirements.as_ref() != Some(&requirements) || slot.id.as_ref().is_some_and(|id| *id != manifest.id) {
            *slot = Slot::default();
            remove(&mods)?;
            for requirement in &requirements {
                modpack::add(&self.content, &mods, requirement)?;
            }
            slot.requirements = Some(requirements);
        }
        let report = if slot.id.is_some() {
            modpack::update(&self.content, &mods, source)?.install
        } else {
            modpack::add(&self.content, &mods, source)?
        };
        slot.id = Some(manifest.id.clone());
        // `update` keeps what it replaced, which nobody will ask this directory for.
        remove(&mods.join(".recovery"))?;
        Ok(Built { id: manifest.id, mods, warnings: report.build.warnings })
    }

    /// The installed sources of the mods `manifest` requires, and of those they require, each after what it needs.
    fn requirements(&self, manifest: &ModManifest) -> Result<Vec<PathBuf>, Box<dyn Error>> {
        if manifest.requires.is_empty() {
            return Ok(Vec::new());
        }
        let listed = modpack::list(&self.content, &self.installed)?;
        let mut seen = HashSet::from([manifest.id.clone()]);
        let mut sources = Vec::new();
        for requirement in &manifest.requires {
            self.require(&requirement.id, &manifest.id, &listed, &mut seen, &mut sources)?;
        }
        Ok(sources)
    }

    fn require(
        &self,
        id: &str,
        dependent: &str,
        listed: &ListReport,
        seen: &mut HashSet<String>,
        sources: &mut Vec<PathBuf>,
    ) -> Result<(), Box<dyn Error>> {
        if !seen.insert(id.to_owned()) {
            return Ok(());
        }
        let folder = self.installed.join(id);
        let zip = self.installed.join(format!("{id}.zip"));
        let source = if folder.is_dir() {
            folder
        } else if zip.is_file() {
            zip
        } else {
            return Err(format!(
                "mod `{dependent}` requires `{id}`, which is not installed in {}: install it with `openosaka mod add`",
                self.installed.display()
            )
            .into());
        };
        for requirement in listed.mods.iter().filter(|listed| listed.id == id).flat_map(|listed| &listed.requires) {
            self.require(&requirement.id, id, listed, seen, sources)?;
        }
        sources.push(source);
        Ok(())
    }
}

/// Removes the directory `path` when it is there.
fn remove(path: &Path) -> Result<(), Box<dyn Error>> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()).into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    /// A content directory with no resources and a run directory: the decoration starter builds on them.
    fn project(scratch: &Scratch, folder: &Path) -> Project {
        let content = scratch.join("content");
        openosaka_import::ContentWriter::new(&content.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
        let work = scratch.join("work");
        fs::create_dir(&work).unwrap();
        Project::new(folder.to_path_buf(), content, scratch.join("installed"), work)
    }

    fn built(refresh: Result<Refresh, Box<dyn Error>>) -> Built {
        match refresh {
            Ok(Refresh::Built(built)) => built,
            Ok(Refresh::Unchanged) => panic!("not built"),
            Err(error) => panic!("{error}"),
        }
    }

    fn unchanged(refresh: Result<Refresh, Box<dyn Error>>) -> bool {
        matches!(refresh, Ok(Refresh::Unchanged))
    }

    #[test]
    fn only_a_change_to_the_mod_builds_it_again_and_never_where_the_window_reads() {
        let scratch = Scratch::new("mod-dev-changes");
        let folder = scratch.join("marker");
        modpack::init_decor("marker", &folder).unwrap();
        let mut project = project(&scratch, &folder);
        let declaration = folder.join("decor/marker.toml");
        let original = fs::read_to_string(&declaration).unwrap();
        let first = built(project.refresh(None));
        assert_eq!(first.id, "marker");
        let layer = |mods: &Path| fs::read_to_string(mods.join(".built/marker/decor/marker/marker.toml")).unwrap();
        assert_eq!(layer(&first.mods), original);

        fs::create_dir(folder.join(".git")).unwrap();
        for name in [".git/HEAD", ".mod.toml.swp", "decor/marker.toml~", "decor/#marker.toml#", "4913", "x.TMP"] {
            fs::write(folder.join(name), "noise").unwrap();
        }
        fs::write(&declaration, &original).unwrap();
        assert!(unchanged(project.refresh(Some(&first.mods))), "editor files and the same bytes are no change");

        let moved = original.replace("25.0", "26.0");
        assert_ne!(moved, original);
        fs::write(&declaration, &moved).unwrap();
        let second = built(project.refresh(Some(&first.mods)));
        assert_ne!(second.mods, first.mods);
        assert_eq!((layer(&second.mods), layer(&first.mods)), (moved.clone(), original.clone()));

        fs::write(&declaration, "position = 3").unwrap();
        let error = project.refresh(Some(&second.mods)).err().unwrap().to_string();
        assert!(error.contains("marker"), "{error}");
        assert_eq!(layer(&second.mods), moved, "a failed build leaves what the window reads");
        assert!(unchanged(project.refresh(Some(&second.mods))), "the same broken files are not built twice");

        // The directory the failed build was for is taken again, then the other one, which it holds already.
        fs::write(&declaration, &original).unwrap();
        let third = built(project.refresh(Some(&second.mods)));
        assert_eq!((&third.mods, layer(&third.mods)), (&first.mods, original));
        fs::write(&declaration, &moved).unwrap();
        let fourth = built(project.refresh(Some(&third.mods)));
        assert_eq!((&fourth.mods, layer(&fourth.mods)), (&second.mods, moved));
    }

    #[test]
    fn required_mods_come_from_the_installed_ones_which_stay_as_they_are() {
        let scratch = Scratch::new("mod-dev-requires");
        let folder = scratch.join("marker");
        modpack::init_decor("marker", &folder).unwrap();
        let mut project = project(&scratch, &folder);
        let manifest = fs::read_to_string(folder.join("mod.toml")).unwrap();
        let requires = |id: &str| format!("{manifest}\n[[requires]]\nid = \"{id}\"\n");

        fs::write(folder.join("mod.toml"), requires("base")).unwrap();
        let error = project.refresh(None).err().unwrap().to_string();
        assert!(error.contains("requires `base`") && error.contains("mod add"), "{error}");

        let base = scratch.join("base-source");
        modpack::init_decor("base", &base).unwrap();
        let installed = scratch.join("installed");
        modpack::add(&project.content, &installed, &base).unwrap();
        let order = fs::read_to_string(installed.join("order.txt")).unwrap();
        fs::write(folder.join("mod.toml"), format!("{}\n", requires("base"))).unwrap();
        let first = built(project.refresh(None));
        let listed = fs::read_to_string(first.mods.join("order.txt")).unwrap();
        assert_eq!(listed.lines().collect::<Vec<_>>(), ["base", "marker"]);
        assert_eq!(fs::read_to_string(installed.join("order.txt")).unwrap(), order);
        assert!(!installed.join("marker").exists());
    }
}
