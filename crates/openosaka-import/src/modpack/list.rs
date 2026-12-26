//! `mod list`: load order, state of each mod, what it provides and where two mods meet.

use super::build::{Installed, installed};
use super::order;
use crate::{ContentManifest, Result};
use openosaka_content::mods::{ModManifest, ModRequirement};
use openosaka_content::patch::PATCH_SUFFIXES;
use openosaka_content::{BuildRecord, ContentStore};
use openosaka_rules::stage::{Operation, Touch};
use openosaka_rules::tables::OptionDef;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Whether the game applies a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModState {
    /// Applied by the game.
    Ok,
    /// Listed, but the source changed since the last build or it was never built: the game skips it until
    /// `openosaka mod build <id>`.
    Stale,
    /// Installed but absent from the active load order.
    Disabled,
    /// Left out for another reason (the text says why): not in `order.txt`, source deleted, invalid layer, ...
    Ignored(String),
}

/// One resource of a built layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedResource {
    /// Logical resource name.
    pub logical: String,
    /// The base content has this resource (for a model patch: the model it patches), so the mod replaces it.
    pub replaces_base: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One installed mod as the mod list reports it.
pub struct ListedMod {
    /// Mod identifier from `mod.toml`.
    pub id: String,
    /// Display name from `mod.toml`, when the mod is readable.
    pub name: Option<String>,
    /// Version from `mod.toml`, when the mod is readable.
    pub version: Option<String>,
    /// What the mod says it does, from `mod.toml`.
    pub description: Option<String>,
    /// 1-based place in `order.txt`; `None` when the mod is not listed.
    pub position: Option<usize>,
    /// Whether the mod is applied, ignored or broken.
    pub state: ModState,
    /// From the built layer's `content.toml` (empty when it was never built).
    pub resources: Vec<ListedResource>,
    /// What the mod's rule files do to the rules of the session, in the order they ran: empty for a mod that is not
    /// applied or has no rules.
    pub rule_changes: Vec<Touch>,
    /// The mods this one needs, from its manifest (empty when the manifest cannot be read).
    pub requires: Vec<ModRequirement>,
    /// The options its rules offer the player: empty for a mod that is not applied or declares none.
    pub options: Vec<OptionDef>,
    /// What the last build said about the mod, without its `mod <id>:` prefix; empty when it was never built.
    pub warnings: Vec<String>,
}

/// One resource provided by several applied mods: the last of `mods` (load order) wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Logical resource name the conflict is about.
    pub resource: String,
    /// Ids of the mods providing it, in load order.
    pub mods: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// The full mod list: every mod in load order, plus conflicts and warnings.
pub struct ListReport {
    /// `order.txt` order first, then the mods that are installed but not listed.
    pub mods: Vec<ListedMod>,
    /// Resources provided by more than one applied mod.
    pub conflicts: Vec<Conflict>,
    /// What the game prints on start (ignored mods, bad `order.txt` lines).
    pub warnings: Vec<String>,
}

/// The model a model-patch resource (`models/X.rig`, `models/X.meshes`, `models/X.materials`) patches, else the
/// resource itself.
fn target(lower: &str) -> String {
    for suffix in PATCH_SUFFIXES {
        if let Some(model) = lower.strip_suffix(suffix)
            && lower.starts_with("models/")
        {
            return model.to_owned();
        }
    }
    lower.to_owned()
}

fn read_content_manifest(path: &Path, warnings: &mut Vec<String>) -> Option<ContentManifest> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            warnings.push(format!("{}: {error}", path.display()));
            return None;
        }
    };
    match toml::from_str(&text) {
        Ok(manifest) => Some(manifest),
        Err(error) => {
            warnings.push(format!("{}: {error}", path.display()));
            None
        }
    }
}

/// The build warnings of mod `id` as its own page shows them: without the `mod <id>:` they open with in a terminal
/// and the backticks a terminal keeps around names.
fn own_warnings(id: &str, warnings: Vec<String>) -> Vec<String> {
    let prefix = format!("mod `{id}`");
    warnings
        .into_iter()
        .map(|warning| {
            let rest =
                warning.strip_prefix(&prefix).map_or(warning.as_str(), |rest| rest.trim_start_matches([':', ' ']));
            rest.replace('`', "")
        })
        .collect()
}

/// Whether an installed source has no usable build record or no longer matches it.
fn needs_build(mods_dir: &Path, id: &str, source: Option<&Path>, warnings: &mut Vec<String>) -> bool {
    let Some(source) = source else { return false };
    let built = openosaka_content::built_dir(mods_dir, id);
    let Ok(record) = BuildRecord::read(&built) else { return true };
    match record.is_fresh(source) {
        Ok(fresh) => !fresh,
        Err(error) => {
            warnings.push(format!("mod `{id}`: could not check build freshness: {error}"));
            true
        }
    }
}

/// One warning for each installed mod whose source folder or zip no longer holds what the installed copy does, which
/// `mod list` prints besides [`list`]'s. It reads every such mod in full, so the menu, which shows no warnings, does
/// not ask.
pub fn changed_sources(mods_dir: &Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    for (id, installed) in &installed(mods_dir)?.mods {
        match super::install::changed_origin(mods_dir, id, installed) {
            Ok(Some(origin)) => warnings.push(format!(
                "mod `{id}`: {} differs from the installed copy {}, which is what the game plays; `openosaka mod update \
                 {}` installs what the folder holds now",
                origin.display(),
                installed.display(),
                origin.display()
            )),
            Ok(None) => {}
            Err(error) => warnings.push(format!("mod `{id}`: could not compare with where it came from: {error}")),
        }
    }
    Ok(warnings)
}

/// Lists installed mods and the resources they change; reads only, writes nothing.
pub fn list(content_dir: &Path, mods_dir: &Path) -> Result<ListReport> {
    let opened = ContentStore::open_with_mods(content_dir, mods_dir).map_err(|e| {
        super::reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display()))
    })?;
    // What the game applies: a mod whose rules do not load is left out, with a warning that says why.
    let resolution = openosaka_rules::resolve(&opened).map_err(|e| super::reject(e.to_string()))?;
    let store = resolution.content(&opened);
    let mut warnings = store.warnings().to_vec();
    let base: HashSet<String> = read_content_manifest(&content_dir.join("base/content.toml"), &mut warnings)
        .map(|manifest| manifest.resources.into_iter().map(|r| r.logical.to_ascii_lowercase()).collect())
        .unwrap_or_default();

    let listed = order::read(mods_dir)?;
    let Installed { mods: found, warnings: skipped } = installed(mods_dir)?;
    let sources: HashMap<String, PathBuf> = found.into_iter().collect();
    let mut ids = listed.clone();
    let mut extra: Vec<&String> =
        sources.keys().filter(|id| openosaka_content::is_valid_slug(id) && !listed.contains(id)).collect();
    extra.sort();
    ids.extend(extra.into_iter().cloned());

    let mut mods = Vec::new();
    let mut providers: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    // Model patches `(model, patch resource, mod, load index)` and whole-model replacements `model -> [(mod, load index)]`.
    let mut patches: Vec<(String, String, String, usize)> = Vec::new();
    let mut replacements: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
    let mut applied_order = 0usize;
    for id in ids {
        let position = listed.iter().position(|listed| *listed == id).map(|index| index + 1);
        let built = openosaka_content::built_dir(mods_dir, &id);
        let applied = store.mods().iter().find(|info| info.id == id);
        let built_manifest = std::fs::read_to_string(built.join(openosaka_content::MANIFEST_FILE))
            .ok()
            .and_then(|text| ModManifest::parse(&text).ok());
        let info = built_manifest.or_else(|| {
            if applied.is_some() {
                return None;
            }
            sources
                .get(&id)
                .and_then(|path| super::install::ModSource::open(path, super::install::LIMITS).ok())
                .and_then(|mut source| source.manifest().ok().map(|(manifest, _)| manifest))
        });
        let state = if applied.is_some() {
            ModState::Ok
        } else if position.is_none() {
            ModState::Disabled
        } else if needs_build(mods_dir, &id, sources.get(&id).map(PathBuf::as_path), &mut warnings) {
            ModState::Stale
        } else {
            let prefix = format!("mod `{id}` ignored: ");
            let reason = store
                .warnings()
                .iter()
                .find_map(|w| w.strip_prefix(&prefix))
                .map_or_else(|| "the game did not apply the layer".to_owned(), str::to_owned);
            ModState::Ignored(reason)
        };
        let mut resources: Vec<ListedResource> =
            read_content_manifest(&built.join(openosaka_content::CONTENT_MANIFEST_FILE), &mut warnings)
                .map(|manifest| {
                    manifest
                        .resources
                        .into_iter()
                        .map(|r| ListedResource {
                            replaces_base: base.contains(&target(&r.logical.to_ascii_lowercase())),
                            logical: r.logical,
                        })
                        .collect()
                })
                .unwrap_or_default();
        resources.sort_by(|a, b| a.logical.cmp(&b.logical));
        if state == ModState::Ok {
            for resource in &resources {
                let lower = resource.logical.to_ascii_lowercase();
                let model = target(&lower);
                if model != lower {
                    // A model patch is applied by every layer, in order; it conflicts with nothing it merely meets.
                    patches.push((model, resource.logical.clone(), id.clone(), applied_order));
                    continue;
                }
                if lower.starts_with("models/") {
                    replacements.entry(lower.clone()).or_default().push((id.clone(), applied_order));
                }
                let entry = providers.entry(lower).or_insert_with(|| (resource.logical.clone(), Vec::new()));
                entry.1.push(id.clone());
            }
            applied_order += 1;
        }
        let rule_changes: Vec<Touch> =
            resolution.ruleset().touches().iter().filter(|touch| touch.owner == id).cloned().collect();
        let options = resolution
            .ruleset()
            .tables()
            .options
            .iter()
            .filter(|option| option.name.split_once(':').is_some_and(|(owner, _)| owner == id))
            .cloned()
            .collect();
        mods.push(ListedMod {
            name: applied.map(|info| info.name.clone()).or_else(|| info.as_ref().map(|i| i.name.clone())),
            version: applied.map(|info| info.version.clone()).or_else(|| info.as_ref().map(|i| i.version.clone())),
            description: info.as_ref().and_then(|info| info.description.clone()),
            warnings: BuildRecord::read(&built).map(|record| own_warnings(&id, record.warnings)).unwrap_or_default(),
            id,
            position,
            state,
            resources,
            rule_changes,
            requires: info.map(|info| info.requires).unwrap_or_default(),
            options,
        });
    }
    let mut conflicts: Vec<Conflict> = providers
        .into_values()
        .filter(|(_, mods)| mods.len() > 1)
        .map(|(resource, mods)| Conflict { resource, mods })
        .collect();
    // The runtime drops the patches of the layers below a later whole-model replacement: that loss is a conflict
    // (the replacing mod wins).
    for (model, resource, id, order) in patches {
        let later = replacements.get(&model).and_then(|all| all.iter().rev().find(|(_, index)| *index > order));
        if let Some((winner, _)) = later {
            conflicts.push(Conflict { resource, mods: vec![id, winner.clone()] });
        }
    }
    // Two applied mods that change or remove the same prototype: the last one runs on what the other left. A mod that
    // changes what another declared is not a conflict.
    let mut touched: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for touch in resolution.ruleset().touches().iter().filter(|touch| touch.operation != Operation::Add) {
        let owners = touched.entry((touch.kind.as_str(), touch.name.as_str())).or_default();
        if !owners.contains(&touch.owner.as_str()) {
            owners.push(&touch.owner);
        }
    }
    conflicts.extend(touched.into_iter().filter(|(_, owners)| owners.len() > 1).map(|((kind, name), owners)| {
        Conflict { resource: format!("rules: {kind} `{name}`"), mods: owners.into_iter().map(str::to_owned).collect() }
    }));
    warnings.extend(skipped);
    warnings.extend(
        sources
            .keys()
            .filter(|id| !openosaka_content::is_valid_slug(id))
            .map(|id| format!("invalid installed name `{id}` ignored; rename it to its manifest ID")),
    );
    Ok(ListReport { mods, conflicts, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_layer_manifest_produces_a_warning() {
        let scratch = openosaka_testkit::Scratch::new("mod-list-malformed-manifest");
        let path = scratch.as_ref().join("content.toml");
        std::fs::write(&path, "not valid = [").unwrap();
        let mut warnings = Vec::new();
        assert!(read_content_manifest(&path, &mut warnings).is_none());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("content.toml"));
    }
}
