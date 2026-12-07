//! Clothing selection and appearance installation.

use crate::Rng;
use crate::tables::tables;
use openosaka_content::save::SavedItem;

/// A material and the texture it shows (`rules/clothing.luau`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TexturePair {
    pub(crate) material: &'static str,
    pub(crate) texture: &'static str,
}

/// A body node variant a garment can select, and its textures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Alternative {
    pub(crate) node: &'static str,
    pub(crate) pairs: &'static [TexturePair],
}

/// The install inputs of one garment, CONFIRMED from a live run of the original.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Install {
    pub(crate) key: &'static str,
    pub(crate) node: Option<&'static str>,
    pub(crate) selected_alternative: usize,
    pub(crate) pairs: &'static [TexturePair],
}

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
    tables().installs.iter().find(|install| install.key == name).map(|install| install.key)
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
            tables()
                .alternatives
                .iter()
                .flat_map(|alternative| alternative.pairs.iter())
                .chain(tables().installs.iter().flat_map(|install| install.pairs.iter()))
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
            node_gates: Vec::with_capacity(tables().installs.len() + tables().alternatives.len()),
            textures: Vec::with_capacity(16),
        };
        state.install(clothing);
        state
    }

    pub(crate) fn install(&mut self, clothing: &'static str) {
        #[expect(clippy::expect_used, reason = "selected clothing has a live appearance install table entry")]
        let install = tables()
            .installs
            .iter()
            .find(|install| install.key == clothing)
            .expect("selected clothing has a live appearance install table entry");
        for receiver in &tables().installs {
            if let Some(node) = receiver.node {
                self.set_gate(node, 0.0);
            }
        }
        for (index, alternative) in tables().alternatives.iter().enumerate() {
            self.set_gate(alternative.node, if index == install.selected_alternative { 1.0 } else { 0.0 });
        }
        for pair in tables().alternatives[install.selected_alternative].pairs {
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
        tables()
            .alternatives
            .iter()
            .flat_map(|alternative| alternative.pairs.iter())
            .chain(tables().installs.iter().flat_map(|install| install.pairs.iter()))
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
    for (index, &(name, ordinary_exclusion)) in tables().wardrobe.iter().enumerate() {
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
        if let Some(index) = tables().wardrobe.iter().position(|&(entry, _)| entry == name)
            && eligible & (1u32 << index) != 0
        {
            return tables().wardrobe[index].0;
        }
    }
    let rank = u32::from(rng.next_u15()) % count;
    let mut mask = eligible;
    for _ in 0..rank {
        mask &= mask - 1;
    }
    tables().wardrobe[mask.trailing_zeros() as usize].0
}

/// Chooses the initial unresolved clothing index from original save/config inputs.
/// Implements the original 22-class roster, filter, one RNG draw and empty fallback.
/// Does not install clothing or infer the separate OSAKA base skin/material.
pub fn choose_startup_clothing(items: &[SavedItem<'_>], hirahira: bool, rng: &mut Rng) -> &'static str {
    let mut active = 0u32;
    for item in items {
        if let Some(index) = tables().wardrobe.iter().position(|&(name, _)| item.key.matches_ansi_cstr(name.as_bytes()))
        {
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
    for (index, &(name, _)) in tables().wardrobe.iter().enumerate() {
        if is_active(name) {
            active |= 1u32 << index;
        }
    }
    select(eligible(active, hirahira), requested, rng)
}

#[cfg(test)]
mod tests {
    use super::{AppearanceState, tables};

    #[test]
    fn every_clothing_receiver_can_be_selected_and_installed() {
        use crate::items::{ItemKind, receivers};
        use openosaka_content::save::{ItemKey, SavedItem};

        for &(key, _) in &tables().wardrobe {
            assert!(
                receivers().iter().any(|&(name, kind, _)| name == key && kind == ItemKind::Clothing),
                "{key} has no clothing receiver"
            );
        }
        for &(key, _, _) in receivers().iter().filter(|(_, kind, _)| *kind == ItemKind::Clothing) {
            let items = [SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: 1 }];
            let chosen = super::choose_startup_clothing(&items, true, &mut crate::Rng::new(1));
            assert_eq!(chosen, key, "{key} cannot be selected from its save record");
            let appearance = AppearanceState::new(chosen);
            assert!(appearance.node_gates().iter().any(|gate| gate.gate == 1.0), "{key} has no visible node");
        }
    }

    #[test]
    fn every_install_entry_selects_a_valid_alternative_and_installs() {
        for install in &tables().installs {
            assert!(
                install.selected_alternative < tables().alternatives.len(),
                "{} selects a missing alternative",
                install.key
            );
            let _ = AppearanceState::new(install.key);
        }
    }
}
