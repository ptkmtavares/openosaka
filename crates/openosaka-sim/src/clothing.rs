//! Clothing selection and appearance installation.

use crate::Rng;
use crate::tables::Tables;
use openosaka_content::save::SavedItem;

/// A material and the texture it shows (`rules/clothing.luau`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TexturePair<'r> {
    pub(crate) material: &'r str,
    pub(crate) texture: &'r str,
}

/// A body node variant a garment can select, and its textures.
#[derive(Debug, Clone)]
pub(crate) struct Alternative<'r> {
    pub(crate) node: &'r str,
    pub(crate) pairs: Vec<TexturePair<'r>>,
}

/// The install inputs of one garment, CONFIRMED from a live run of the original.
#[derive(Debug, Clone)]
pub(crate) struct Install<'r> {
    pub(crate) key: &'r str,
    /// Whether it was made for the body in force; installing one that was not installs `clothDefault`.
    pub(crate) fits: bool,
    pub(crate) node: Option<&'r str>,
    pub(crate) selected_alternative: usize,
    pub(crate) pairs: Vec<TexturePair<'r>>,
}

/// One simulation-authored render gate, keyed by source scene-node name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppearanceNodeGate<'r> {
    /// HGM scene-node name without the runtime `::the` suffix.
    pub node: &'r str,
    /// Current SDK property-13 value.
    pub gate: f32,
}

/// One current material-to-texture assignment, keyed by source material name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearanceTexture<'r> {
    /// HGM material name without the runtime `::the` suffix.
    pub material: &'r str,
    /// Original texture filename, including `.tga`.
    pub texture: &'r str,
}

/// Current renderer-independent appearance writes. On the game's own body the textures are retained across uninstalls
/// because the source callback changes texture pointers but never restores them. On a declared body, which has no
/// body variant textures to set back, each install starts from the textures of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceState<'r> {
    node_gates: Vec<AppearanceNodeGate<'r>>,
    textures: Vec<AppearanceTexture<'r>>,
}

impl<'r> Tables<'r> {
    /// The garment named `name` in the install table, by its table key.
    pub(crate) fn clothing(&self, name: &str) -> Option<&'r str> {
        self.installs.iter().find(|install| install.key == name).map(|install| install.key)
    }
}

impl<'r> AppearanceState<'r> {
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
        tables: &Tables<'r>,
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
            tables
                .alternatives
                .iter()
                .flat_map(|alternative| alternative.pairs.iter())
                .chain(tables.installs.iter().flat_map(|install| install.pairs.iter()))
        };
        let count = reader.len(pairs().count())?;
        let mut textures: Vec<AppearanceTexture<'r>> = Vec::with_capacity(count);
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

    pub(crate) fn new(tables: &Tables<'r>, clothing: &str) -> Self {
        let mut state = Self {
            node_gates: Vec::with_capacity(
                tables.installs.len() + tables.alternatives.len() + tables.unnamed_nodes.len(),
            ),
            textures: Vec::with_capacity(16),
        };
        state.install(tables, clothing);
        state
    }

    pub(crate) fn install(&mut self, tables: &Tables<'r>, clothing: &str) {
        #[expect(clippy::expect_used, reason = "selected clothing has a live appearance install table entry")]
        let entry = |key: &str| {
            tables
                .installs
                .iter()
                .find(|install| install.key == key)
                .expect("selected clothing has a live appearance install table entry")
        };
        let mut install = entry(clothing);
        if !install.fits {
            // The rules refuse a `clothDefault` that does not fit.
            install = entry("clothDefault");
        }
        if tables.declared_body {
            self.textures.clear();
        }
        let named = tables.installs.iter().filter_map(|receiver| receiver.node);
        for node in named.chain(tables.unnamed_nodes.iter().copied()) {
            self.set_gate(node, 0.0);
        }
        for (index, alternative) in tables.alternatives.iter().enumerate() {
            self.set_gate(alternative.node, if index == install.selected_alternative { 1.0 } else { 0.0 });
        }
        for pair in &tables.alternatives[install.selected_alternative].pairs {
            self.set_texture(pair.material, pair.texture);
        }
        for pair in &install.pairs {
            self.set_texture(pair.material, pair.texture);
        }
        if let Some(node) = install.node {
            self.set_gate(node, 1.0);
        }
    }

    /// Node gates of the installed clothing.
    pub fn node_gates(&self) -> &[AppearanceNodeGate<'r>] {
        &self.node_gates
    }

    /// Textures of the installed clothing.
    pub fn textures(&self) -> &[AppearanceTexture<'r>] {
        &self.textures
    }

    fn set_gate(&mut self, node: &'r str, gate: f32) {
        if let Some(current) = self.node_gates.iter_mut().find(|current| current.node == node) {
            current.gate = gate;
        } else {
            self.node_gates.push(AppearanceNodeGate { node, gate });
        }
    }

    fn set_texture(&mut self, material: &'r str, texture: &'r str) {
        if let Some(current) = self.textures.iter_mut().find(|current| current.material == material) {
            current.texture = texture;
        } else {
            self.textures.push(AppearanceTexture { material, texture });
        }
    }
}

/// Eligible wardrobe mask after the fit and exclusion filters: a garment that does not fit the body in force is left
/// out, hirahira keeps every other name except `clothDefault`, ordinary mode drops entries whose argument7 flag is set.
fn eligible(tables: &Tables<'_>, active: u32, hirahira: bool) -> u32 {
    let mut mask = active & tables.fitting;
    for (index, &(name, ordinary_exclusion)) in tables.wardrobe.iter().enumerate() {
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
fn select<'r>(tables: &Tables<'r>, eligible: u32, requested: Option<&str>, rng: &mut Rng) -> &'r str {
    let count = eligible.count_ones();
    if count == 0 {
        return "clothDefault";
    }
    if let Some(name) = requested {
        let name = if name == "pajama" { "pajamaOrange" } else { name };
        if let Some(index) = tables.wardrobe.iter().position(|&(entry, _)| entry == name)
            && eligible & (1u32 << index) != 0
        {
            return tables.wardrobe[index].0;
        }
    }
    let rank = u32::from(rng.next_u15()) % count;
    let mut mask = eligible;
    for _ in 0..rank {
        mask &= mask - 1;
    }
    tables.wardrobe[mask.trailing_zeros() as usize].0
}

/// Chooses the initial unresolved clothing index from original save/config inputs.
/// Implements the original 22-class roster, filter, one RNG draw and empty fallback.
/// Does not install clothing or infer the separate OSAKA base skin/material.
pub fn choose_startup_clothing<'r>(
    tables: &Tables<'r>,
    items: &[SavedItem<'_>],
    hirahira: bool,
    rng: &mut Rng,
) -> &'r str {
    let mut active = 0u32;
    for item in items {
        if let Some(index) = tables.wardrobe.iter().position(|&(name, _)| item.key.matches_ansi_cstr(name.as_bytes())) {
            let bit = 1u32 << index;
            if item.status == 1 {
                active |= bit;
            } else {
                active &= !bit;
            }
        }
    }
    select(tables, eligible(tables, active, hirahira), None, rng)
}

/// Original `changeCloth` (`0044d510`) choice: `is_active(name)` is the registry `vt+18` status of
/// each clothing receiver and `requested` is the command's first token. Returns the clothing to
/// activate; the RNG is drawn only when no eligible name matches.
pub(crate) fn change_clothing<'r>(
    tables: &Tables<'r>,
    is_active: impl Fn(&str) -> bool,
    hirahira: bool,
    requested: Option<&str>,
    rng: &mut Rng,
) -> &'r str {
    let mut active = 0u32;
    for (index, &(name, _)) in tables.wardrobe.iter().enumerate() {
        if is_active(name) {
            active |= 1u32 << index;
        }
    }
    select(tables, eligible(tables, active, hirahira), requested, rng)
}

#[cfg(test)]
mod tests {
    use super::{AppearanceState, Tables, change_clothing, choose_startup_clothing};
    use crate::Rng;
    use openosaka_content::save::{ItemKey, SavedItem};
    use openosaka_content::{ModRules, RuleFile};
    use openosaka_rules::Ruleset;

    /// The built-in rules followed by one mod's rule file.
    fn modded(source: &str) -> Ruleset {
        let file = RuleFile { name: "doll/rules.luau".to_owned(), source: source.to_owned() };
        Ruleset::with_mods(&[ModRules { id: "doll".to_owned(), files: vec![file], ..ModRules::default() }])
            .expect("the rules load")
    }

    /// A body mod that takes `clothDefault` and `clothPink`.
    const DOLL: &str = r#"
        data:extend { { type = "body", name = "mannequin" } }
        data:modify { type = "garment", name = "clothDefault", body = "mannequin", node = "dollShirt",
            pairs = { { "doll_top", "clothOrange.tga" } } }
        data:modify { type = "garment", name = "clothPink", body = "mannequin", node = "dollDress", alternative = 1,
            pairs = { { "doll_skirt", "clothPink.tga" } } }
    "#;

    /// The garments `changeCloth` picks one after another with everything owned, and the draw that follows them.
    fn selections(tables: &Tables<'_>, hirahira: bool) -> (Vec<String>, u16) {
        let mut rng = Rng::new(7);
        let picked = (0..64).map(|_| change_clothing(tables, |_| true, hirahira, None, &mut rng).to_owned()).collect();
        (picked, rng.next_u15())
    }

    #[test]
    fn a_garment_for_a_body_that_is_not_there_changes_no_draw() {
        let extra = modded(
            r#"data:extend {
                { type = "item", name = "dollHat", class = "clothing", price = 1 },
                { type = "garment", name = "dollHat", ordinary_excluded = false, alternative = 0, body = "mannequin" },
            }"#,
        );
        let (stock, extra) = (Tables::of(Ruleset::builtin()), Tables::of(&extra));
        for hirahira in [false, true] {
            assert_eq!(selections(&extra, hirahira), selections(&stock, hirahira), "hirahira {hirahira}");
        }
    }

    #[test]
    fn only_the_garments_of_the_body_in_force_are_drawn_or_taken_by_name() {
        let ruleset = modded(DOLL);
        let tables = Tables::of(&ruleset);
        for (hirahira, only) in [(false, "clothDefault"), (true, "clothPink")] {
            let (picked, _) = selections(&tables, hirahira);
            assert!(picked.iter().all(|name| name == only), "hirahira {hirahira}: {picked:?}");
            // A name that does not fit draws as an ineligible one does.
            let (mut asked, mut unasked) = (Rng::new(3), Rng::new(3));
            assert_eq!(change_clothing(&tables, |_| true, hirahira, Some("swim"), &mut asked), only);
            assert_eq!(change_clothing(&tables, |_| true, hirahira, None, &mut unasked), only);
            assert_eq!(asked.next_u15(), unasked.next_u15(), "hirahira {hirahira}");
        }
    }

    #[test]
    fn a_declared_body_gets_its_garments_textures_and_no_others() {
        let ruleset = modded(DOLL);
        let tables = Tables::of(&ruleset);
        let shown = |appearance: &AppearanceState<'_>, node: &str| {
            appearance.node_gates().iter().find(|gate| gate.node == node).map(|gate| gate.gate)
        };
        let textures = |appearance: &AppearanceState<'_>| {
            appearance.textures().iter().map(|pair| format!("{} {}", pair.material, pair.texture)).collect::<Vec<_>>()
        };
        let mut appearance = AppearanceState::new(&tables, "clothPink");
        assert_eq!(textures(&appearance), ["doll_skirt clothPink.tga"]);
        assert_eq!(shown(&appearance, "dollDress"), Some(1.0));
        assert_eq!(shown(&appearance, "dollShirt"), Some(0.0));
        let variants = ["osaka2003E", "osaka2003ENagasode"].map(|node| shown(&appearance, node));
        assert_eq!(variants, [Some(1.0), Some(0.0)], "the game's long sleeves never replace the declared body");
        assert_eq!(shown(&appearance, "katahimo"), Some(0.0), "the node of a garment that does not fit stays hidden");
        assert_eq!(shown(&appearance, "osaka_clothStandard"), Some(0.0), "so does the one the body mod took over");

        appearance.install(&tables, "clothDefault");
        assert_eq!(textures(&appearance), ["doll_top clothOrange.tga"], "the dress leaves no texture behind");
        let fallback = appearance.clone();

        appearance.install(&tables, "swim");
        assert_eq!(appearance, fallback, "a garment that does not fit looks as clothDefault");
        assert_eq!(tables.texture_files().collect::<Vec<_>>(), ["clothOrange.tga", "clothPink.tga"]);
    }

    #[test]
    fn an_owned_garment_that_does_not_fit_stays_in_the_save_and_is_not_worn() {
        let ruleset = modded(DOLL);
        let tables = Tables::of(&ruleset);
        let saved = [SavedItem { key: ItemKey::Ansi(b"swim"), status: 1 }];
        let items = crate::items::from_save(&tables, &saved);
        assert!(items.saved_items().contains(&saved[0]));
        assert!(!tables.is_offered("swim"));
        for hirahira in [false, true] {
            assert_eq!(choose_startup_clothing(&tables, &saved, hirahira, &mut Rng::new(1)), "clothDefault");
        }
    }

    #[test]
    fn every_clothing_receiver_can_be_selected_and_installed() {
        use crate::items::ItemKind;
        use openosaka_content::save::{ItemKey, SavedItem};

        let tables = Tables::of(Ruleset::builtin());
        let receivers = || tables.receivers();
        for &(key, _) in &tables.wardrobe {
            assert!(
                receivers().iter().any(|&(name, kind, _)| name == key && kind == ItemKind::Clothing),
                "{key} has no clothing receiver"
            );
        }
        for &(key, _, _) in receivers().iter().filter(|(_, kind, _)| *kind == ItemKind::Clothing) {
            let items = [SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: 1 }];
            let chosen = super::choose_startup_clothing(&tables, &items, true, &mut crate::Rng::new(1));
            assert_eq!(chosen, key, "{key} cannot be selected from its save record");
            let appearance = AppearanceState::new(&tables, chosen);
            assert!(appearance.node_gates().iter().any(|gate| gate.gate == 1.0), "{key} has no visible node");
        }
    }

    #[test]
    fn every_install_entry_selects_a_valid_alternative_and_installs() {
        let tables = Tables::of(Ruleset::builtin());
        for install in &tables.installs {
            assert!(
                install.selected_alternative < tables.alternatives.len(),
                "{} selects a missing alternative",
                install.key
            );
            let _ = AppearanceState::new(&tables, install.key);
        }
    }
}
