//! `rules/<name>.luau`: the rule files of a mod. A file is Luau text; the build proves the rules load
//! with the mod's files added to the layers before it, the way the game will run them, and keeps the text.

use super::install::ModSource;
use super::lint::ProvidedModels;
use super::reject;
use crate::Result;
use openosaka_content::contract::validate_shop_model;
use openosaka_content::mods::{ModManifest, RoomDecoration, validate_prop_model, validate_rigid_model};
use openosaka_content::{
    ClipGroup, Member, Places, anim::decode_glb_anim, model::decode_glb_model, sound::decode_opus_sound,
};
use openosaka_content::{
    ContentStore, MAX_RULE_FILE_BYTES, MAX_RULE_FILES, ModRules, ModelAsset, RuleFile, is_valid_slug,
};
use openosaka_rules::{Assets, Ruleset, scene_node_names, transform_parents};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// The directory of a mod's rule files.
pub(super) const DIR: &str = "rules";

/// The rules of the mod of `manifest`, before its files are read.
pub(super) fn unread(manifest: &ModManifest, places: Places) -> ModRules {
    let requires = manifest.requires.iter().map(|requirement| requirement.id.clone()).collect();
    ModRules { id: manifest.id.clone(), requires, places, files: Vec::new() }
}

/// Checks the files of `files` under `rules/`, if any, and that the rules still load with them: the built-in rules,
/// then the rule files of the layers `store` holds (the ones before this mod in the order), then this mod's, which
/// `mine` holds without its files.
pub(super) fn check(
    mut mine: ModRules,
    files: &[String],
    source: &mut ModSource,
    store: &ContentStore,
    opened: &ContentStore,
) -> Result<Option<Ruleset>> {
    let mut listed: Vec<(&str, &str)> = Vec::new();
    for rel in files {
        let Some(rest) = rel.strip_prefix("rules/") else { continue };
        let slug = rest
            .rsplit_once('.')
            .filter(|(slug, ext)| ext.eq_ignore_ascii_case("luau") && is_valid_slug(slug))
            .map(|(slug, _)| slug)
            .ok_or_else(|| {
                reject(format!("{rel}: expected rules/<name>.luau, the name in lowercase letters, digits, `-` and `_`"))
            })?;
        if listed.len() >= MAX_RULE_FILES {
            return Err(reject(format!("{rel}: a mod may have at most {MAX_RULE_FILES} rule files")));
        }
        listed.push((rel, slug));
    }
    if listed.is_empty() && store.mod_rules().is_empty() {
        return Ok(None);
    }
    listed.sort_unstable_by_key(|&(_, slug)| slug);
    for (rel, slug) in listed {
        let bytes = source.read(rel)?;
        if bytes.len() > MAX_RULE_FILE_BYTES {
            return Err(reject(format!("{rel}: a rule file may have at most {MAX_RULE_FILE_BYTES} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| reject(format!("{rel}: not UTF-8")))?;
        mine.files.push(RuleFile { name: format!("{}/{slug}.luau", mine.id), source: text });
    }
    let mut chain = store.mod_rules().to_vec();
    // The store was resolved before the build, so its rules and assets describe the same admitted layers.
    if !mine.files.is_empty() {
        if !std::ptr::eq(store, opened) {
            check_rule_order(opened, &mine)?;
        }
        chain.push(mine);
    }
    Ruleset::with_mods(&chain).map(Some).map_err(|error| reject(error.to_string()))
}

/// Startup assembles rules before discarding layers with bad assets. A candidate must not conflict
/// with their declarations, even though their assets are unavailable to this build.
fn check_rule_order(opened: &ContentStore, candidate: &ModRules) -> Result<()> {
    let mut reduced = None;
    loop {
        let store = reduced.as_ref().unwrap_or(opened);
        let mut chain = store.mod_rules().to_vec();
        chain.push(candidate.clone());
        match Ruleset::with_mods(&chain) {
            Ok(_) => return Ok(()),
            Err(error) => {
                let Some(id) = error.mod_id().filter(|&id| id != candidate.id) else {
                    return Err(reject(error.to_string()));
                };
                let next =
                    store.without_mods(&[(id, "its rules do not load")]).map_err(|err| reject(err.to_string()))?;
                if next.mods().len() == store.mods().len() {
                    return Err(reject(error.to_string()));
                }
                reduced = Some(next);
            }
        }
    }
}

/// The assets of the layer being built: what its own files produced, then what the earlier layers hold. The scene nodes
/// come from the models the scene loads, with the models this mod replaces taken from its own build.
pub(super) struct Staged<'a> {
    /// The mod being built.
    id: &'a str,
    store: &'a ContentStore,
    /// The models the scene loads.
    models: Vec<String>,
    staging: &'a Path,
    decorations: &'a BTreeMap<String, RoomDecoration>,
    /// What the models this mod provides hold.
    provided: &'a ProvidedModels,
    /// The lowercase logical names this mod produced.
    outputs: HashMap<String, &'a str>,
    nodes: OnceCell<HashSet<String>>,
}

impl<'a> Staged<'a> {
    pub(super) fn new(
        id: &'a str,
        store: &'a ContentStore,
        ruleset: &Ruleset,
        provided: &'a ProvidedModels,
        outputs: &'a [(String, &'static str)],
        staging: &'a Path,
        decorations: &'a BTreeMap<String, RoomDecoration>,
    ) -> Self {
        let outputs = outputs.iter().map(|(logical, _)| (logical.to_ascii_lowercase(), logical.as_str())).collect();
        Self {
            id,
            store,
            models: ruleset.scene_models(),
            staging,
            decorations,
            provided,
            outputs,
            nodes: OnceCell::new(),
        }
    }

    fn holds(&self, logical: &str) -> bool {
        self.output(logical).is_some() || self.store.origin(logical).is_some()
    }

    fn output(&self, logical: &str) -> Option<&str> {
        self.outputs.get(&logical.to_ascii_lowercase()).copied()
    }

    /// The model `name` as the mod converted it, or as the layers below hold it.
    fn model(&self, name: &str) -> Option<ModelAsset> {
        match self.output(&format!("models/{name}")) {
            Some(logical) => {
                let file = self.staging.join(format!("{logical}.glb"));
                decode_glb_model(name, &std::fs::read(file).ok()?).ok()
            }
            None => self.store.load_model(name).ok(),
        }
    }
}

impl Assets for Staged<'_> {
    fn has_node(&self, name: &str) -> bool {
        self.nodes
            .get_or_init(|| {
                let mut names = HashSet::new();
                for model in &self.models {
                    match self.provided.nodes.get(&model.to_ascii_lowercase()) {
                        Some(provided) => names.extend(provided.iter().cloned()),
                        None => {
                            if let Ok(model) = self.store.load_model(model) {
                                names.extend(scene_node_names(&model).map(str::to_owned));
                            }
                        }
                    }
                }
                names
            })
            .contains(name)
    }

    fn has_catalog_texture(&self, name: &str) -> bool {
        self.holds(&format!("textures/{name}"))
    }

    fn has_model(&self, name: &str) -> bool {
        self.holds(&format!("models/{name}"))
    }

    fn model_has_node(&self, model: &str, name: &str) -> bool {
        match self.provided.nodes.get(&model.to_ascii_lowercase()) {
            Some(provided) => provided.contains(name),
            None => self.store.load_model(model).is_ok_and(|model| scene_node_names(&model).any(|node| node == name)),
        }
    }

    fn model_mod(&self, model: &str) -> Option<&str> {
        if self.provided.nodes.contains_key(&model.to_ascii_lowercase()) {
            return Some(self.id);
        }
        match self.store.model_origin(&format!("models/{model}"))? {
            openosaka_content::Origin::Mod(id) => Some(id),
            openosaka_content::Origin::Base => None,
        }
    }

    fn rigid_model_problem(&self, model: &str) -> Option<String> {
        validate_rigid_model(&self.model(model)?).err().map(|error| error.to_string())
    }

    fn prop_model_problem(&self, model: &str) -> Option<String> {
        validate_prop_model(&self.model(model)?).err().map(|error| error.to_string())
    }

    fn shop_model_problem(&self, model: &str) -> Option<String> {
        let key = model.to_ascii_lowercase();
        if self.provided.nodes.contains_key(&key) {
            return self.provided.shop_problems.get(&key).cloned();
        }
        let model = self.store.load_model(model).ok()?;
        validate_shop_model(&model).err().map(|error| error.to_string())
    }

    fn transform_parents(&self, model: &str) -> Vec<(String, Option<String>)> {
        self.model(model).map(|model| transform_parents(&model)).unwrap_or_default()
    }

    fn has_clip_group(&self, group: &str) -> bool {
        self.holds(&format!("anims/{group}"))
    }

    fn animation(&self, group: &str) -> Option<ClipGroup> {
        if let Some(logical) = self.output(&format!("anims/{group}")) {
            let file = self.staging.join(format!("{logical}.glb"));
            decode_glb_anim(group, &std::fs::read(file).ok()?).ok()
        } else {
            self.store.load_anim(group).ok()
        }
    }

    fn sound(&self, member: &str) -> Option<Member> {
        if let Some(logical) = self.output(&format!("sounds/{member}")) {
            let file = self.staging.join(format!("{logical}.opus"));
            decode_opus_sound(member, &std::fs::read(file).ok()?).ok()
        } else {
            self.store.load_sound(member).ok()
        }
    }

    fn has_shader(&self, name: &str) -> bool {
        // The exact name: the game looks the shader up by it.
        let logical = format!("shaders/{name}");
        self.output(&logical) == Some(logical.as_str())
            || self.store.mod_shaders().iter().any(|shader| shader.name == name)
    }

    fn canonical_name(&self, logical: &str) -> Option<&str> {
        self.store.canonical_name(logical).or_else(|| self.output(logical))
    }

    fn has_decoration(&self, decor: &str) -> bool {
        self.decorations.values().chain(self.store.room_decorations()).any(|entry| entry.id == decor)
    }

    fn has_decoration_clip(&self, decor: &str, clip: &str) -> bool {
        self.decorations.values().chain(self.store.room_decorations()).any(|entry| {
            entry.id == decor
                && entry.animation.as_ref().is_some_and(|cycle| {
                    cycle.variants.iter().any(|variant| variant.clip.rsplit('/').next() == Some(clip))
                })
        })
    }
}
