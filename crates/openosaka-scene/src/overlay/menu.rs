//! CONFIGMENU panel (`model/model02.bin`, texture `config.tga`), the in-game settings overlay. The panel is the
//! source HGM drawn flat (unlit) through the overlay camera: model X is screen right, model Z is screen down,
//! model Y is the layer (larger = nearer), and one model unit is `viewport_width / 640` pixels.
//!
//! Evidence (static, `00428f60` constructor, `0042a7c0` synchronize, `0042a950` input, `0042b460` glyph layout,
//! `0042a8b0`/`0042a8e0` scale and pointer transform; pixel oracle: a captured screenshot of the open menu):
//! * CONFIRMED scale `w * 0.15625` on the root (`100` at 640) with pointer `(p - size/2) / (scale * 0.01)`, i.e. the panel
//!   scales with the viewport width only and settles at its centre.
//! * CONFIRMED hit rectangles: stars `+-8`, buttons `+-(55, 16)`, dialog buttons `+-(24, 11)` about the node
//!   translation, half-open `[min, max)`.
//! * CONFIRMED visibility rules: exactly one star of each setting is drawn; a button draws its `over` node while the
//!   pointer is in its rectangle and its normal node otherwise; a dialog draws its frame plus one of OFF/OVER per button.
//! * CONFIRMED number text: money is the integer with `,` every three digits (`nKanma` glyph, advance 6), progress is
//!   `%.2f` (`.` is the `nConma` glyph, advance 6), digits advance 12, laid out right to left from `x = 80` at
//!   `z = 75` (money) and `z = 95` (progress); `nYen` sits at `(92, 75)` and `nPercent` at `(92, 95)`.
//! * LIKELY draw order: ascending node Y, FIFO within equal Y (background, buttons, numbers, stars, dialogs).
//! * LIKELY: while a dialog is up the button that opened it keeps its `over` node (the button update `004289b0` only
//!   runs in the no-dialog branch of `0042a950`, and the click that opened the dialog was inside its rectangle).
use super::shop::push_mesh_draws;
use crate::Catalog;
use crate::scene::frame_vec::{FramePool, IN_FLIGHT};
use crate::scene::{
    CameraMatrices, Mat4, ModelAsset, NEXT_SCENE_PRODUCER_ID, NodeReference, Ordering, OverlayCamera, PreparedCloth,
    PreparedDraw, PreparedLight, PreparedScene, SceneAssets, SceneError, contract, math, shader_rows,
};
use openosaka_core::text::StackText;
use openosaka_rules::tables::{MenuButtonDef, MenuDialogDef, MenuSettingDef, TableDefs};
use std::fmt::Write as _;

/// A setting value a star sets when chosen (the `WindowConfig`/`WindowMode` index or the bool of the row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuSetting {
    /// Canvas size: 0 small, 1 medium, 2 big.
    Resolution(u8),
    /// Window shape: 0 speech-bubble clip, 1 plain window, 2 borderless fullscreen.
    Shape(u8),
    /// Window position fixed (`true`) or movable.
    Fix(bool),
    /// Window kept above other windows.
    Topmost(bool),
    /// Automatic camera (`true`) or manual camera.
    Camera(bool),
    /// Hirahira effect on or off.
    Hirahira(bool),
    /// Audio on or off.
    Sound(bool),
}

/// The two confirmation dialogs of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuDialog {
    /// Confirm quitting the game.
    Quit,
    /// Confirm resetting the progression to a fresh start.
    Initialize,
}

/// Something the pointer or keyboard focus can be on in the menu: a hit rectangle of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    /// A setting star.
    Setting(MenuSetting),
    /// The Initialize button (opens [`MenuDialog::Initialize`]).
    Initialize,
    /// The Quit button (opens [`MenuDialog::Quit`]).
    Quit,
    /// The OK button that closes the menu.
    Decide,
    /// The cancel button of the open dialog.
    DialogCancel,
    /// The OK button of the open dialog.
    DialogConfirm,
}

/// Menu state for one pass.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    /// Canvas size in pixels, width then height.
    pub viewport: (u32, u32),
    /// Selected [`MenuSetting::Resolution`] value.
    pub resolution: u8,
    /// Selected [`MenuSetting::Shape`] value.
    pub shape: u8,
    /// Selected [`MenuSetting::Fix`] value.
    pub fix: bool,
    /// Selected [`MenuSetting::Topmost`] value.
    pub topmost: bool,
    /// Selected [`MenuSetting::Camera`] value.
    pub camera: bool,
    /// Selected [`MenuSetting::Hirahira`] value.
    pub hirahira: bool,
    /// Selected [`MenuSetting::Sound`] value.
    pub sound: bool,
    /// Yen; the source clamps the printed value to `100_000_000`.
    pub balance: u32,
    /// Percent as printed (`ratio * 100`, formatted `%.2f`).
    pub progress: f32,
    /// Target under the pointer (or keyboard focus), drawn in its hover state.
    pub hover: Option<MenuTarget>,
    /// Native keyboard accessibility: a translucent authored-star preview, never a selected value.
    pub keyboard_focus: bool,
    /// Dialog currently open over the panel.
    pub dialog: Option<MenuDialog>,
    /// Model unit -> viewport pixel factor; `source_scale(viewport)` reproduces the original.
    pub scale: f32,
    /// Horizontal translation of the entire panel in canvas pixels, negative while entering from the left.
    pub offset_x: f32,
}

#[derive(Debug)]
struct StarSpec<'r> {
    node: &'r str,
    setting: MenuSetting,
    centre: [f32; 2],
}

#[derive(Debug)]
struct ButtonSpec<'r> {
    target: MenuTarget,
    normal: &'r str,
    over: &'r str,
    centre: [f32; 2],
}

#[derive(Debug)]
struct DialogSpec<'r> {
    opener: MenuTarget,
    frame: &'r str,
    /// Dialog node X/Z set by the constructor.
    centre: [f32; 2],
    cancel: [&'r str; 2],
    ok: [&'r str; 2],
}

/// The panel's measurements and node tables, declared in `rules/overlay.luau`, with every name borrowed from the rules.
#[derive(Debug)]
pub(crate) struct Layout<'r> {
    /// `0042a8b0` scales the root by `width * 0.15625` where the authored layout is this wide.
    reference_width: f32,
    /// Half-size of a setting star's hit rectangle, in model units.
    star_half: [f32; 2],
    /// Half-size of the Initialize, Quit and OK buttons' hit rectangle, in model units.
    button_half: [f32; 2],
    /// Half-size of a dialog button's hit rectangle, in model units.
    dialog_button_half: [f32; 2],
    /// Dialog cancel button node translation relative to its dialog node.
    dialog_cancel: [f32; 2],
    /// Dialog OK button node translation relative to its dialog node.
    dialog_ok: [f32; 2],
    /// Advance of a digit glyph along the number, in model units.
    digit_advance: f32,
    /// Advance of the point and comma glyphs, in model units.
    punctuation_advance: f32,
    /// Right edge and row (model X, Z) of the balance digits.
    money_right: [f32; 2],
    /// Right edge and row (model X, Z) of the progress digits.
    percent_right: [f32; 2],
    /// Model X, Z of the yen sign node.
    yen_at: [f32; 2],
    /// Model X, Z of the percent sign node.
    percent_sign_at: [f32; 2],
    /// Largest balance the menu prints (the source clamps to it).
    balance_max: u32,
    /// The glyph nodes of the digits, by digit.
    digit_nodes: Vec<&'r str>,
    /// The glyph node of the point.
    point_node: &'r str,
    /// The glyph node of the comma.
    comma_node: &'r str,
    /// `star..star15` in node order.
    stars: Vec<StarSpec<'r>>,
    /// Initialize, Quit and OK, left to right.
    buttons: Vec<ButtonSpec<'r>>,
    /// The Quit dialog, then the Initialize dialog.
    dialogs: [DialogSpec<'r>; 2],
}

fn menu_setting(setting: MenuSettingDef) -> MenuSetting {
    match setting {
        MenuSettingDef::Resolution(value) => MenuSetting::Resolution(value),
        MenuSettingDef::Shape(value) => MenuSetting::Shape(value),
        MenuSettingDef::Fix(value) => MenuSetting::Fix(value),
        MenuSettingDef::Topmost(value) => MenuSetting::Topmost(value),
        MenuSettingDef::Camera(value) => MenuSetting::Camera(value),
        MenuSettingDef::Hirahira(value) => MenuSetting::Hirahira(value),
        MenuSettingDef::Sound(value) => MenuSetting::Sound(value),
    }
}

fn menu_target(button: MenuButtonDef) -> MenuTarget {
    match button {
        MenuButtonDef::Initialize => MenuTarget::Initialize,
        MenuButtonDef::Quit => MenuTarget::Quit,
        MenuButtonDef::Decide => MenuTarget::Decide,
    }
}

impl<'r> Layout<'r> {
    #[expect(clippy::expect_used, reason = "`TableDefs::check` refused the tables without both dialogs")]
    pub(crate) fn of(defs: &'r TableDefs) -> Self {
        let menu = defs.menu();
        let dialog = |wanted: MenuDialogDef, opener: MenuTarget| {
            let dialog = defs
                .overlay
                .dialogs
                .iter()
                .find(|dialog| dialog.opener == wanted)
                .expect("`TableDefs::check` found the dialog");
            DialogSpec {
                opener,
                frame: &dialog.frame,
                centre: dialog.centre,
                cancel: dialog.cancel.each_ref().map(String::as_str),
                ok: dialog.ok.each_ref().map(String::as_str),
            }
        };
        Self {
            reference_width: menu.reference_width,
            star_half: menu.star_half,
            button_half: menu.button_half,
            dialog_button_half: menu.dialog_button_half,
            dialog_cancel: menu.dialog_cancel,
            dialog_ok: menu.dialog_ok,
            digit_advance: menu.digit_advance,
            punctuation_advance: menu.punctuation_advance,
            money_right: menu.money_right,
            percent_right: menu.percent_right,
            yen_at: menu.yen_at,
            percent_sign_at: menu.percent_sign_at,
            balance_max: menu.balance_max,
            digit_nodes: menu.digit_nodes.iter().map(String::as_str).collect(),
            point_node: &menu.point_node,
            comma_node: &menu.comma_node,
            stars: defs
                .overlay
                .stars
                .iter()
                .map(|star| StarSpec { node: &star.node, setting: menu_setting(star.setting), centre: star.centre })
                .collect(),
            buttons: defs
                .overlay
                .buttons
                .iter()
                .map(|button| ButtonSpec {
                    target: menu_target(button.target),
                    normal: &button.normal,
                    over: &button.over,
                    centre: button.centre,
                })
                .collect(),
            dialogs: [
                dialog(MenuDialogDef::Quit, MenuTarget::Quit),
                dialog(MenuDialogDef::Initialize, MenuTarget::Initialize),
            ],
        }
    }
}

impl<'r> Layout<'r> {
    fn dialog_spec(&self, dialog: MenuDialog) -> &DialogSpec<'r> {
        match dialog {
            MenuDialog::Quit => &self.dialogs[0],
            MenuDialog::Initialize => &self.dialogs[1],
        }
    }
}

/// Bytes of the longest `%.2f` text of a finite float: the sign, the 39 integer digits of `f32::MAX`, the point and
/// two decimals, with room to spare.
const PERCENT_TEXT_BYTES: usize = 48;
/// Elements of a row-vector matrix before its translation row: the three basis rows.
const BASIS_ELEMENTS: usize = 12;
/// Scale of the keyboard-focus preview star relative to the authored star.
const GLOW_SCALE: f32 = 1.25;
/// Alpha of the keyboard-focus preview star.
const GLOW_ALPHA: f32 = 0.45;

/// Y step between the depths of consecutive menu nodes of the orthographic view.
const NODE_DEPTH_STEP: f32 = 0.01;
/// Distance of the menu's orthographic view from the panel plane.
const VIEW_DEPTH: f32 = 10.0;
/// Near plane of the menu's orthographic projection.
const ORTHO_NEAR: f32 = 1.0;
/// Far plane of the menu's orthographic projection.
const ORTHO_FAR: f32 = 100_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    Digit(u8),
    Point,
    Comma,
}

impl Glyph {
    fn advance(self, layout: &Layout<'_>) -> f32 {
        match self {
            Self::Digit(_) => layout.digit_advance,
            Self::Point | Self::Comma => layout.punctuation_advance,
        }
    }

    /// The `CONFIGMENU` group node that draws the glyph.
    fn node_name<'r>(self, layout: &Layout<'r>) -> Result<&'r str, SceneError> {
        match self {
            Self::Digit(digit) => layout
                .digit_nodes
                .get(usize::from(digit))
                .copied()
                .ok_or_else(|| contract(format!("menu digit {digit} has no glyph node"))),
            Self::Point => Ok(layout.point_node),
            Self::Comma => Ok(layout.comma_node),
        }
    }
}

/// `0042b580` digit order: least significant digit first, a comma after every third digit while digits remain. Written
/// into `glyphs`, emptied first.
fn money_glyphs_into(layout: &Layout<'_>, balance: u32, glyphs: &mut Vec<Glyph>) {
    glyphs.clear();
    let mut rest = balance.min(layout.balance_max);
    let mut count = 0;
    loop {
        glyphs.push(Glyph::Digit((rest % 10) as u8));
        rest /= 10;
        count += 1;
        if rest == 0 {
            return;
        }
        if count % 3 == 0 {
            glyphs.push(Glyph::Comma);
        }
    }
}

/// `%.2f` of the float (C promotes it to double), least significant character first. Written into `glyphs`, emptied
/// first.
fn percent_glyphs_into(progress: f32, glyphs: &mut Vec<Glyph>) -> Result<(), SceneError> {
    if !progress.is_finite() {
        return Err(contract(format!("menu progress {progress} is not finite")));
    }
    let mut text = StackText::<PERCENT_TEXT_BYTES>::new();
    write!(text, "{:.2}", f64::from(progress))
        .map_err(|_| contract(format!("menu progress {progress} does not fit its text")))?;
    glyphs.clear();
    glyphs.extend(text.as_str().bytes().rev().filter_map(|byte| match byte {
        b'0'..=b'9' => Some(Glyph::Digit(byte - b'0')),
        b'.' => Some(Glyph::Point),
        _ => None,
    }));
    Ok(())
}

/// `0042b460`: glyph centres right to left from the string's right edge `right`.
fn layout_glyphs<'a>(
    layout: &'a Layout<'_>,
    glyphs: &'a [Glyph],
    right: f32,
) -> impl Iterator<Item = (Glyph, f32)> + 'a {
    let mut edge = right;
    glyphs.iter().map(move |&glyph| {
        let centre = edge - glyph.advance(layout) * 0.5;
        edge = centre - glyph.advance(layout) * 0.5;
        (glyph, centre)
    })
}

/// The original's scale (`0042a8b0`: `w * 0.15625`, with the `0.01` pointer factor): `w / 640`.
pub fn source_scale(catalog: &Catalog<'_>, viewport: (u32, u32)) -> f32 {
    viewport.0 as f32 / catalog.menu_layout().reference_width
}

/// Model-space point of a viewport pixel (`0042a8e0`).
fn pointer_model(viewport: (u32, u32), scale: f32, x: i32, y: i32) -> [f32; 2] {
    [(x as f32 - viewport.0 as f32 * 0.5) / scale, (y as f32 - viewport.1 as f32 * 0.5) / scale]
}
/// Half-size of the fixed window-drag exclusion rectangle. Source: `004291c1..004291d7`.
const PANEL_HALF: [f32; 2] = [192.0, 160.0];

/// Whether the open panel reserves this canvas pixel instead of letting the window be dragged.
/// The original uses the settled rectangle even during the slide. Source: `0042b820`, `00459c23..00459c63`.
pub fn panel_contains(viewport: (u32, u32), scale: f32, x: i32, y: i32) -> bool {
    inside(pointer_model(viewport, scale, x, y), [0.0, 0.0], PANEL_HALF)
}

fn inside(point: [f32; 2], centre: [f32; 2], half: [f32; 2]) -> bool {
    centre[0] - half[0] <= point[0]
        && point[0] < centre[0] + half[0]
        && centre[1] - half[1] <= point[1]
        && point[1] < centre[1] + half[1]
}

/// Settings in Tab order: rows top to bottom, each row's stars left to right (resolution + fix, shape + topmost, camera,
/// hirahira, sound). The resolution lists its right-most star (value 0) last, as the stars are laid out.
const TAB_ORDER: [MenuSetting; 16] = [
    MenuSetting::Resolution(2),
    MenuSetting::Resolution(1),
    MenuSetting::Resolution(0),
    MenuSetting::Fix(false),
    MenuSetting::Fix(true),
    MenuSetting::Shape(0),
    MenuSetting::Shape(1),
    MenuSetting::Shape(2),
    MenuSetting::Topmost(false),
    MenuSetting::Topmost(true),
    MenuSetting::Camera(false),
    MenuSetting::Camera(true),
    MenuSetting::Hirahira(false),
    MenuSetting::Hirahira(true),
    MenuSetting::Sound(false),
    MenuSetting::Sound(true),
];

/// Keyboard Tab order: settings rows top to bottom, then Initialize, Quit, Decide; only the two dialog choices
/// while a dialog is up.
pub fn menu_targets(catalog: &Catalog<'_>, dialog: Option<MenuDialog>) -> Vec<MenuTarget> {
    if dialog.is_some() {
        return vec![MenuTarget::DialogCancel, MenuTarget::DialogConfirm];
    }
    let mut targets: Vec<_> = TAB_ORDER.iter().map(|&setting| MenuTarget::Setting(setting)).collect();
    targets.extend(catalog.menu_layout().buttons.iter().map(|button| button.target));
    targets
}

/// Hit test of viewport pixel `(x, y)` with the original rectangles (`00428bf0`, `004289b0`, `00428e00`). Stars react
/// to clicks wherever they are, visible or not; while a dialog is up only its two buttons are targets and the
/// original treats any other click as a cancel (`0042a950`).
pub fn menu_hit(
    catalog: &Catalog<'_>,
    viewport: (u32, u32),
    scale: f32,
    dialog: Option<MenuDialog>,
    x: i32,
    y: i32,
) -> Option<MenuTarget> {
    if viewport.0 == 0 || viewport.1 == 0 {
        return None;
    }
    let layout = catalog.menu_layout();
    let point = pointer_model(viewport, scale, x, y);
    if let Some(dialog) = dialog {
        let origin = layout.dialog_spec(dialog).centre;
        let at = |offset: [f32; 2]| [origin[0] + offset[0], origin[1] + offset[1]];
        // `00428e00` keeps the last matching button, so ok wins over cancel.
        return if inside(point, at(layout.dialog_ok), layout.dialog_button_half) {
            Some(MenuTarget::DialogConfirm)
        } else if inside(point, at(layout.dialog_cancel), layout.dialog_button_half) {
            Some(MenuTarget::DialogCancel)
        } else {
            None
        };
    }
    layout
        .stars
        .iter()
        .find(|star| inside(point, star.centre, layout.star_half))
        .map(|star| MenuTarget::Setting(star.setting))
        .or_else(|| {
            layout
                .buttons
                .iter()
                .find(|button| inside(point, button.centre, layout.button_half))
                .map(|button| button.target)
        })
}

/// Whether `setting` is the current value of its row.
fn selected(view: &MenuView, setting: MenuSetting) -> bool {
    match setting {
        MenuSetting::Resolution(value) => view.resolution == value,
        MenuSetting::Shape(value) => view.shape == value,
        MenuSetting::Fix(value) => view.fix == value,
        MenuSetting::Topmost(value) => view.topmost == value,
        MenuSetting::Camera(value) => view.camera == value,
        MenuSetting::Hirahira(value) => view.hirahira == value,
        MenuSetting::Sound(value) => view.sound == value,
    }
}

/// Items the menu workspace holds before it grows: the glyph nodes, buttons, stars and a dialog, with room to spare.
const MENU_ITEMS_HINT: usize = 96;
/// Draws of a menu scene a pool vector holds before it grows: one per item of a typical view.
const MENU_DRAWS_HINT: usize = 32;

/// One drawn group node: its world matrix, mesh and name, and its place in the order the nodes were listed.
struct Item<'source> {
    world: Mat4,
    mesh: usize,
    name: &'source str,
    alpha: f32,
    sequence: usize,
}

/// What a build reads and refills: the items and glyphs of the scene being built, emptied at its start and never freed,
/// so that a build allocates nothing once they have grown.
#[derive(Default)]
struct MenuWorkspace<'source> {
    items: Vec<Item<'source>>,
    glyphs: Vec<Glyph>,
}

/// The vectors of the scenes the menu handed out, taken back once no frame holds them.
struct MenuPools<'source> {
    draws: FramePool<PreparedDraw<'source, 'source>>,
    palette_rows: FramePool<[[f32; 4]; 3]>,
    lights: FramePool<PreparedLight<'source>>,
    cloths: FramePool<PreparedCloth>,
}

impl MenuPools<'_> {
    /// Pools with the vectors the frames in flight need ready: the menu draws a few meshes, under two lights, with no skin
    /// and no cloth.
    fn new() -> Self {
        Self {
            draws: FramePool::with_capacity(IN_FLIGHT, MENU_DRAWS_HINT),
            palette_rows: FramePool::with_capacity(IN_FLIGHT, 0),
            lights: FramePool::with_capacity(IN_FLIGHT, 2),
            cloths: FramePool::with_capacity(IN_FLIGHT, 0),
        }
    }
}

/// Builds the prepared draws of the menu panel; retains the last scene so an unchanged view reuses it.
pub struct MenuScene<'source> {
    catalog: &'source Catalog<'source>,
    assets: &'source SceneAssets,
    asset: usize,
    producer_id: u64,
    revision: u64,
    last: Option<(MenuView, PreparedScene<'source, 'source>)>,
    work: MenuWorkspace<'source>,
    pools: MenuPools<'source>,
}

impl<'source> MenuScene<'source> {
    /// Binds the scene to the `CONFIGMENU` model in `assets`; fails if it was not loaded.
    pub fn new(catalog: &'source Catalog<'source>, assets: &'source SceneAssets) -> Result<Self, SceneError> {
        let asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == catalog.menu_models()[0])
            .ok_or_else(|| contract("CONFIGMENU was not resolved".into()))?;
        let producer_id = NEXT_SCENE_PRODUCER_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| current.checked_add(1))
            .map_err(|_| SceneError::Exhausted("prepared scene producer identity"))?;
        Ok(Self {
            catalog,
            assets,
            asset,
            producer_id,
            revision: 1,
            last: None,
            work: MenuWorkspace {
                items: Vec::with_capacity(MENU_ITEMS_HINT),
                glyphs: Vec::with_capacity(PERCENT_TEXT_BYTES),
            },
            pools: MenuPools::new(),
        })
    }

    fn model(&self) -> &'source ModelAsset {
        &self.assets.assets[self.asset].model
    }

    fn node(&self, name: &str) -> Result<usize, SceneError> {
        self.model()
            .nodes
            .iter()
            .position(|node| node.name == name)
            .ok_or_else(|| contract(format!("CONFIGMENU node {name} is absent")))
    }

    /// World matrix of group `node` (its TRS and every ancestor's); `overrides` replace a node's X/Z translation,
    /// which is how the constructor and `0042b460` position dialogs and glyphs.
    fn world(&self, node: usize, overrides: &[(usize, [f32; 2])]) -> Mat4 {
        let model = self.model();
        let mut world = math::IDENTITY;
        let mut current = Some(node);
        while let Some(index) = current {
            if let NodeReference::Transform(transform) = model.nodes[index].reference {
                let mut scalars = model.transforms[transform].scalars;
                if let Some((_, xz)) = overrides.iter().find(|(overridden, _)| *overridden == index) {
                    scalars[0] = xz[0];
                    scalars[2] = xz[1];
                }
                world = math::multiply(&world, &math::local_matrix(&scalars));
            }
            current = model.nodes[index].parent;
        }
        world
    }

    fn item<'items>(
        &self,
        name: &str,
        overrides: &[(usize, [f32; 2])],
        items: &'items mut Vec<Item<'source>>,
    ) -> Result<&'items mut Item<'source>, SceneError> {
        let node = self.node(name)?;
        self.item_at(node, overrides, items)
    }

    /// [`item`](Self::item) for a node already resolved.
    fn item_at<'items>(
        &self,
        node: usize,
        overrides: &[(usize, [f32; 2])],
        items: &'items mut Vec<Item<'source>>,
    ) -> Result<&'items mut Item<'source>, SceneError> {
        let model = self.model();
        let name = model.nodes[node].name.as_str();
        let mesh = model.nodes[node]
            .children
            .iter()
            .find_map(|&child| match model.nodes[child].reference {
                NodeReference::Mesh(mesh) => Some(mesh),
                NodeReference::Transform(_) => None,
            })
            .ok_or_else(|| contract(format!("CONFIGMENU node {name} has no mesh")))?;
        let at = items.len();
        items.push(Item { world: self.world(node, overrides), mesh, name, alpha: 1.0, sequence: at });
        Ok(&mut items[at])
    }

    fn glyph_items(&self, glyphs: &[Glyph], right: [f32; 2], items: &mut Vec<Item<'source>>) -> Result<(), SceneError> {
        let layout = self.catalog.menu_layout();
        for (glyph, centre) in layout_glyphs(layout, glyphs, right[0]) {
            let node = self.node(glyph.node_name(layout)?)?;
            self.item_at(node, &[(node, [centre, right[1]])], items)?;
        }
        Ok(())
    }

    /// Draws for one pass. The scene is independent of any game state; the renderer keeps its GPU resources
    /// across prepares of the same `MenuScene`. An unchanged `view` returns the previous scene, revision included.
    pub fn prepare(&mut self, view: &MenuView) -> Result<&PreparedScene<'source, 'source>, SceneError> {
        if self.last.as_ref().map(|(last, _)| last) != Some(view) {
            // The scene being replaced goes first, so that the vectors it held are free for the build.
            self.last = None;
            let scene = self.build(view)?;
            self.last = Some((view.clone(), scene));
        }
        #[expect(clippy::expect_used, reason = "`last` was set to Some on this call if it was not already current")]
        let (_, scene) = self.last.as_ref().expect("stored above");
        Ok(scene)
    }

    /// [`build_in`](Self::build_in) in the menu's own workspace, which goes back whatever the outcome.
    fn build(&mut self, view: &MenuView) -> Result<PreparedScene<'source, 'source>, SceneError> {
        let mut work = std::mem::take(&mut self.work);
        let scene = self.build_in(view, &mut work);
        self.work = work;
        scene
    }

    fn build_in(
        &mut self,
        view: &MenuView,
        work: &mut MenuWorkspace<'source>,
    ) -> Result<PreparedScene<'source, 'source>, SceneError> {
        let (width, height) = view.viewport;
        if width == 0 || height == 0 {
            return Err(contract(format!("menu viewport {width}x{height} is empty")));
        }
        let scale = view.scale;
        let catalog = self.catalog;
        let layout = catalog.menu_layout();
        let (hover, dialog) = (view.hover, view.dialog);
        work.items.clear();
        let items = &mut work.items;

        self.item("background", &[], items)?;
        for button in &layout.buttons {
            let over = match dialog {
                Some(dialog) => layout.dialog_spec(dialog).opener == button.target,
                None => hover == Some(button.target),
            };
            self.item(if over { button.over } else { button.normal }, &[], items)?;
        }
        money_glyphs_into(layout, view.balance, &mut work.glyphs);
        self.glyph_items(&work.glyphs, layout.money_right, items)?;
        percent_glyphs_into(view.progress, &mut work.glyphs)?;
        self.glyph_items(&work.glyphs, layout.percent_right, items)?;
        for (name, at) in [("nYen", layout.yen_at), ("nPercent", layout.percent_sign_at)] {
            let node = self.node(name)?;
            self.item_at(node, &[(node, at)], items)?;
        }
        // Keyboard-only feedback: reuse the authored star under the unchanged selected star. Pointer hover
        // remains exactly the original selector semantics, and hit areas never depend on this preview.
        if view.keyboard_focus
            && dialog.is_none()
            && let Some(star) = layout.stars.iter().find(|star| hover == Some(MenuTarget::Setting(star.setting)))
        {
            let glow = self.item(star.node, &[], items)?;
            for component in &mut glow.world[..BASIS_ELEMENTS] {
                *component *= GLOW_SCALE;
            }
            glow.alpha = GLOW_ALPHA;
        }
        for star in layout.stars.iter().filter(|star| selected(view, star.setting)) {
            self.item(star.node, &[], items)?;
        }
        if let Some(dialog) = dialog {
            let spec = layout.dialog_spec(dialog);
            let overrides = [(self.node(spec.frame)?, spec.centre)];
            self.item(spec.frame, &overrides, items)?;
            for (names, target) in [(spec.cancel, MenuTarget::DialogCancel), (spec.ok, MenuTarget::DialogConfirm)] {
                self.item(names[usize::from(hover == Some(target))], &overrides, items)?;
            }
        }
        // ascending node Y, FIFO within equal Y: the listing order is the tie-break, which is what a stable sort
        // gives, without its buffer
        items.sort_unstable_by(|a, b| a.world[13].total_cmp(&b.world[13]).then_with(|| a.sequence.cmp(&b.sequence)));

        // 1 model unit = `scale` pixels; model Y becomes depth so every draw stays nearer than the game scene.
        let view_matrix: Mat4 = [
            scale,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            NODE_DEPTH_STEP,
            0.0,
            0.0,
            -scale,
            0.0,
            0.0,
            view.offset_x,
            0.0,
            -VIEW_DEPTH,
            1.0,
        ];
        let p22 = 1.0 / (ORTHO_NEAR - ORTHO_FAR);
        let projection: Mat4 = [
            2.0 / width as f32,
            0.0,
            0.0,
            0.0,
            0.0,
            2.0 / height as f32,
            0.0,
            0.0,
            0.0,
            0.0,
            p22,
            0.0,
            0.0,
            0.0,
            ORTHO_NEAR * p22,
            1.0,
        ];
        let mut draw_buffer = self.pools.draws.checkout();
        let draws = draw_buffer.make_mut();
        for item in items.iter() {
            let first = draws.len();
            push_mesh_draws(
                catalog,
                self.assets,
                self.asset,
                item.mesh,
                item.name,
                item.world,
                &view_matrix,
                &projection,
                None,
                &[],
                false,
                draws,
            )?;
            if item.alpha != 1.0 {
                for draw in &mut draws[first..] {
                    draw.material_rgba[3] *= item.alpha;
                }
            }
        }
        // Flat shading: zero light, ambient 1, light colour 1 leave `texture * material colour` (`vs_overlay_static`).
        for draw in draws.iter_mut() {
            draw.object_light_position = [0.0; 4];
            draw.ambient = [1.0; 4];
        }
        let light = PreparedLight {
            sequence: 0,
            source_transform_name: "",
            rgba: [1.0; 4],
            world_position: [0.0; 4],
            view_position: [0.0; 4],
        };
        let mut light_buffer = self.pools.lights.checkout();
        light_buffer.make_mut().extend([light, light]);
        let pv = math::multiply(&view_matrix, &projection);
        let revision = self.revision;
        self.revision = revision.checked_add(1).ok_or(SceneError::Exhausted("prepared scene revision"))?;
        // The menu has no skins and no cloths: their vectors are empty ones, kept all the same so that they are not new
        // ones every time.
        let palette_rows = self.pools.palette_rows.checkout();
        let cloths = self.pools.cloths.checkout();
        Ok(PreparedScene {
            card: None,
            phase: "menu",
            producer_id: self.producer_id,
            revision,
            camera: CameraMatrices { projection, view: view_matrix },
            projection_rows: shader_rows(&projection),
            pv_rows: shader_rows(&pv),
            draws: self.pools.draws.finish(draw_buffer),
            palette_rows: self.pools.palette_rows.finish(palette_rows),
            clear_rgba: [0.0; 4],
            clear_depth: 1.0,
            ambient: [1.0; 4],
            lights: self.pools.lights.finish(light_buffer),
            mod_lights: Default::default(),
            screen: None,
            shader_seconds: 0.0,
            fade: None,
            cloth: None,
            cloths: self.pools.cloths.finish(cloths),
            overlay: Some(OverlayCamera { pv_rows: shader_rows(&pv), projection_rows: shader_rows(&projection) }),
            ui: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets(catalog: &Catalog<'_>) -> SceneAssets {
        SceneAssets::resolve(&crate::scene::test_store(), catalog, catalog.menu_models()).unwrap()
    }

    fn view(catalog: &Catalog<'_>) -> MenuView {
        MenuView {
            viewport: (640, 480),
            resolution: 0,
            shape: 1,
            fix: false,
            topmost: false,
            camera: true,
            hirahira: true,
            sound: false,
            balance: 7940,
            progress: 16.67,
            hover: None,
            keyboard_focus: false,
            dialog: None,
            scale: source_scale(catalog, (640, 480)),
            offset_x: 0.0,
        }
    }

    fn money(layout: &Layout<'_>, balance: u32) -> Vec<Glyph> {
        let mut glyphs = Vec::new();
        money_glyphs_into(layout, balance, &mut glyphs);
        glyphs
    }

    fn percent(progress: f32) -> Result<Vec<Glyph>, SceneError> {
        let mut glyphs = Vec::new();
        percent_glyphs_into(progress, &mut glyphs)?;
        Ok(glyphs)
    }

    /// Ink centres of `7,940` with the yen sign and `16.67 %` measured on `after-menu.png` (640x480), columns of the
    /// red ink runs.
    #[test]
    fn number_layout_matches_the_screenshot_ink() {
        let catalog = crate::scene::test_catalog();
        let layout = catalog.menu_layout();
        let money_ink = [(349.0, 357.0), (362.0, 362.0), (367.0, 375.0), (378.0, 387.0), (391.0, 400.0)];
        let percent_ink = [(351.0, 354.0), (360.0, 369.0), (373.0, 374.0), (378.0, 387.0), (391.0, 399.0)];
        let centres = |glyphs: Vec<Glyph>, right: f32| {
            let mut laid: Vec<_> = layout_glyphs(layout, &glyphs, right).collect();
            laid.reverse();
            laid.into_iter().map(|(_, centre)| 320.0 + centre).collect::<Vec<_>>()
        };
        for (measured, laid) in [
            (money_ink, centres(money(layout, 7940), layout.money_right[0])),
            (percent_ink, centres(percent(16.67).unwrap(), layout.percent_right[0])),
        ] {
            assert_eq!(laid.len(), measured.len());
            for ((low, high), predicted) in measured.into_iter().zip(laid) {
                assert!((predicted - (low + high) * 0.5).abs() <= 2.0, "{predicted} vs ink {low}..{high}");
            }
        }
        assert_eq!(money(layout, 0), [Glyph::Digit(0)]);
        assert_eq!(money(layout, u32::MAX).len(), 11);
    }

    /// The glyph text is the `%.2f` of the double, whatever its size (last digit first): the buffer holds the largest
    /// float, and what is not a number is refused.
    #[test]
    fn percent_glyphs_are_the_characters_of_the_formatted_double() {
        use Glyph::{Digit, Point};
        assert_eq!(percent(16.67).unwrap(), [Digit(7), Digit(6), Point, Digit(6), Digit(1)]);
        assert_eq!(percent(100.0).unwrap(), [Digit(0), Digit(0), Point, Digit(0), Digit(0), Digit(1)]);
        assert_eq!(percent(0.0).unwrap(), [Digit(0), Digit(0), Point, Digit(0)]);
        // The sign is not a glyph.
        assert_eq!(percent(-0.004).unwrap(), [Digit(0), Digit(0), Point, Digit(0)]);
        // 39 integer digits of `f32::MAX`, the point and two decimals.
        assert_eq!(percent(f32::MAX).unwrap().len(), 42);
        assert_eq!(percent(f32::MIN).unwrap().len(), 42);
        assert!(percent(f32::NAN).is_err());
        assert!(percent(f32::INFINITY).is_err());
    }

    #[test]
    fn glyph_nodes_are_the_names_the_format_gave() {
        let catalog = crate::scene::test_catalog();
        let layout = catalog.menu_layout();
        for digit in 0..10 {
            assert_eq!(Glyph::Digit(digit).node_name(layout).unwrap(), format!("n{digit}"));
        }
        assert!(Glyph::Digit(10).node_name(layout).is_err());
        assert_eq!(Glyph::Point.node_name(layout).unwrap(), "nConma");
        assert_eq!(Glyph::Comma.node_name(layout).unwrap(), "nKanma");
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn hit_geometry_matches_the_model_quads() {
        let catalog = crate::scene::test_catalog();
        let layout = catalog.menu_layout();
        let assets = assets(&catalog);
        let scene = MenuScene::new(&catalog, &assets).unwrap();
        let model = scene.model();
        let bounds = |name: &str| {
            let node = scene.node(name).unwrap();
            let scalars = match model.nodes[node].reference {
                NodeReference::Transform(index) => model.transforms[index].scalars,
                NodeReference::Mesh(_) => unreachable!(),
            };
            let mesh = model.nodes[node]
                .children
                .iter()
                .find_map(|&child| match model.nodes[child].reference {
                    NodeReference::Mesh(mesh) => Some(mesh),
                    NodeReference::Transform(_) => None,
                })
                .unwrap();
            let geometry = &model.geometries[model.meshes[mesh].submeshes[0].geometry_index];
            let bytes = &geometry.vertex_bytes;
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for vertex in bytes.as_chunks::<32>().0 {
                let [x, z] = [0, 8].map(|at| f32::from_le_bytes(vertex[at..at + 4].try_into().unwrap()));
                low = [low[0].min(x), low[1].min(z)];
                high = [high[0].max(x), high[1].max(z)];
            }
            ([scalars[0], scalars[2]], low, high)
        };
        let contained = |name: &str, centre: [f32; 2], half: [f32; 2]| {
            let (node, low, high) = bounds(name);
            assert_eq!(node, centre, "{name} node translation");
            assert!(
                low[0] <= -half[0] && low[1] <= -half[1] && high[0] >= half[0] && high[1] >= half[1],
                "{name} quad {low:?}..{high:?} must contain its hit rectangle"
            );
        };
        for star in &layout.stars {
            contained(star.node, star.centre, layout.star_half);
        }
        for button in &layout.buttons {
            contained(button.normal, button.centre, layout.button_half);
            contained(button.over, button.centre, layout.button_half);
        }
        for spec in &layout.dialogs {
            for (names, offset) in [(spec.cancel, layout.dialog_cancel), (spec.ok, layout.dialog_ok)] {
                for name in names {
                    contained(name, offset, layout.dialog_button_half);
                }
            }
        }
        // the viewport mapping and the hit test agree on a button centre
        let s = source_scale(&catalog, (640, 480));
        assert_eq!(menu_hit(&catalog, (640, 480), s, None, 328, 376), Some(MenuTarget::Quit));
        assert_eq!(
            menu_hit(&catalog, (640, 480), s, None, 272, 376),
            None,
            "the gap between initialize and quit is no target"
        );
        assert_eq!(
            menu_hit(&catalog, (640, 480), s, Some(MenuDialog::Quit), 455, 240 + 69),
            Some(MenuTarget::DialogCancel)
        );
        assert_eq!(
            menu_hit(&catalog, (1280, 960), source_scale(&catalog, (1280, 960)), None, 2 * 314, 2 * 131),
            Some(MenuTarget::Setting(MenuSetting::Resolution(2)))
        );
        // explicit scale 1.0 on a 600x480 viewport centres quit at (300 + 8, 240 + 136)
        assert_eq!(menu_hit(&catalog, (600, 480), 1.0, None, 308, 376), Some(MenuTarget::Quit));
        assert_eq!(menu_hit(&catalog, (600, 480), 1.0, None, 308 + 56, 376), None);
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn prepare_places_the_panel_in_viewport_pixels() {
        let catalog = crate::scene::test_catalog();
        let assets = assets(&catalog);
        let mut scene = MenuScene::new(&catalog, &assets).unwrap();
        let mut stamp = |view: &MenuView| {
            let prepared = scene.prepare(view).unwrap();
            (prepared.producer_id, prepared.revision)
        };
        let first = stamp(&view(&catalog));
        assert_eq!(stamp(&view(&catalog)), first, "an unchanged view reuses the prepared scene");
        let hovered = MenuView { hover: Some(MenuTarget::Quit), ..view(&catalog) };
        assert_eq!(stamp(&hovered), (first.0, first.1 + 1), "a changed view prepares a new revision");
        let prepared = scene.prepare(&view(&catalog)).unwrap();
        let pixel = |name: &str| {
            let draw = prepared.draws.iter().find(|draw| draw.source_transform_name == name).unwrap();
            let matrix =
                math::multiply(&math::multiply(&draw.world, &prepared.camera.view), &prepared.camera.projection);
            let [x, y, _, w] = math::transform_point4([0.0, 0.0, 0.0], &matrix);
            ((x / w + 1.0) * 320.0, (1.0 - y / w) * 240.0)
        };
        // after-menu.png: quit button centre (328, 376), the selected small resolution star (WindowConfig 0) at (359, 131)
        let near = |name: &str, expected: (f32, f32)| {
            let (x, y) = pixel(name);
            assert!((x - expected.0).abs() < 0.01 && (y - expected.1).abs() < 0.01, "{name} at ({x}, {y})");
        };
        near("quit0", (328.0, 376.0));
        near("star2", (358.661_25, 130.691_54));
        let stars = ["star2", "star4", "star6", "star8", "star11", "star13", "star14"];
        for star in stars {
            assert!(prepared.draws.iter().any(|draw| draw.source_transform_name == star), "{star}");
        }
        assert_eq!(prepared.draws.iter().filter(|draw| draw.source_transform_name.starts_with("star")).count(), 7);
        let ys: Vec<f32> = prepared.draws.iter().map(|draw| draw.world[13]).collect();
        assert!(ys.windows(2).all(|pair| pair[0] <= pair[1]), "draw order must ascend in node Y");
        assert!(prepared.draws.len() <= 47, "draws must fit the renderer's per-submesh uniform capacity");
    }
}
