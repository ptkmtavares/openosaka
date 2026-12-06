//! Clothing selection and appearance installation.

use crate::Rng;
use openosaka_content::save::SavedItem;

/// Wardrobe in the original's registry order; the flag marks clothing excluded in ordinary mode. Source: `0042d8c0`.
const WARDROBE: [(&str, bool); 22] = [
    ("chuchu", true),
    ("clothAzmanga", true),
    ("clothBlue", true),
    ("clothCheerLeader", true),
    ("clothDefault", false),
    ("clothHatan", true),
    ("clothPink", true),
    ("clothPink2", true),
    ("clothTrainingA", false),
    ("clothTrainingB", false),
    ("clothYamayuri", true),
    ("etona", true),
    ("jazi", false),
    ("jaziYellow", false),
    ("leotard", false),
    ("momo", true),
    ("pajamaOrange", false),
    ("swim", false),
    ("swimNoSholder1", false),
    ("swimNoSholder2", false),
    ("swimSholder1", false),
    ("swimSholder2", false),
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TexturePair {
    material: &'static str,
    texture: &'static str,
}

#[derive(Debug, Clone, Copy)]
struct Alternative {
    node: &'static str,
    pairs: &'static [TexturePair],
}

const ALTERNATIVES: [Alternative; 2] = [
    Alternative {
        node: "osaka2003E",
        pairs: &[
            TexturePair { material: "osaka2003E_m0", texture: "osaka_skinArm.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBody.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_skinLeg.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_skinNeck.tga" },
        ],
    },
    Alternative { node: "osaka2003ENagasode", pairs: &[] },
];

#[derive(Debug, Clone, Copy)]
struct Install {
    key: &'static str,
    node: Option<&'static str>,
    selected_alternative: usize,
    pairs: &'static [TexturePair],
}

// CONFIRMED install inputs, recorded from a live run of the original.
const INSTALLS: [Install; 22] = [
    Install {
        key: "chuchu",
        node: Some("chuchu"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodyChuchu.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legChuchu.tga" },
        ],
    },
    Install {
        key: "clothAzmanga",
        node: Some("miniSkirt"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "miniSkirt_m4", texture: "clothAzmanga.tga" },
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armAzmanga.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinAzmanga.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legAzmanga.tga" },
        ],
    },
    Install { key: "clothBlue", node: Some("clothBlue"), selected_alternative: 0, pairs: &[] },
    Install {
        key: "clothCheerLeader",
        node: Some("miniSkirt"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "miniSkirt_m4", texture: "clothCheerLeader.tga" },
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armCheerLeader.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinCheerLeader.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legCheerLeader.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckCheerLeader.tga" },
        ],
    },
    Install { key: "clothDefault", node: Some("osaka_clothStandard"), selected_alternative: 0, pairs: &[] },
    Install {
        key: "clothHatan",
        node: Some("miniSkirt"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "miniSkirt_m4", texture: "clothHatan.tga" },
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armHatan.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinHatan.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legHatan.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckHatan.tga" },
        ],
    },
    Install {
        key: "clothPink",
        node: Some("clothPink2"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "clothPink2_clothPink_m0", texture: "clothPink.tga" },
            TexturePair { material: "clothPink2m0", texture: "clothPink.tga" },
        ],
    },
    Install {
        key: "clothPink2",
        node: Some("clothPink2"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "clothPink2_clothPink_m0", texture: "clothOrange.tga" },
            TexturePair { material: "clothPink2m0", texture: "clothOrange.tga" },
        ],
    },
    Install {
        key: "clothTrainingA",
        node: None,
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armTrainingA.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodyTrainingA.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legTrainingApsd.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckTrainingA.tga" },
        ],
    },
    Install {
        key: "clothTrainingB",
        node: None,
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armTrainingB.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodyTrainingB.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legTrainingBpsd.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckTrainingB.tga" },
        ],
    },
    Install {
        key: "clothYamayuri",
        node: Some("miniSkirt"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "miniSkirt_m4", texture: "clothYamayuri.tga" },
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armYamayuri.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinYamayuri.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legYamayuri.tga" },
        ],
    },
    Install {
        key: "etona",
        node: Some("etonaDress"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armEtona.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legEtona.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckEtona.tga" },
        ],
    },
    Install {
        key: "jazi",
        node: Some("clothNagasode"),
        selected_alternative: 1,
        pairs: &[
            TexturePair { material: "clothNagasode_m0", texture: "jazi.tga" },
            TexturePair { material: "clothNagasode_m1", texture: "jazi.tga" },
        ],
    },
    Install {
        key: "jaziYellow",
        node: Some("clothNagasode"),
        selected_alternative: 1,
        pairs: &[
            TexturePair { material: "clothNagasode_m0", texture: "jaziYellow.tga" },
            TexturePair { material: "clothNagasode_m1", texture: "jaziYellow.tga" },
        ],
    },
    Install {
        key: "leotard",
        node: None,
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodyLeotard.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legLeotard.tga" },
        ],
    },
    Install {
        key: "momo",
        node: Some("tightSkirt"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m0", texture: "osaka_armMomo.tga" },
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinMomo.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legMomo.tga" },
            TexturePair { material: "osaka2003E_m5", texture: "osaka_neckMomo.tga" },
        ],
    },
    Install {
        key: "pajamaOrange",
        node: Some("clothNagasode"),
        selected_alternative: 1,
        pairs: &[
            TexturePair { material: "clothNagasode_m0", texture: "pajamaOrange.tga" },
            TexturePair { material: "clothNagasode_m1", texture: "pajamaOrange.tga" },
        ],
    },
    Install {
        key: "swim",
        node: Some("katahimo"),
        selected_alternative: 0,
        pairs: &[TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodySwim.tga" }],
    },
    Install {
        key: "swimNoSholder1",
        node: None,
        selected_alternative: 0,
        pairs: &[TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodySwimNS1.tga" }],
    },
    Install {
        key: "swimNoSholder2",
        node: None,
        selected_alternative: 0,
        pairs: &[TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodySwimNS2.tga" }],
    },
    Install {
        key: "swimSholder1",
        node: Some("katahimo"),
        selected_alternative: 0,
        pairs: &[
            TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodySwimSholder1.tga" },
            TexturePair { material: "osaka2003E_m4", texture: "osaka_legSwimSholder1.tga" },
        ],
    },
    Install {
        key: "swimSholder2",
        node: Some("katahimo"),
        selected_alternative: 0,
        pairs: &[TexturePair { material: "osaka2003E_m1", texture: "osaka_skinBodySwimSholder2.tga" }],
    },
];

/// One simulation-authored render gate, keyed by source scene-node name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppearanceNodeGate {
    /// HGM scene-node name without the runtime `::the` suffix.
    pub node: &'static str,
    /// Current SDK property-13 value.
    pub gate: f32,
}

/// One current material-to-texture assignment, keyed by source material name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearanceTexture {
    /// HGM material name without the runtime `::the` suffix.
    pub material: &'static str,
    /// Original texture filename, including `.tga`.
    pub texture: &'static str,
}

/// Current renderer-independent appearance writes, retained across uninstalls because the source
/// callback changes texture pointers but never restores them.
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceState {
    node_gates: Vec<AppearanceNodeGate>,
    textures: Vec<AppearanceTexture>,
}

pub(crate) fn routine_clothing(name: &str) -> Option<&'static str> {
    INSTALLS.iter().find(|install| install.key == name).map(|install| install.key)
}

impl AppearanceState {
    pub(crate) fn write_routine(
        &self,
        writer: &mut crate::simulation::routine::Writer,
    ) -> Result<(), crate::simulation::RoutineError> {
        writer.len(self.node_gates.len())?;
        for entry in &self.node_gates {
            writer.text(entry.node)?;
            writer.f32(entry.gate);
        }
        writer.len(self.textures.len())?;
        for entry in &self.textures {
            writer.text(entry.material)?;
            writer.text(entry.texture)?;
        }
        Ok(())
    }

    pub(crate) fn read_routine(
        &mut self,
        reader: &mut crate::simulation::routine::Reader<'_>,
    ) -> Result<(), crate::simulation::RoutineError> {
        use crate::simulation::RoutineError;
        let count = self.node_gates.len();
        if reader.len(count)? != count {
            return Err(RoutineError::Invalid);
        }
        for entry in &mut self.node_gates {
            if reader.text(4096)? != entry.node {
                return Err(RoutineError::Invalid);
            }
            entry.gate = reader.f32()?;
            if !entry.gate.is_finite() || entry.gate.abs() > 10_000.0 {
                return Err(RoutineError::Invalid);
            }
        }
        let pairs = || {
            ALTERNATIVES
                .iter()
                .flat_map(|alternative| alternative.pairs.iter())
                .chain(INSTALLS.iter().flat_map(|install| install.pairs.iter()))
        };
        let count = reader.len(pairs().count())?;
        let mut textures: Vec<AppearanceTexture> = Vec::with_capacity(count);
        for _ in 0..count {
            let material = reader.text(4096)?;
            let texture = reader.text(4096)?;
            let pair = pairs()
                .find(|pair| pair.material == material && pair.texture == texture)
                .ok_or(RoutineError::Invalid)?;
            if textures.iter().any(|entry| entry.material == pair.material) {
                return Err(RoutineError::Invalid);
            }
            textures.push(AppearanceTexture { material: pair.material, texture: pair.texture });
        }
        self.textures = textures;
        Ok(())
    }

    pub(crate) fn new(clothing: &'static str) -> Self {
        let mut state = Self {
            node_gates: Vec::with_capacity(INSTALLS.len() + ALTERNATIVES.len()),
            textures: Vec::with_capacity(16),
        };
        state.install(clothing);
        state
    }

    pub(crate) fn install(&mut self, clothing: &'static str) {
        #[expect(clippy::expect_used, reason = "selected clothing has a live appearance install table entry")]
        let install = INSTALLS
            .iter()
            .find(|install| install.key == clothing)
            .expect("selected clothing has a live appearance install table entry");
        for receiver in INSTALLS {
            if let Some(node) = receiver.node {
                self.set_gate(node, 0.0);
            }
        }
        for (index, alternative) in ALTERNATIVES.iter().enumerate() {
            self.set_gate(alternative.node, if index == install.selected_alternative { 1.0 } else { 0.0 });
        }
        for pair in ALTERNATIVES[install.selected_alternative].pairs {
            self.set_texture(pair.material, pair.texture);
        }
        for pair in install.pairs {
            self.set_texture(pair.material, pair.texture);
        }
        if let Some(node) = install.node {
            self.set_gate(node, 1.0);
        }
    }

    /// Node gates of the installed clothing.
    pub fn node_gates(&self) -> &[AppearanceNodeGate] {
        &self.node_gates
    }

    /// Textures of the installed clothing.
    pub fn textures(&self) -> &[AppearanceTexture] {
        &self.textures
    }

    /// Iterates every filename in the live install table; repeated names are retained.
    pub fn texture_files() -> impl Iterator<Item = &'static str> {
        ALTERNATIVES
            .iter()
            .flat_map(|alternative| alternative.pairs.iter())
            .chain(INSTALLS.iter().flat_map(|install| install.pairs.iter()))
            .map(|pair| pair.texture)
    }

    fn set_gate(&mut self, node: &'static str, gate: f32) {
        if let Some(current) = self.node_gates.iter_mut().find(|current| current.node == node) {
            current.gate = gate;
        } else {
            self.node_gates.push(AppearanceNodeGate { node, gate });
        }
    }

    fn set_texture(&mut self, material: &'static str, texture: &'static str) {
        if let Some(current) = self.textures.iter_mut().find(|current| current.material == material) {
            current.texture = texture;
        } else {
            self.textures.push(AppearanceTexture { material, texture });
        }
    }
}

/// Eligible wardrobe mask after the exclusion filter: hirahira keeps every name except
/// `clothDefault`, ordinary mode drops entries whose argument7 flag is set.
fn eligible(active: u32, hirahira: bool) -> u32 {
    let mut mask = active;
    for (index, &(name, ordinary_exclusion)) in WARDROBE.iter().enumerate() {
        let excluded = if hirahira { name == "clothDefault" } else { ordinary_exclusion };
        if excluded {
            mask &= !(1u32 << index);
        }
    }
    mask
}

/// Shared selector: an empty eligible mask selects `clothDefault` with no draw. A `requested`
/// name (the `changeCloth` first token, `pajama` read as `pajamaOrange`) wins with no draw when
/// eligible. Otherwise one draw `rank = next_u15 % count` picks by wardrobe order.
fn select(eligible: u32, requested: Option<&str>, rng: &mut Rng) -> &'static str {
    let count = eligible.count_ones();
    if count == 0 {
        return "clothDefault";
    }
    if let Some(name) = requested {
        let name = if name == "pajama" { "pajamaOrange" } else { name };
        if let Some(index) = WARDROBE.iter().position(|&(entry, _)| entry == name)
            && eligible & (1u32 << index) != 0
        {
            return WARDROBE[index].0;
        }
    }
    let rank = u32::from(rng.next_u15()) % count;
    let mut mask = eligible;
    for _ in 0..rank {
        mask &= mask - 1;
    }
    WARDROBE[mask.trailing_zeros() as usize].0
}

/// Chooses the initial unresolved clothing index from original save/config inputs.
/// Implements the original 22-class roster, filter, one RNG draw and empty fallback.
/// Does not install clothing or infer the separate OSAKA base skin/material.
pub fn choose_startup_clothing(items: &[SavedItem<'_>], hirahira: bool, rng: &mut Rng) -> &'static str {
    let mut active = 0u32;
    for item in items {
        if let Some(index) = WARDROBE.iter().position(|&(name, _)| item.key.matches_ansi_cstr(name.as_bytes())) {
            let bit = 1u32 << index;
            if item.status == 1 {
                active |= bit;
            } else {
                active &= !bit;
            }
        }
    }
    select(eligible(active, hirahira), None, rng)
}

/// Original `changeCloth` (`0044d510`) choice: `is_active(name)` is the registry `vt+18` status of
/// each clothing receiver and `requested` is the command's first token. Returns the clothing to
/// activate; the RNG is drawn only when no eligible name matches.
pub(crate) fn change_clothing(
    is_active: impl Fn(&str) -> bool,
    hirahira: bool,
    requested: Option<&str>,
    rng: &mut Rng,
) -> &'static str {
    let mut active = 0u32;
    for (index, &(name, _)) in WARDROBE.iter().enumerate() {
        if is_active(name) {
            active |= 1u32 << index;
        }
    }
    select(eligible(active, hirahira), requested, rng)
}

#[cfg(test)]
mod tests {
    use super::{ALTERNATIVES, AppearanceState, INSTALLS};

    #[test]
    fn every_clothing_receiver_can_be_selected_and_installed() {
        use crate::items::{ItemKind, RECEIVERS};
        use openosaka_content::save::{ItemKey, SavedItem};

        for &(key, _) in &super::WARDROBE {
            assert!(
                RECEIVERS.iter().any(|&(name, kind, _)| name == key && kind == ItemKind::Clothing),
                "{key} has no clothing receiver"
            );
        }
        for &(key, _, _) in RECEIVERS.iter().filter(|(_, kind, _)| *kind == ItemKind::Clothing) {
            let items = [SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: 1 }];
            let chosen = super::choose_startup_clothing(&items, true, &mut crate::Rng::new(1));
            assert_eq!(chosen, key, "{key} cannot be selected from its save record");
            let appearance = AppearanceState::new(chosen);
            assert!(appearance.node_gates().iter().any(|gate| gate.gate == 1.0), "{key} has no visible node");
        }
    }

    #[test]
    fn every_install_entry_selects_a_valid_alternative_and_installs() {
        for install in &INSTALLS {
            assert!(install.selected_alternative < ALTERNATIVES.len(), "{} selects a missing alternative", install.key);
            let _ = AppearanceState::new(install.key);
        }
    }
}
