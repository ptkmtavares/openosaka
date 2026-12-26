//! Shared, versioned contracts for mod manifests and room decorations.
use crate::anim::{NODE_TARGET, SKIN_JOINT_TARGET};
use crate::model::NO_TEXTURE;
use crate::{ClipGroup, ContentError, ModInfo, ModelAsset, Places, Result, ShaderKind, TargetKind, is_valid_slug};
use serde::Deserialize;
use std::collections::HashSet;
use std::num::{NonZeroU16, NonZeroU32};
/// Translation, rotation and scale each expose three scalar channels.
const TRS_COMPONENTS: u32 = 9;

/// Maximum size of a decoration declaration in bytes.
pub const MAX_DECORATION_BYTES: usize = 16 * 1024;
/// Maximum decorations in one mod.
pub const MAX_DECORATIONS: usize = 32;
/// Bounds display text in mod lists.
const MAX_NAME_CHARS: usize = 128;
/// A sentence or two under a mod's name in the menu.
const MAX_DESCRIPTION_CHARS: usize = 240;
/// Bounds prerequisite processing for one manifest.
const MAX_REQUIREMENTS: usize = 32;
/// Bounds decoration coordinates in room units.
const MAX_POSITION: f64 = 10_000.0;
/// Bounds a decoration cycle to ten minutes at 60 ticks per second.
const MAX_CYCLE_TICKS: u32 = 36_000;
/// Bounds the animation choices in a decoration.
const MAX_VARIANTS: usize = 16;
/// Bounds the relative selection weight of a variant.
const MAX_VARIANT_WEIGHT: u16 = 1000;
/// The supported mod manifest API.
pub const MOD_API: u32 = 5;

/// Strict root manifest shared by the importer and runtime.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModManifest {
    /// Mod format version.
    pub api: u32,
    /// Stable mod identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Display version, not a version predicate.
    pub version: String,
    /// What the mod does, in a sentence or two, for the player.
    #[serde(default)]
    pub description: Option<String>,
    /// Earlier layers required by this mod.
    #[serde(default)]
    pub requires: Vec<ModRequirement>,
}

/// An exact or unrestricted prerequisite on an earlier admitted mod.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModRequirement {
    /// Required mod identifier.
    pub id: String,
    /// Optional exact display version.
    pub version: Option<String>,
}

impl ModRequirement {
    /// Checks this requirement against admitted layers.
    pub fn check(&self, dependent: &str, admitted: &[ModInfo]) -> Result<()> {
        let installed = admitted.iter().find(|m| m.id == self.id);
        if installed.is_some_and(|m| self.version.as_ref().is_none_or(|v| v == &m.version)) {
            return Ok(());
        }
        let required = self.version.as_deref().map_or_else(String::new, |v| format!(" version {v}"));
        let found = installed.map_or_else(String::new, |m| format!(" (found {})", m.version));
        Err(ContentError::Contract(format!(
            "mod `{dependent}` requires `{}`{required}{found}; install/enable/rebuild the prerequisite and move it before the dependent",
            self.id
        )))
    }
}

impl ModManifest {
    /// Checks requirements against earlier admitted layers.
    pub fn check_requirements(&self, admitted: &[ModInfo]) -> Result<()> {
        for requirement in &self.requires {
            requirement.check(&self.id, admitted)?;
        }
        Ok(())
    }
    /// Parses and validates a manifest, refusing unsupported versions and fields.
    pub fn parse(text: &str) -> Result<Self> {
        let raw: Self = toml::from_str(text).map_err(|e| ContentError::Format(format!("invalid mod.toml: {e}")))?;
        if raw.api != MOD_API {
            return Err(ContentError::Contract(format!(
                "mod.toml: api = {} is unsupported (expected {MOD_API})",
                raw.api
            )));
        }
        if !is_valid_slug(&raw.id) {
            return Err(ContentError::Contract(format!(
                "mod.toml: invalid id {:?} (use `[a-z0-9][a-z0-9_-]{{0,{}}}`)",
                raw.id,
                crate::layers::MAX_SLUG_LEN - 1
            )));
        }
        for (key, value) in [("name", &raw.name), ("version", &raw.version)] {
            if value.trim().is_empty() || value.chars().count() > MAX_NAME_CHARS || value.chars().any(char::is_control)
            {
                return Err(ContentError::Contract(format!(
                    "mod.toml: `{key}` must contain 1 to {MAX_NAME_CHARS} characters and no control characters"
                )));
            }
        }
        if let Some(description) = &raw.description
            && (description.trim().is_empty()
                || description.chars().count() > MAX_DESCRIPTION_CHARS
                || description.chars().any(char::is_control))
        {
            return Err(ContentError::Contract(format!(
                "mod.toml: `description` must contain 1 to {MAX_DESCRIPTION_CHARS} characters and no control characters"
            )));
        }
        if raw.requires.len() > MAX_REQUIREMENTS {
            return Err(ContentError::Contract(format!("mod.toml: at most {MAX_REQUIREMENTS} requirements")));
        }
        let mut seen = HashSet::new();
        for requirement in &raw.requires {
            if !is_valid_slug(&requirement.id)
                || requirement.id == raw.id
                || !seen.insert(&requirement.id)
                || requirement.version.as_ref().is_some_and(|v| v.trim().is_empty())
            {
                return Err(ContentError::Contract(format!("mod.toml: invalid requirement {:?}", requirement.id)));
            }
        }
        Ok(raw)
    }
}

/// One clip and its relative selection weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationVariant {
    /// Qualified clip key without `anims/`.
    pub clip: String,
    /// Relative selection weight.
    pub weight: NonZeroU16,
}
/// A decoration's independently selected animation cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationCycle {
    /// Duration in engine ticks.
    pub ticks: NonZeroU32,
    /// Variants in author order.
    pub variants: Vec<AnimationVariant>,
}
/// One mod-owned rigid decoration in room coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomDecoration {
    /// Qualified `<mod>:<slug>` identity.
    pub id: String,
    /// Qualified model key without `models/`.
    pub model: String,
    /// Room/world position.
    pub position: [f32; 3],
    /// Optional cycle; absent for static decorations.
    pub animation: Option<AnimationCycle>,
}

/// Maximum bytes in one rule file of a mod.
pub const MAX_RULE_FILE_BYTES: usize = 256 * 1024;
/// Maximum rule files in one mod.
pub const MAX_RULE_FILES: usize = 32;

/// One Luau file of a mod's rules, as the built layer holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleFile {
    /// The name errors give the file: `<mod>/<file>.luau`.
    pub name: String,
    /// The Luau text.
    pub source: String,
}

/// The rule files of one mod, in the order they run, and what else of the mod they read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModRules {
    /// The mod that owns the files.
    pub id: String,
    /// The mods its manifest requires, whose exports the files may read.
    pub requires: Vec<String>,
    /// The spots the mod names.
    pub places: Places,
    /// The files, in lexicographic order of their names.
    pub files: Vec<RuleFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDecoration {
    position: [f64; 3],
    cycle_ticks: Option<NonZeroU32>,
    animations: Option<Vec<RawVariant>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVariant {
    clip: String,
    weight: NonZeroU16,
}

/// Parses a source or compiled decoration, expanding only names derived from its owner and slug.
pub fn parse_decoration(id: &str, slug: &str, text: &str) -> Result<RoomDecoration> {
    let error = |message: &str| ContentError::Contract(format!("decor/{id}/{slug}.toml: {message}"));
    if !is_valid_slug(id) || !is_valid_slug(slug) {
        return Err(error("invalid owner or slug"));
    }
    if text.len() > MAX_DECORATION_BYTES {
        return Err(error(&format!("declaration exceeds {MAX_DECORATION_BYTES} bytes")));
    }
    let raw: RawDecoration = toml::from_str(text).map_err(|e| error(&e.to_string()))?;
    if raw.position.iter().any(|v| !v.is_finite() || v.abs() > MAX_POSITION) {
        return Err(error(&format!("position must contain finite coordinates within ±{MAX_POSITION}")));
    }
    let prefix = format!("openosaka-mod/{id}/decor/{slug}");
    let animation = match (raw.cycle_ticks, raw.animations) {
        (None, None) => None,
        (Some(ticks), Some(variants))
            if ticks.get() <= MAX_CYCLE_TICKS && (1..=MAX_VARIANTS).contains(&variants.len()) =>
        {
            let mut seen = HashSet::new();
            let mut converted = Vec::with_capacity(variants.len());
            for variant in variants {
                if !is_valid_slug(&variant.clip) || !seen.insert(variant.clip.clone()) {
                    return Err(error(&format!("invalid or duplicate animation clip {:?}", variant.clip)));
                }
                if variant.weight.get() > MAX_VARIANT_WEIGHT {
                    return Err(error(&format!(
                        "animation clip {:?} weight exceeds {MAX_VARIANT_WEIGHT}",
                        variant.clip
                    )));
                }
                converted.push(AnimationVariant { clip: format!("{prefix}/{}", variant.clip), weight: variant.weight });
            }
            Some(AnimationCycle { ticks, variants: converted })
        }
        _ => {
            return Err(error(&format!(
                "cycle_ticks and 1 to {MAX_VARIANTS} animations are required together; cycle_ticks must be 1..={MAX_CYCLE_TICKS}"
            )));
        }
    };
    Ok(RoomDecoration {
        id: format!("{id}:{slug}"),
        model: prefix,
        position: raw.position.map(|v| v as f32),
        animation,
    })
}

/// Selects a uniformly mapped ticket without consuming the simulation RNG.
pub fn animation_ticket(seed: u32, family: &str, ordinal: u64, total: NonZeroU32) -> u32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openosaka-mod-animation-v1\0");
    hasher.update(&seed.to_le_bytes());
    hasher.update(&ordinal.to_le_bytes());
    hasher.update(family.as_bytes());
    let mut first = [0; 8];
    first.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
    ((u128::from(u64::from_le_bytes(first)) * u128::from(total.get())) >> 64) as u32
}

/// Prefix of the node names the scene gives the roots it hangs mod models under.
pub const RESERVED_NODE_PREFIX: &str = "__openosaka_";

/// Checks a model a mod adds to the scene as it is, a decoration or a bound accessory: rigid, with a mesh, no physics
/// and no node name the scene reserves.
pub fn validate_rigid_model(model: &ModelAsset) -> Result<()> {
    crate::contract::validate_model(model)?;
    if !model.meshes.iter().any(|mesh| !mesh.submeshes.is_empty())
        || model.physics.is_some()
        || model.transforms.iter().any(|node| node.bind_tail.is_some() || node.name.starts_with(RESERVED_NODE_PREFIX))
        || model.materials.iter().any(|material| {
            !material.bone_names.is_empty()
                || material.cloth.is_some()
                || matches!(material.shader, ShaderKind::Skinned | ShaderKind::Dynamic)
        })
    {
        return Err(ContentError::Contract(format!(
            "model {} must be rigid, nonempty and have no physics or node named `{RESERVED_NODE_PREFIX}…`",
            model.name
        )));
    }
    Ok(())
}

/// Checks the model of a prop: rigid ([`validate_rigid_model`]), or skinned to joints of its own. A bone of another model
/// is refused, since the scene resolves the palette of a prop among the nodes of its model.
pub fn validate_prop_model(model: &ModelAsset) -> Result<()> {
    if model.transforms.iter().all(|node| node.bind_tail.is_none()) {
        return validate_rigid_model(model);
    }
    crate::contract::validate_model(model)?;
    if !model.meshes.iter().any(|mesh| !mesh.submeshes.is_empty())
        || model.physics.is_some()
        || model.transforms.iter().any(|node| node.name.starts_with(RESERVED_NODE_PREFIX))
        || model.materials.iter().any(|material| {
            material.cloth.is_some()
                || material.shader == ShaderKind::Dynamic
                || material
                    .bone_names
                    .iter()
                    .any(|bone| !model.transforms.iter().any(|node| &node.name == bone && node.bind_tail.is_some()))
        })
    {
        return Err(ContentError::Contract(format!(
            "model {} must be nonempty, skinned only to joints of its own, and have no physics or node named \
             `{RESERVED_NODE_PREFIX}…`",
            model.name
        )));
    }
    Ok(())
}

/// Checks that decoration texture records and material bindings belong to its own model namespace.
///
/// `owns` receives the texture key without `textures/` and must verify its layer ownership.
pub fn validate_decoration_textures(model: &ModelAsset, owns: &dyn Fn(&str) -> bool) -> Result<()> {
    let prefix = format!("{}/", model.name);
    for texture in &model.textures {
        if let Some(name) = texture.logical.as_deref()
            && name != NO_TEXTURE
            && (!name.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(&prefix)) || !owns(name))
        {
            return Err(ContentError::Contract(format!(
                "decoration {}: texture {name} is not owned by the decoration",
                model.name
            )));
        }
    }
    for material in &model.materials {
        if material.source_resource != NO_TEXTURE
            && !model
                .textures
                .iter()
                .any(|texture| texture.name == material.source_resource && texture.logical.is_some())
        {
            return Err(ContentError::Contract(format!(
                "decoration {}: material {} references an unowned texture",
                model.name, material.name
            )));
        }
    }
    Ok(())
}

/// Checks that a clip drives unique, unambiguous local TRS channels and never crosses zero scale.
pub fn validate_decoration_clip(model: &ModelAsset, clip: &ClipGroup) -> Result<()> {
    let fail = |why: &str| ContentError::Contract(format!("decoration clip {}: {why}", clip.name));
    if clip.tracks.is_empty() || !clip.period.is_finite() || clip.period <= 0.0 {
        return Err(fail("empty clip or invalid period"));
    }
    let mut seen = HashSet::new();
    for track in &clip.tracks {
        let mut nodes = model.transforms.iter().filter(|node| node.name == track.target);
        let Some(node) = nodes.next() else {
            return Err(fail(&format!("missing target {}", track.target)));
        };
        let tag = if node.bind_tail.is_some() { SKIN_JOINT_TARGET } else { NODE_TARGET };
        if nodes.next().is_some()
            || track.target_kind != TargetKind::Node
            || track.target_type != tag
            || track.component >= TRS_COMPONENTS
            || !seen.insert((&track.target, track.component))
            || track.segments.is_empty()
        {
            return Err(fail(&format!("invalid or ambiguous target {} component {}", track.target, track.component)));
        }
        for segment in &track.segments {
            let end = segment.base + segment.delta;
            if !segment.duration.is_finite()
                || segment.duration <= 0.0
                || !segment.base.is_finite()
                || !segment.delta.is_finite()
                || !end.is_finite()
                || (track.component >= 6
                    && (segment.base == 0.0 || end == 0.0 || segment.base.is_sign_negative() != end.is_sign_negative()))
            {
                return Err(fail(&format!("invalid segment for {} component {}", track.target, track.component)));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_decoration_validates_declarations() {
        let static_decor = parse_decoration("first", "lamp", "position = [1, 2.0, -3]").expect("static");
        assert_eq!(static_decor.id, "first:lamp");
        assert_eq!(static_decor.model, "openosaka-mod/first/decor/lamp");
        let text = "position = [0, 25, 0]\ncycle_ticks = 120\n[[animations]]\nclip = 'still'\nweight = 3\n[[animations]]\nclip = 'bob'\nweight = 1\n";
        let decor = parse_decoration("first", "lamp", text).expect("animated");
        let cycle = decor.animation.expect("cycle");
        assert_eq!(cycle.variants[1].clip, "openosaka-mod/first/decor/lamp/bob");
        assert_eq!(cycle.variants[0].weight.get(), 3);
        for invalid in [
            "position = [10001, 0, 0]",
            "position = [nan, 0, 0]",
            "position = [0, 0, 0]\ncycle_ticks = 1",
            "position = [0, 0, 0]\ncycle_ticks = 1\nanimations = []",
            "position = [0, 0, 0]\ncycle_ticks = 1\n[[animations]]\nclip = 'a'\nweight = 0",
            "position = [0, 0, 0]\ncycle_ticks = 1\n[[animations]]\nclip = 'a'\nweight = 1\n[[animations]]\nclip = 'a'\nweight = 1",
            "position = [0, 0, 0]\nunknown = 1",
        ] {
            assert!(parse_decoration("first", "lamp", invalid).is_err(), "{invalid}");
        }
        assert!(parse_decoration("first", "../lamp", "position = [0, 0, 0]").is_err());
    }

    #[test]
    fn mod_decoration_tickets_are_deterministic_and_bounded() {
        let total = NonZeroU32::new(4).expect("nonzero");
        for ordinal in 0..64 {
            let ticket = animation_ticket(7, "decor/first/lamp", ordinal, total);
            assert!(ticket < 4);
            assert_eq!(ticket, animation_ticket(7, "decor/first/lamp", ordinal, total));
        }
    }

    #[test]
    fn mod_decoration_rejects_zero_duration_segments() {
        let model = ModelAsset {
            name: "marker".into(),
            nodes: Vec::new(),
            transforms: vec![crate::TransformNode {
                name: "markerRoot".into(),
                attribute: 0,
                scalars: [0.0; 9],
                bind_tail: None,
            }],
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics: None,
            lights: Vec::new(),
        };
        let mut clip = ClipGroup {
            name: "bob".into(),
            period: 1.0,
            tracks: vec![crate::ScalarTrack {
                target: "markerRoot".into(),
                target_kind: TargetKind::Node,
                target_type: 4,
                component: 1,
                curve_name: "y".into(),
                segments: vec![crate::CurveSegment { duration: 1.0, delta: 1.0, base: 0.0 }],
            }],
        };
        assert!(validate_decoration_clip(&model, &clip).is_ok());
        clip.tracks[0].segments[0].duration = 0.0;
        assert!(validate_decoration_clip(&model, &clip).is_err());
    }
}
