//! TV shop overlay. The overlay draws the `TSU_HANTV`,
//! `TVANIMATETEXTURE` and `MONEYDIAL` pose under the TV root, plus the candidate display of
//! `00426090`, with its own orthographic camera (100 HGM units per client pixel) after the room.
use super::*;
use crate::pose::{TEXTURE_CHANNEL_COMPONENTS, TEXTURE_CHANNEL_FIRST_COMPONENT};
use std::sync::LazyLock;

/// Shop models attached to the autonomous scene (catalog `model/model01.bin`).
pub const SHOP_MODELS: &[&str] = &["TSU_HANTV", "TVANIMATETEXTURE", "MONEYDIAL"];
pub(super) const TV_GROUP: &str = "tsu_hanTV";
pub(super) const ENDING_GROUP: &str = "tsu_hanTVEnding";
pub(super) const ANIMATE_GROUP: &str = "TVAnimateTexture";

/// Clip groups of the TV shop (`anims/<group>.glb`).
pub struct ShopClips {
    /// Group `tsu_hanTV` (source member `TSU_HANTV`): the normal offer pose.
    pub tv: ClipGroup,
    /// Group `tsu_hanTVEnding` (member `TSU_HANTVENDING`): the pose of the open frame at `t = 0`.
    pub ending: ClipGroup,
    /// Group `TVAnimateTexture` (member `TVANIMATETEXTURE`): the sale-board UV channels.
    pub animate: ClipGroup,
    /// Group `endRoll` (member `ENDROLL` of `animation/animation03.bin`): the ending credits clip
    /// (`ending_overlay`). Used only when the `ENDROLL` model is attached.
    pub roll: ClipGroup,
    /// Item handle clips (`ITEM_HANDLE_GROUPS`): the model name and its handle group.
    pub items: Vec<(&'static str, ClipGroup)>,
}

impl ShopClips {
    /// Loads the shop, ending and item clip groups from `store`.
    pub fn load(store: &ContentStore) -> Result<Self, SceneError> {
        let load = |group: &str| store.load_anim(group).map_err(|error| SceneError(format!("clip {group}: {error}")));
        Ok(Self {
            tv: load(TV_GROUP)?,
            ending: load(ENDING_GROUP)?,
            animate: load(ANIMATE_GROUP)?,
            roll: load(ending_overlay::ROLL_GROUP)?,
            items: ITEM_HANDLE_GROUPS
                .iter()
                .map(|&(model, group)| Ok((model, load(group)?)))
                .collect::<Result<Vec<_>, SceneError>>()?,
        })
    }
}

/// What the candidate display shows for the current candidate (`00426090`).
#[derive(Clone, Debug, PartialEq)]
pub enum CandidateDisplay {
    /// Card plate only (no 3D item): the item plate and the sale board.
    Card,
    /// Accessory receiver's constructor-backed OSAKA group, placed by the item bounds law.
    Accessory(&'static str),
    /// Clothing: the `clothSpriteImage` plane shows this `CLOTHR_*` texture (no 3D item).
    Clothing(String),
    /// A `004e550c` item receiver (`ITEM_MODELS`): its model (name) under the `*Handling` group, placed by the
    /// derived item law (`00426090`); the item clip is not yet played.
    Item(&'static str),
}

/// Shop presentation state for one engine pass, derived from the simulation's `ShopView`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopOverlay {
    /// Client viewport in pixels; the overlay camera is `(w*100) x (h*100)`.
    pub viewport: (u32, u32),
    /// TV root node translation (`[S+64]+0x5c`, `+0x74`) of this draw: the open writer's value on the open frame,
    /// the live root once the first shop pass has run (`openosaka_sim::shop::ShopRoots::tv`).
    pub tv_root: [f32; 2],
    /// Root word read by the balloon vertex stores (`00425b2d`/`00425b42`) of the latest shop call: the open
    /// writer's value in the first call (before the clip setter changes the root), the live root afterwards
    /// (`openosaka_sim::shop::ShopRoots::balloon`).
    pub balloon_root: [f32; 2],
    /// Candidate card texture (catalog `TV_ITEM…`) on `itemNamePlate`.
    pub card: Option<&'static str>,
    /// Ending receiver (`v0c`): keep `tsu_hanTVEnding` active for this offer.
    pub ending_offer: bool,
    /// Candidate display for this pass.
    pub display: CandidateDisplay,
    /// Returned rotation positions from the eight `(value, rate)` controllers, index 0 = whole amount.
    pub dial_positions: [f32; DIAL_WHEELS],
    /// Active updates since the shop opened; `0` is the open frame.
    pub updates: u32,
    /// Item spin angle (`0.01` per update) retained from callback one of the engine pass.
    pub spin: f32,
    /// Selected TV clip time retained from callback one of the engine pass.
    pub tv_query: f32,
    /// `TVAnimateTexture` clip time: integer part of the cursor (not lagged).
    pub animate_query: f32,
}

/// `00466780` projects the fixed `(0,75,-145)` anchor to client pixels; `0045bcb0` truncates them, then
/// `004267e0/00426820` convert them to vertex 2 in TV-root space (`root` is the balloon root word pair).
pub(super) fn balloon_tip(viewport: (u32, u32), root: [f32; 2], view_projection: &Mat4) -> [f32; 2] {
    let clip = math::transform_point4(BALLOON_ANCHOR, view_projection);
    let px = ((clip[0] / clip[3] + 1.0) * viewport.0 as f32 * 0.5).trunc();
    let py = ((1.0 - clip[1] / clip[3]) * viewport.1 as f32 * 0.5).trunc();
    [
        (px - (viewport.0 / 2) as f32) * UNITS_PER_PIXEL - root[0],
        ((viewport.1 / 2) as f32 - py) * UNITS_PER_PIXEL - root[1],
    ]
}

impl ShopOverlay {
    /// Balloon vertex 2 XY in TV-root space for the main camera's `view_projection`, from this overlay's viewport and balloon root.
    pub fn projected_balloon_tip(&self, view_projection: &Mat4) -> [f32; 2] {
        balloon_tip(self.viewport, self.balloon_root, view_projection)
    }
}

/// Overlay constants captured on every overlay draw (`vs_c74_c84`). Their source in
/// the shop or room lighting state is UNKNOWN, so they are held as measured values
/// (identical at noon and at the late clock).
const AMBIENT: [f32; 4] = [0.35, 0.35, 0.35, 2.0];
const DIFFUSE: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// World light direction, `c84.xyz`; `c82` is derived per draw from it (see `object_light`).
const LIGHT_DIRECTION: [f32; 3] = [0.5, 0.707_106_65, 0.500_000_2];
/// Fixed point the speech balloon's tip is projected from, in world units (`00466780`).
const BALLOON_ANCHOR: Vec3 = [0.0, 75.0, -145.0];
/// Material type code of the overlay's skinned parts (the Skin3 family).
const OVERLAY_SKIN_TYPE: u32 = 3;
/// Money dial wheels: one per digit position of `ShopOverlay::dial_positions`.
const DIAL_WHEELS: usize = 8;
/// `100` HGM units per client pixel (`004267e0`/`00426820` scale; the overlay camera size follows it).
const UNITS_PER_PIXEL: f32 = 100.0;
const VIEW_DEPTH: f32 = -50_000.0;
const ORTHO_NEAR: f32 = 100.0;
const ORTHO_FAR: f32 = 100_000.0;
/// Wheel `k` origin relative to the TV root: `(-14500 - 1500 k, -4000, 0)`.
const WHEEL_ORIGIN: [f32; 2] = [-14_500.0, -4_000.0];
const WHEEL_SPACING: f32 = 1_500.0;
/// `00425f10` multiplies the returned digit position by `4e5648` (`0.6283185f` radians).
const RADIANS_PER_DIGIT: f32 = f32::from_bits(0x3f20_d97b);
/// `00426090` item transform: `T(-c) * S * Rz(tilt) * Ry(spin) * T(p)`, with
/// `S = 7000 / w` (`w` the bounds half-extent), `c` the bounds centre and `p = (root.x - 11300, root.y + 14000,
/// 10000)`. The tilt is the f32 `0x3f060a8b` (pi/6). Verified against greenCap, lightSaber and door rows.
const ITEM_NUMERATOR: f32 = 7000.0;
const ITEM_TILT: f32 = f32::from_bits(0x3f06_0a8b);
const ITEM_ORIGIN: [f32; 2] = [-11_300.0, 14_000.0];
const ITEM_DEPTH: f32 = 10_000.0;
/// Scene nodes whose draws need an explicit depth or texture choice.
const ITEM_PLATE_NODE: &str = "itemNamePlateShape";
const MONEY_BOX_NODE: &str = "money_boxShape";
const CLOTH_SPRITE_NODE: &str = "clothSpriteImageShape";
const CLOTH_SHADOW_NODE: &str = "clothShadowShape1";
/// Parts absent from every captured frame of the non-clothing candidates (`ArrowShape`).
const ALWAYS_HIDDEN_NODES: [&str; 1] = ["ArrowShape"];
const IDENTITY_UV: [[f32; 4]; 2] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];

/// The evidenced item-pose clip: LIGHTSABER's captured `ha` scale is 0.154287 at the first hold.
/// BODYBLADE selects its receiver's secondary skinned group and keeps the source bone rest pose;
/// no visibility clip or blade-variant selector is involved.
/// `(model, clip group)`; the group is the source member `OSAKALIGHTSABERHANDLE00` of `animation00.bin`.
pub const ITEM_HANDLE_GROUPS: &[(&str, &str)] = &[("LIGHTSABER", "osakaLightSaberHandle00")];

/// Registry key to the `TV_ITEM` card texture the constructor pairs with it
/// (79 static pairs; uppercase catalog names).
pub(super) const CANDIDATE_TV_ITEMS: &[(&str, &str)] = &[
    ("clothBlue", "TV_ITEM57_BLUECLOTH"),
    ("clothPink2", "TV_ITEM59_ORANGECLOTH"),
    ("clothCheerLeader", "TV_ITEM66_CHEERLEADER"),
    ("clothHatan", "TV_ITEM68_HATAN"),
    ("clothAzmanga", "TV_ITEM69_AZMANGA"),
    ("clothYamayuri", "TV_ITEM67_LILIAN"),
    ("swimNoSholder2", "TV_ITEM75_SWIMBIKINIA"),
    ("swimNoSholder1", "TV_ITEM74_SWIMONPIECEA"),
    ("leotard", "TV_ITEM73_LEOTARD"),
    ("clothTrainingA", "TV_ITEM76_TRAININGA"),
    ("clothTrainingB", "TV_ITEM77_TRAININGB"),
    ("swim", "TV_ITEM79_SWIMSCHOOL"),
    ("swimSholder1", "TV_ITEM80_EXCERSISE"),
    ("swimSholder2", "TV_ITEM78_SWIMBIKINIB"),
    ("etona", "TV_ITEM71_ETONADRESS"),
    ("chuchu", "TV_ITEM72_CHUCHU"),
    ("momo", "TV_ITEM70_MOMODRESS"),
    ("jazi", "TV_ITEM64_JAZIRED"),
    ("jaziYellow", "TV_ITEM65_JAZIYELLOW"),
    ("pajamaOrange", "TV_ITEM63_PAJAMAORANGE"),
    ("mugiwaraCap", "TV_ITEM10_CAPMUGIWARA"),
    ("nurseCap", "TV_ITEM11_CAPNURSE"),
    ("maidCap", "TV_ITEM12_CAPMAID"),
    ("chiyoCap", "TV_ITEM37_CAPCHIYOPAPA"),
    ("shampooCap", "TV_ITEM22_SHAMPOOHAT"),
    ("nenekoCap", "TV_ITEM40_CAPNENEKO"),
    ("helmetCap", "TV_ITEM44_CAPHELMET"),
    ("alianCap", "TV_ITEM41_CAPALIAN"),
    ("osageCap", "TV_ITEM43_OSAGESPIN"),
    ("summerCap", "TV_ITEM42_CAPSUMMER"),
    ("aoringoCap", "TV_ITEM58_CAPAORINGO"),
    ("greenCap", "TV_ITEM60_CAPGREENBERET"),
    ("kurobuchiMegane", "TV_ITEM13_KUROBUCHI"),
    ("starMegane", "TV_ITEM23_GLASSSTAR"),
    ("nekoMimi", "TV_ITEM14_MIMINEKO"),
    ("kumaMimi", "TV_ITEM15_MIMIKUMA"),
    ("usaMimi", "TV_ITEM16_MIMIUSA"),
    ("asukaMimi", "TV_ITEM17_MIMIASUKA"),
    ("multiMimi", "TV_ITEM24_MULTISENSOR"),
    ("chiyoMimi", "TV_ITEM30_OSAGECHIYO"),
    ("saruMimi", "TV_ITEM38_MIMISARU"),
    ("nekoShippo", "TV_ITEM18_TAILNEKO"),
    ("saruShippo", "TV_ITEM39_SIPPOSARU"),
    ("haibane", "TV_ITEM26_ANGELWING"),
    ("haibaneRing", "TV_ITEM25_ANGELRING"),
    ("antenaCap", "TV_ITEM86_CAPANTENA"),
    ("reiMimi", "TV_ITEM88_MIMIAYANAMI"),
    ("witchCap", "TV_ITEM87_CAPWITCH"),
    ("akazukinCap", "TV_ITEM85_CAPAKAZUKIN"),
    ("henshinBelt", "TV_ITEM81_HENSHINBELT"),
    ("ribbonDeFronCap", "TV_ITEM92_RIBBONDEFRON"),
    ("momoMimi", "TV_ITEM89_CAPMOMO"),
    ("kosmosCap", "TV_ITEM90_CAPKOSMOS"),
    ("kitarouCap", "TV_ITEM20_KITAROU"),
    ("etonaOsage", "TV_ITEM91_ETONAOSAGE"),
    ("etonaWing", "TV_ITEM82_ETONAWING"),
    ("etonaKubiwa", "TV_ITEM84_ETONAKUBIWA"),
    ("etonaBraceletR", "TV_ITEM83_ETONABRACELET"),
    ("etonaBraceletL", "TV_ITEM95_ETONABRACELET2"),
    ("kotatsu", "TV_ITEM01_KOTATSU"),
    ("bodyBlade", "TV_ITEM02_BODYBLADE"),
    ("domohornWinkle", "TV_ITEM03_DOMOHO"),
    ("punchingBag", "TV_ITEM04_PUNCHINGBAG"),
    ("bodyVac", "TV_ITEM05_HOUKYOU"),
    ("lightSaber", "TV_ITEM07_LIGHTSAVER"),
    ("papaMakura", "TV_ITEM06_SUTEKIMAKURA"),
    ("segway", "TV_ITEM08_GINGER"),
    ("bodyVibrator", "TV_ITEM19_BURUBURU"),
    ("teleporter", "TV_ITEM27_TELEPORTER"),
    ("conga", "TV_ITEM33_CONGA"),
    ("houchou", "TV_ITEM28_HOUCHOU"),
    ("otama", "TV_ITEM35_OTAMA"),
    ("flypanB", "TV_ITEM29_FLYPANB"),
    ("reizouko", "TV_ITEM46_REIZOUKO"),
    ("senpuki", "TV_ITEM47_SENPUKI"),
    ("milk", "TV_ITEM53_MILK"),
    ("iceCream", "TV_ITEM51_ICECREAM"),
    ("furin", "TV_ITEM45_FURIN"),
    ("diabolos", "TV_ITEM93_DIABOLOS"),
];

/// Card texture for a candidate registry key, if the constructor pairs one.
pub fn tv_item_texture(key: &str) -> Option<&'static str> {
    CANDIDATE_TV_ITEMS.iter().find(|(candidate, _)| *candidate == key).map(|(_, texture)| *texture)
}

/// Clothing receivers (registry flag `v08`, class 004e54c8) and the `clothR_*` sprite their constructor
/// passes. Decoded from the literal strings pushed before each constructor call (the `clothR_` literal
/// two positions before the key literal); the sprite is per receiver, not derived from the card name.
/// Uppercase catalog names; the loader drops names absent from the catalog.
pub const CLOTHING_SPRITES: &[(&str, &str)] = &[
    ("clothDefault", "CLOTHR_SWIMSCHOOL"),
    ("clothPink", "CLOTHR_CLOTHPINK"),
    ("clothBlue", "CLOTHR_CLOTHBLUE"),
    ("clothPink2", "CLOTHR_CLOTHORANGE"),
    ("clothCheerLeader", "CLOTHR_CHEERLEADER"),
    ("clothHatan", "CLOTHR_HATAN"),
    ("clothAzmanga", "CLOTHR_AZMANGA"),
    ("clothYamayuri", "CLOTHR_YAMAYURI"),
    ("swimNoSholder2", "CLOTHR_SWIMBIKINIA"),
    ("swimNoSholder1", "CLOTHR_SWIMWANPIA"),
    ("leotard", "CLOTHR_LEOTARD"),
    ("clothTrainingA", "CLOTHR_TRAININGA"),
    ("clothTrainingB", "CLOTHR_TRAININGB"),
    ("swim", "CLOTHR_SWIMSCHOOL"),
    ("swimSholder1", "CLOTHR_EXERSISE"),
    ("swimSholder2", "CLOTHR_SWIMBIKINIB"),
    ("etona", "CLOTHR_ETONADRESS"),
    ("chuchu", "CLOTHR_CHUCHU"),
    ("momo", "CLOTHR_MOMO"),
    ("jazi", "CLOTHR_JAZIRED"),
    ("jaziYellow", "CLOTHR_JAJIYELLOW"),
    ("pajamaOrange", "CLOTHR_PAJAMAORANGE"),
];

/// Clothing sprite for a clothing receiver key, if its constructor passes one.
pub(super) fn clothing_sprite(key: &str) -> Option<&'static str> {
    CLOTHING_SPRITES.iter().find(|(candidate, _)| *candidate == key).map(|(_, sprite)| *sprite)
}

/// Candidate display kind for a registry key (`00426090`): the caller supplies the constructor-backed
/// `ACCESSORY_NODES` OSAKA group for `004e5440` accessories; clothing uses its `clothR_*` sprite, and
/// `004e550c` item receivers use their `ITEM_MODELS` model under `*Handling`.
pub fn candidate_display(key: &str, clothing: bool, accessory_node: Option<&'static str>) -> CandidateDisplay {
    if clothing {
        clothing_sprite(key).map_or(CandidateDisplay::Card, |sprite| CandidateDisplay::Clothing(sprite.to_string()))
    } else if let Some(node) = accessory_node {
        CandidateDisplay::Accessory(node)
    } else if let Some(&(_, model, _)) = super::ITEM_MODELS.iter().find(|(item, _, _)| *item == key) {
        CandidateDisplay::Item(model)
    } else {
        CandidateDisplay::Card
    }
}

/// Loads every shop texture: the candidate cards and the clothing sprites that exist in the content.
pub(super) fn load_shop_textures(textures: &mut TextureLoader<'_, '_>) -> Result<(), SceneError> {
    for &(_, card) in CANDIDATE_TV_ITEMS {
        textures.load(card)?;
    }
    for &(_, sprite) in CLOTHING_SPRITES {
        textures.load_present(sprite)?;
    }
    Ok(())
}

/// Overlay camera rows: `c4..c7` = `V*P` and `c8..c11` = `P` (row-vector memory layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayCamera {
    /// View-times-projection rows (`c4..c7`).
    pub pv_rows: [[f32; 4]; 4],
    /// Projection rows (`c8..c11`).
    pub projection_rows: [[f32; 4]; 4],
}

/// Shop state of the overlay models attached to a scene.
pub(super) struct ShopScene<'source> {
    tv_asset: usize,
    animate_asset: usize,
    dial_asset: usize,
    osaka_asset: usize,
    tv: CachedClip<'source>,
    ending: CachedClip<'source>,
    animate: CachedClip<'source>,
    items: Vec<(&'static str, &'source str, CachedClip<'source>)>,
    overlay: Option<ShopOverlay>,
}

/// Overlay draws, camera and light for one engine pass.
pub(super) struct ShopFrame<'source> {
    pub draws: Vec<PreparedDraw<'source, 'source>>,
    pub palette_rows: Vec<[[f32; 4]; 3]>,
    pub camera: OverlayCamera,
    pub light: PreparedLight<'source>,
    pub skin_light: Option<PreparedLight<'source>>,
    /// The UI viewport and shop stage the draws were prepared for.
    pub viewport: (u32, u32),
    pub ui: UiKind,
}

/// One scene node that references a mesh: scene index, scene name, mesh index.
type MeshNode<'source> = (usize, &'source str, usize);

impl<'source> ShopScene<'source> {
    pub(super) fn new(
        assets: &SceneAssets,
        pose: &PoseState<'source>,
        clips: &'source ShopClips,
    ) -> Result<Self, SceneError> {
        let asset = |name: &str| {
            assets
                .assets
                .iter()
                .position(|asset| asset.name == name)
                .ok_or_else(|| SceneError(format!("shop overlay requires model {name}")))
        };
        let tv_asset = asset("TSU_HANTV")?;
        let animate_asset = asset("TVANIMATETEXTURE")?;
        let dial_asset = asset("MONEYDIAL")?;
        let osaka_asset = asset("OSAKA")?;
        let mut items = Vec::with_capacity(clips.items.len());
        for (model, clip) in &clips.items {
            let asset = assets
                .assets
                .iter()
                .position(|asset| asset.name == *model)
                .ok_or_else(|| SceneError(format!("item clip model {model} is not loaded")))?;
            items.push((*model, clip.name.as_str(), CachedClip::new_supported(clip, pose, asset)?));
        }
        Ok(Self {
            tv_asset,
            animate_asset,
            dial_asset,
            osaka_asset,
            tv: CachedClip::new(&clips.tv, pose, tv_asset)?,
            ending: CachedClip::new(&clips.ending, pose, tv_asset)?,
            animate: CachedClip::new(&clips.animate, pose, animate_asset)?,
            items,
            overlay: None,
        })
    }
}

pub(super) fn mesh_nodes(assets: &SceneAssets, asset: usize) -> Vec<MeshNode<'_>> {
    assets.assets[asset]
        .model
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| match node.reference {
            NodeReference::Mesh(mesh) => Some((index, node.name.as_str(), mesh)),
            NodeReference::Transform(_) => None,
        })
        .collect()
}

/// `D3DXMatrixOrthoRH(w*100, h*100, 100, 100000)`: P22 = 1/(zn-zf), P32 = zn/(zn-zf), P33 = 1.
pub(super) fn overlay_projection(viewport: (u32, u32)) -> Mat4 {
    let width = viewport.0 as f32 * UNITS_PER_PIXEL;
    let height = viewport.1 as f32 * UNITS_PER_PIXEL;
    let p22 = 1.0 / (ORTHO_NEAR - ORTHO_FAR);
    let p32 = ORTHO_NEAR / (ORTHO_NEAR - ORTHO_FAR);
    [2.0 / width, 0.0, 0.0, 0.0, 0.0, 2.0 / height, 0.0, 0.0, 0.0, 0.0, p22, 0.0, 0.0, 0.0, p32, 1.0]
}

pub(super) fn overlay_view() -> Mat4 {
    let mut view = math::identity();
    view[14] = VIEW_DEPTH;
    view
}

fn translation(x: f32, y: f32, z: f32) -> Mat4 {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

pub(super) fn overlay_light() -> PreparedLight<'static> {
    let [x, y, z] = LIGHT_DIRECTION;
    PreparedLight {
        sequence: 0,
        source_transform_name: "",
        rgba: DIFFUSE,
        world_position: [x, y, z, 0.0],
        view_position: [x * 0.5, y * 0.5, z * 0.5, 0.5],
    }
}

/// `c82`: the world light direction in object space, normalised, halved, with bias `0.5` in w.
pub(super) fn object_light(world: &Mat4) -> Result<[f32; 4], SceneError> {
    let inverse = math::inverse(world)?;
    let [x, y, z] = LIGHT_DIRECTION;
    let direction: [f32; 3] =
        std::array::from_fn(|column| x * inverse[column] + y * inverse[4 + column] + z * inverse[8 + column]);
    let length = (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]).sqrt();
    Ok([direction[0] / length * 0.5, direction[1] / length * 0.5, direction[2] / length * 0.5, 0.5])
}

/// Wheel `k` transform: rotation about X by the source `4e5648` radians per returned digit position.
fn wheel_transform(tv_root: [f32; 2], k: usize, position: f32) -> Mat4 {
    let theta = RADIANS_PER_DIGIT * position;
    let (sin, cos) = (theta.sin(), theta.cos());
    [
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        cos,
        sin,
        0.0,
        0.0,
        -sin,
        cos,
        0.0,
        tv_root[0] + WHEEL_ORIGIN[0] - WHEEL_SPACING * k as f32,
        tv_root[1] + WHEEL_ORIGIN[1],
        0.0,
        1.0,
    ]
}

/// The item world transform of `00426090` at `spin` (row-vector convention): `T(-c) * S * Rz(tilt) * Ry(spin) *
/// T(p)`, so the rotation rows are `S * Rz * Ry` and the translation is `p - c * (S * Rz * Ry)`. `p` is the
/// item origin `(root.x - 11300, root.y + 14000, 10000)` (`root.z = 0`, CONFIRMED `[root+0x8c]`).
fn item_world(scale: f32, centre: [f32; 3], spin: f32, root: [f32; 2]) -> Mat4 {
    let (tilt_sin, tilt_cos) = ITEM_TILT.sin_cos();
    let (sin, cos) = spin.sin_cos();
    let rows =
        [[tilt_cos * cos, tilt_sin, -tilt_cos * sin], [-tilt_sin * cos, tilt_cos, tilt_sin * sin], [sin, 0.0, cos]];
    let mut matrix = math::identity();
    for (row, values) in rows.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            matrix[row * 4 + column] = value * scale;
        }
    }
    let origin = [root[0] + ITEM_ORIGIN[0], root[1] + ITEM_ORIGIN[1], ITEM_DEPTH];
    for column in 0..3 {
        matrix[12 + column] = origin[column]
            - (centre[0] * matrix[column] + centre[1] * matrix[4 + column] + centre[2] * matrix[8 + column]);
    }
    matrix
}

/// Per-node pose of an item model: the current local matrix of each node (its TRS, which the item clip drives) and
/// whether the node is drawn. The shop shows the candidate whatever the save owns, so a node is drawn when its HGM
/// rest attributes allow it, or when the item clip has enabled it through its `v` controls. The room's
/// element gate (ownership) is not used; BODYBLADE's `bodyBlade_b*` nodes are skin bones, not mesh variants.
fn pose_locals(
    pose: &PoseState<'_>,
    asset: usize,
    model: &ModelAsset,
    group: usize,
) -> Result<Vec<(Mat4, bool)>, SceneError> {
    (0..model.nodes.len())
        .map(|index| {
            let id = pose.node_for_scene_node(asset, index)?;
            let local = match model.nodes[index].reference {
                NodeReference::Transform(_) => math::local_matrix(&pose.local_scalars(id)?),
                _ => math::identity(),
            };
            Ok((local, rest_visible(model, index, group) || pose.render_enabled(id)?))
        })
        .collect()
}

/// HGM rest visibility of a node from the item group down: every transform on its path, up to and including the
/// group, has a nonzero attribute. Ancestors above the group are the room's placement and do not hide the shop item.
fn rest_visible(model: &ModelAsset, index: usize, group: usize) -> bool {
    let mut cursor = Some(index);
    while let Some(current) = cursor {
        let node = &model.nodes[current];
        if let NodeReference::Transform(transform) = node.reference
            && model.transforms[transform].attribute == 0
        {
            return false;
        }
        if current == group {
            break;
        }
        cursor = node.parent;
    }
    true
}

/// Item draw pieces (`00426090`): every drawn mesh under the group node `group` as `(mesh, node name, chain)`, the
/// chain relative to the group and including the group's own TRS, plus the bounds centre `c` and half-extent `w`
/// (`00463740`): the union of per-mesh boxes, each centre taken through its chain and each radius (the geometry
/// bounds radius, HGM `prefix[0]`) scaled by the chain's largest column norm. `None` when no mesh is drawn.
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn item_pieces<'s>(
    asset: &'s Asset,
    group: usize,
    locals: &[(Mat4, bool)],
) -> Result<Option<(Vec<(usize, &'s str, Mat4)>, [f32; 3], f32)>, SceneError> {
    if !locals[group].1 {
        return Ok(None);
    }
    let mut pieces = Vec::new();
    let mut boxes: Vec<([f32; 3], f32)> = Vec::new();
    collect_item(asset, group, locals[group].0, locals, &mut pieces, &mut boxes);
    if boxes.is_empty() {
        return Ok(None);
    }
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for (centre, radius) in &boxes {
        for axis in 0..3 {
            low[axis] = low[axis].min(centre[axis] - radius);
            high[axis] = high[axis].max(centre[axis] + radius);
        }
    }
    let centre: [f32; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
    let half = (0..3).map(|axis| high[axis] - centre[axis]).fold(f32::MIN, f32::max);
    Ok(Some((pieces, centre, half)))
}

fn collect_item<'s>(
    asset: &'s Asset,
    parent: usize,
    parent_chain: Mat4,
    locals: &[(Mat4, bool)],
    pieces: &mut Vec<(usize, &'s str, Mat4)>,
    boxes: &mut Vec<([f32; 3], f32)>,
) {
    let model = &asset.model;
    for (index, node) in model.nodes.iter().enumerate().filter(|(_, node)| node.parent == Some(parent)) {
        let (local, drawn) = locals[index];
        if !drawn {
            continue;
        }
        let chain = math::multiply(&local, &parent_chain);
        match node.reference {
            NodeReference::Mesh(mesh) => {
                for submesh in &model.meshes[mesh].submeshes {
                    let [radius, cx, cy, cz] = asset.geometry_bounds[submesh.geometry_index];
                    let centre = math::transform_position([cx, cy, cz], &chain);
                    boxes.push((centre, radius * max_column_norm(&chain)));
                }
                pieces.push((mesh, node.name.as_str(), chain));
            }
            _ => collect_item(asset, index, chain, locals, pieces, boxes),
        }
    }
}

/// Largest column length of the 3x3 part of a row-vector matrix (the radius scale of `00463740`).
fn max_column_norm(matrix: &Mat4) -> f32 {
    (0..3)
        .map(|column| (matrix[column].powi(2) + matrix[4 + column].powi(2) + matrix[8 + column].powi(2)).sqrt())
        .fold(0.0, f32::max)
}

/// Per-target UV channels (`TVAnimateTexture`): `(texture name, [tu, tv, rw, su, sv])`, the controls
/// at components 15..19. Targets without a channel keep `[0, 0, 0, 1, 1]`.
fn uv_channels<'s>(samples: &[(&'s str, u32, f32)]) -> Vec<(&'s str, [f32; 5])> {
    let mut channels: Vec<(&'s str, [f32; 5])> = Vec::new();
    for &(target, component, value) in samples {
        let Some(index) =
            component.checked_sub(TEXTURE_CHANNEL_FIRST_COMPONENT).filter(|index| *index < TEXTURE_CHANNEL_COMPONENTS)
        else {
            continue;
        };
        let slot = match channels.iter().position(|(name, _)| *name == target) {
            Some(slot) => slot,
            None => {
                channels.push((target, [0.0, 0.0, 0.0, 1.0, 1.0]));
                channels.len() - 1
            }
        };
        channels[slot].1[index as usize] = value;
    }
    channels
}

/// `c91..c92` for a texture: `M = S*R(rw)`, translation `(tu, tv) + c - M*c` about `c = (0.5, 0.5)`.
/// Matches the captured `shopping_table` rotation (cos, sin) and the scroll translations; the scale
/// convention for `su`/`sv` is unverified (all captured values are 1).
fn texture_affine(channels: &[(&str, [f32; 5])], name: Option<&str>) -> [[f32; 4]; 2] {
    let Some(name) = name else { return IDENTITY_UV };
    let Some((_, [tu, tv, rw, su, sv])) = channels.iter().find(|(target, _)| *target == name) else {
        return IDENTITY_UV;
    };
    let (sin, cos) = rw.sin_cos();
    let (m00, m01) = (su * cos, -su * sin);
    let (m10, m11) = (sv * sin, sv * cos);
    let tx = tu + 0.5 - (m00 * 0.5 + m01 * 0.5);
    let ty = tv + 0.5 - (m10 * 0.5 + m11 * 0.5);
    [[m00, m01, 0.0, tx], [m10, m11, 0.0, ty]]
}

/// Texture index and name for a loaded shop texture.
pub(super) fn texture_index<'a>(assets: &'a SceneAssets, name: &str) -> Result<(&'a str, usize), SceneError> {
    assets
        .texture_name_indices
        .get(name)
        .map(|&index| (assets.textures[index].name.as_str(), index))
        .ok_or_else(|| SceneError(format!("shop overlay texture {name} was not preloaded")))
}

/// Texture name and frame id for an overlay material, unless `override_name` replaces it.
fn overlay_texture<'source>(
    assets: &'source SceneAssets,
    asset: usize,
    material_index: usize,
    override_name: Option<&str>,
) -> Result<(Option<&'source str>, usize), SceneError> {
    if let Some(name) = override_name {
        let (name, index) = texture_index(assets, name)?;
        return Ok((Some(name), index));
    }
    match assets.material_texture_resource(asset, material_index)? {
        None => {
            let (_, white) = texture_index(assets, "WHITETEX")?;
            Ok((None, white))
        }
        Some((resource_asset, resource_index)) => {
            let resource = &assets.assets[resource_asset].resources[resource_index];
            let [frame] = resource.frames.as_slice() else {
                return Err(SceneError(format!(
                    "shop overlay texture {} has {} frames; a single frame is required",
                    resource.name,
                    resource.frames.len()
                )));
            };
            Ok((Some(resource.name.as_str()), *frame))
        }
    }
}

/// Immutable constructor/source copy of `TvBalloonGeometry` (`00425062`): one black triangle with
/// constructor vertices `(0,0,-100)`, `(0,2400,-100)`, `(4800,500,-100)` with no HGM source.
/// The live vertex-2 XY snapshot is applied only at upload; material colour is black through `c78`.
static BALLOON: LazyLock<GeneratedModel> = LazyLock::new(|| {
    let mut vertices = Vec::with_capacity(BALLOON_VERTEX_BYTES);
    for position in [[0.0f32, 0.0, -100.0], [0.0, 2400.0, -100.0], [4800.0, 500.0, -100.0]] {
        for value in position {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        vertices.extend_from_slice(&[0u8; UV_BYTES]);
    }
    GeneratedModel::new(
        "TvBalloonShape",
        "TvBalloonGeometry",
        "TvBalloonMaterial",
        [0.0, 0.0, 0.0, 1.0],
        vertices,
        &[0, 1, 2],
    )
});

/// Pushes one HGM mesh's submeshes under `world` (one draw each).
#[expect(
    clippy::too_many_arguments,
    reason = "one draw is described by asset, mesh, transforms, texture and channels; a struct would only move the list"
)]
pub(super) fn push_mesh_draws<'source>(
    assets: &'source SceneAssets,
    asset: usize,
    mesh: usize,
    node_name: &'source str,
    world: Mat4,
    view: &Mat4,
    projection: &Mat4,
    texture: Option<&str>,
    channels: &[(&str, [f32; 5])],
    depth_write: bool,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
) -> Result<(), SceneError> {
    let asset_data = &assets.assets[asset];
    let model = &asset_data.model;
    let mesh_data = &model.meshes[mesh];
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let object_light_position = object_light(&world)?;
    for (submesh_index, submesh) in mesh_data.submeshes.iter().enumerate() {
        let geometry = &model.geometries[submesh.geometry_index];
        let material = &model.materials[submesh.material_index];
        let shader_family = match geometry.stride {
            32 => ShaderFamily::OverlayStatic,
            48 => ShaderFamily::OverlayRoom,
            60 if geometry.mask == 0x0dc3 && material.source_type == OVERLAY_SKIN_TYPE => ShaderFamily::Skin3,
            stride => {
                return Err(SceneError(format!(
                    "{}/{}: shop overlay geometry stride {stride} has no captured shader family",
                    asset_data.name, geometry.name
                )));
            }
        };
        let (primitive_type, primitive_count) = primitive(geometry)?;
        let (texture_resource_name, texture_frame_id) =
            overlay_texture(assets, asset, submesh.material_index, texture)?;
        let uv_rows = texture_affine(channels, texture_resource_name);
        draws.push(PreparedDraw {
            queue_sequence: draws.len() as u64,
            material_sequence: 0,
            context_slot: 0,
            pass: if depth_write { QueuePass::Primary } else { QueuePass::Secondary },
            bucket: 0,
            source_mesh_name: &mesh_data.name,
            source_transform_name: node_name,
            asset_index: asset,
            mesh_index: mesh,
            submesh_index,
            geometry_index: submesh.geometry_index,
            material_index: submesh.material_index,
            mesh: mesh_data,
            submesh,
            geometry,
            material,
            primitive_type,
            first_index: 0,
            index_count: geometry.index_count,
            vertex_count: geometry.vertex_count,
            primitive_count,
            vertex_source: VertexSource::Model,
            cloth_index: None,
            shader_family,
            depth_write,
            texture_resource_name,
            texture_frame: 0,
            texture_frame_id,
            matrix_register_base: shader_family.matrix_register_base(),
            matrix_rows: shader_rows(if shader_family == ShaderFamily::Skin3 { projection } else { &matrix }),
            perspective_projection: false,
            world,
            palette_rows: 0..0,
            material_rgba: material.rgba,
            material_extra: None,
            source_flags: [0; 3],
            ambient: AMBIENT,
            uv_rows,
            light_index: 1,
            object_light_position,
            generated: false,
            balloon_tip: None,
        });
    }
    Ok(())
}

/// The generated balloon draw under `world` (TV-root translation).
fn push_balloon<'source>(
    assets: &'source SceneAssets,
    world: Mat4,
    view: &Mat4,
    projection: &Mat4,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
    tip: Option<[f32; 2]>,
) -> Result<(), SceneError> {
    let model = &*BALLOON;
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let (_, white) = texture_index(assets, "WHITETEX")?;
    draws.push(PreparedDraw {
        queue_sequence: draws.len() as u64,
        material_sequence: 0,
        context_slot: 0,
        pass: QueuePass::Primary,
        bucket: 0,
        source_mesh_name: &model.mesh.name,
        source_transform_name: "TvBalloon",
        asset_index: usize::MAX,
        mesh_index: 0,
        submesh_index: 0,
        geometry_index: 0,
        material_index: 0,
        mesh: &model.mesh,
        submesh: &model.submesh,
        geometry: &model.geometry,
        material: &model.material,
        primitive_type: PRIMITIVE_TRIANGLE_STRIP,
        first_index: 0,
        index_count: model.geometry.index_count,
        vertex_count: 3,
        primitive_count: 1,
        vertex_source: VertexSource::Model,
        cloth_index: None,
        shader_family: ShaderFamily::OverlayFlat,
        depth_write: true,
        texture_resource_name: None,
        texture_frame: 0,
        texture_frame_id: white,
        matrix_register_base: 0,
        matrix_rows: shader_rows(&matrix),
        perspective_projection: false,
        world,
        palette_rows: 0..0,
        material_rgba: model.material.rgba,
        material_extra: None,
        source_flags: [0; 3],
        ambient: AMBIENT,
        uv_rows: IDENTITY_UV,
        light_index: 1,
        object_light_position: object_light(&world)?,
        generated: true,
        balloon_tip: tip,
    });
    Ok(())
}

impl<'source> AutonomousScene<'source> {
    /// Installs the shop presentation for the next pass; `None` hides the overlay (shop closed).
    pub fn set_shop(&mut self, overlay: Option<ShopOverlay>) -> Result<(), SceneError> {
        match (self.shop.as_mut(), overlay) {
            (Some(shop), overlay) => {
                shop.overlay = overlay;
                Ok(())
            }
            (None, None) => Ok(()),
            (None, Some(_)) => Err(SceneError("shop overlay requires the TV models and HGA clips".into())),
        }
    }

    /// The queue retains callback-one transforms, but `00473310` rewrites the balloon VB at each
    /// active callback. Refresh just its consumed vertex bytes from the final callback's live camera.
    pub fn refresh_shop_balloon(
        &mut self,
        presentation: &mut super::PreparedScene<'_, 'source>,
    ) -> Result<(), SceneError> {
        let Some(overlay) = self.shop.as_ref().and_then(|shop| shop.overlay.as_ref()) else { return Ok(()) };
        if overlay.updates == 0 {
            return Ok(());
        }
        let Some(draw) = presentation.draws.iter_mut().find(|draw| draw.source_transform_name == "TvBalloon") else {
            return Ok(());
        };
        self.camera.set()?;
        let camera = self.camera.provider_matrices()?;
        draw.balloon_tip = Some(overlay.projected_balloon_tip(&math::multiply(&camera.view, &camera.projection)));
        // The retained frame re-anchors this tip on a new canvas from the camera and root stage it was taken with.
        if let Some(UiKind::Shop { balloon_live, balloon_camera, .. }) = presentation.ui.as_mut().map(|ui| &mut ui.kind)
        {
            *balloon_live = overlay.updates > 1;
            *balloon_camera = Some(camera);
        }
        Ok(())
    }

    /// Applies the ending clip for ending offers and the opening pose of normal offers; otherwise uses the normal clip.
    /// The sale board runs on its unlagged clock.
    pub(super) fn apply_shop_clips(&mut self) -> Result<(), SceneError> {
        let Some(shop) = self.shop.as_ref() else { return Ok(()) };
        let Some(overlay) = shop.overlay.as_ref() else { return Ok(()) };
        if overlay.ending_offer {
            shop.ending.apply_group(&mut self.pose, ENDING_GROUP, overlay.tv_query)?;
        } else if overlay.updates == 0 {
            shop.ending.apply_group(&mut self.pose, ENDING_GROUP, 0.0)?;
        } else {
            shop.tv.apply_group(&mut self.pose, TV_GROUP, overlay.tv_query)?;
        }
        if let CandidateDisplay::Item(model) = overlay.display {
            // The item's `*HANDLE` clip at its first hold (cursor 0): the captured shop frame is inside the hold
            // (`lightSaberHandling` translation and rotation are zero before frame 170; `ha` scale is 0.154287).
            if let Some((_, group_name, clip)) = shop.items.iter().find(|(name, _, _)| *name == model) {
                clip.apply_supported_group(&mut self.pose, group_name, 0.0)?;
            }
        }
        shop.animate.apply_supported_group(&mut self.pose, ANIMATE_GROUP, overlay.animate_query)
    }

    /// World matrix of a scene node under `root`, or `None` when the node is gated off.
    pub(super) fn node_world(
        &mut self,
        asset: usize,
        scene_index: usize,
        root: &Mat4,
        epoch: u64,
    ) -> Result<Option<Mat4>, SceneError> {
        let node = self.pose.node_for_scene_node(asset, scene_index)?;
        if !self.pose.render_enabled(node)? {
            return Ok(None);
        }
        let global = self.pose.global_at(node, epoch)?;
        Ok(Some(math::multiply(&global, root)))
    }

    /// Overlay draws for this pass, in source order and then sorted by depth as the original does:
    /// ZWrite-on draws by descending world z, then ZWrite-off planes by ascending z (stable).
    pub(super) fn shop_frame(
        &mut self,
        main_light: &PreparedLight<'source>,
    ) -> Result<Option<ShopFrame<'source>>, SceneError> {
        let (tv_asset, animate_asset, dial_asset, osaka_asset, overlay, samples) = {
            let Some(shop) = self.shop.as_ref() else { return Ok(None) };
            let Some(overlay) = shop.overlay.clone() else { return Ok(None) };
            let samples = shop.animate.texture_channels(ANIMATE_GROUP, overlay.animate_query)?;
            (shop.tv_asset, shop.animate_asset, shop.dial_asset, shop.osaka_asset, overlay, samples)
        };
        let channels = uv_channels(&samples);
        let assets = self.assets;
        let epoch = self.epoch;
        let view = overlay_view();
        let projection = overlay_projection(overlay.viewport);
        let camera = OverlayCamera {
            pv_rows: shader_rows(&math::multiply(&view, &projection)),
            projection_rows: shader_rows(&projection),
        };
        let root = overlay.tv_root;
        let root_translation = translation(root[0], root[1], 0.0);
        // The sprite needs its CLOTHR texture; names absent from the catalog are not drawn.
        let clothing = matches!(overlay.display, CandidateDisplay::Clothing(_));
        let sprite = match &overlay.display {
            CandidateDisplay::Clothing(name) => {
                assets.texture_name_indices.get(name.as_str()).map(|&index| assets.textures[index].name.as_str())
            }
            _ => None,
        };
        let mut draws = Vec::new();
        let mut palette_rows = Vec::new();

        // TV frame, mascot and clothing parts in node order (ZWrite-on, except the sale-board-like planes).
        let tv_nodes = mesh_nodes(assets, tv_asset);
        for &(scene_index, name, mesh) in &tv_nodes {
            if name == MONEY_BOX_NODE || ALWAYS_HIDDEN_NODES.contains(&name) {
                continue;
            }
            // CONFIRMED ending800-02 first/u8/u40: the ending receiver omits the
            // normal item plate; leaving its default HGM texture shows a kotatsu card.
            if name == ITEM_PLATE_NODE && overlay.ending_offer {
                continue;
            }
            let (texture, depth_write) = match name {
                ITEM_PLATE_NODE => (overlay.card, false),
                CLOTH_SHADOW_NODE => (None, false),
                CLOTH_SPRITE_NODE => (sprite, true),
                _ => (None, true),
            };
            if name == CLOTH_SPRITE_NODE && sprite.is_none() {
                continue;
            }
            if matches!(name, CLOTH_SPRITE_NODE | CLOTH_SHADOW_NODE) && !clothing {
                continue;
            }
            let Some(world) = self.node_world(tv_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(
                assets,
                tv_asset,
                mesh,
                name,
                world,
                &view,
                &projection,
                texture,
                &channels,
                depth_write,
                &mut draws,
            )?;
        }

        if overlay.updates >= 1
            && let Some(&(dial_index, _, dial_mesh)) = mesh_nodes(assets, dial_asset).first()
        {
            let dial_node = self.pose.node_for_scene_node(dial_asset, dial_index)?;
            let dial_global = self.pose.global_at(dial_node, epoch)?;
            // One wheel on the second update, all eight from the third.
            let wheels = if overlay.updates >= 2 { DIAL_WHEELS } else { 1 };
            for (k, &position) in overlay.dial_positions.iter().enumerate().take(wheels) {
                let world = math::multiply(&dial_global, &wheel_transform(root, k, position));
                push_mesh_draws(
                    assets,
                    dial_asset,
                    dial_mesh,
                    "money_dial",
                    world,
                    &view,
                    &projection,
                    None,
                    &[],
                    true,
                    &mut draws,
                )?;
            }
        }
        // `00425b5b` submits money wheels before the `00426090` candidate, so equal-depth skin draws
        // follow the wheels and precede the money-box face, as in the BODYBLADE capture.
        if overlay.updates >= 1 {
            match overlay.display {
                CandidateDisplay::Accessory(group_name) => {
                    let model = &assets.assets[osaka_asset].model;
                    let group = model
                        .nodes
                        .iter()
                        .position(|node| node.name == group_name)
                        .ok_or_else(|| SceneError(format!("OSAKA has no {group_name} group")))?;
                    let locals = pose_locals(&self.pose, osaka_asset, model, group)?;
                    if let Some((pieces, centre, w)) = item_pieces(&assets.assets[osaka_asset], group, &locals)? {
                        let item = item_world(ITEM_NUMERATOR / w, centre, overlay.spin, root);
                        for (mesh, node_name, chain) in pieces {
                            push_mesh_draws(
                                assets,
                                osaka_asset,
                                mesh,
                                node_name,
                                math::multiply(&chain, &item),
                                &view,
                                &projection,
                                None,
                                &[],
                                true,
                                &mut draws,
                            )?;
                        }
                    }
                }
                CandidateDisplay::Item(name) => {
                    let asset = assets
                        .assets
                        .iter()
                        .position(|asset| asset.name == name)
                        .ok_or_else(|| SceneError(format!("shop candidate model {name} is not loaded")))?;
                    let model = &assets.assets[asset].model;
                    let handling = model
                        .nodes
                        .iter()
                        .position(|node| node.name.ends_with("Handling"))
                        .ok_or_else(|| SceneError(format!("item model {name} has no *Handling group")))?;
                    // Receiver constructor 0043767b sets +2a=1. Its vt+10 branch at 00426333 submits
                    // the second bank-4 group `bodyBlade::the`, not a forced bone/mesh visibility gate.
                    let group =
                        if name == "BODYBLADE" {
                            model.nodes.iter().position(|node| node.name == "bodyBlade").ok_or_else(|| {
                                SceneError("BODYBLADE has no receiver secondary group bodyBlade".into())
                            })?
                        } else {
                            handling
                        };
                    let locals = pose_locals(&self.pose, asset, model, group)?;
                    if let Some((pieces, centre, w)) = item_pieces(&assets.assets[asset], group, &locals)? {
                        let item = item_world(ITEM_NUMERATOR / w, centre, overlay.spin, root);
                        let item_view = math::multiply(&item, &view);
                        for (mesh, node_name, chain) in pieces {
                            let start = draws.len();
                            push_mesh_draws(
                                assets,
                                asset,
                                mesh,
                                node_name,
                                math::multiply(&chain, &item),
                                &view,
                                &projection,
                                None,
                                &[],
                                true,
                                &mut draws,
                            )?;
                            for draw in &mut draws[start..] {
                                if draw.shader_family != ShaderFamily::Skin3 {
                                    continue;
                                }
                                let palette_start = palette_rows.len();
                                for binding in &assets.assets[asset].material_bones[draw.material_index] {
                                    let mut node = model.nodes.iter().position(|node|
                                        matches!(node.reference, NodeReference::Transform(transform) if transform == binding.transform))
                                        .ok_or_else(|| SceneError(format!("BODYBLADE skin bone {} has no scene node", binding.transform)))?;
                                    let mut bone_chain = locals[node].0;
                                    while node != handling {
                                        node = model.nodes[node].parent.ok_or_else(|| {
                                            SceneError("BODYBLADE skin bone is outside its Handling group".into())
                                        })?;
                                        bone_chain = math::multiply(&bone_chain, &locals[node].0);
                                    }
                                    let bone = self.pose.node_for_transform(binding.asset, binding.transform)?;
                                    let matrix =
                                        math::multiply(self.pose.bind(bone)?, &math::multiply(&bone_chain, &item_view));
                                    let rows = shader_rows(&matrix);
                                    palette_rows.push([rows[0], rows[1], rows[2]]);
                                }
                                draw.palette_rows = palette_start..palette_rows.len();
                                // The secondary skinned draw has identity world; its item placement lives in the palette.
                                draw.world = math::identity();
                                draw.light_index = 2;
                                draw.ambient = self.time_of_day_vectors[1];
                                draw.object_light_position = main_light.world_position;
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Money box (its digits are drawn over the wheels), then the balloon.
        for &(scene_index, name, mesh) in tv_nodes.iter().filter(|(_, name, _)| *name == MONEY_BOX_NODE) {
            let Some(world) = self.node_world(tv_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(assets, tv_asset, mesh, name, world, &view, &projection, None, &[], true, &mut draws)?;
        }
        let (tip, balloon_camera) = if overlay.updates == 0 {
            (None, None)
        } else {
            let main = self.current_camera.ok_or_else(|| SceneError("shop balloon requires the main camera".into()))?;
            (Some(overlay.projected_balloon_tip(&math::multiply(&main.view, &main.projection))), Some(main))
        };
        push_balloon(assets, root_translation, &view, &projection, &mut draws, tip)?;

        // Sale board planes: ZWrite off, UV channels from the TVAnimateTexture clip.
        for &(scene_index, name, mesh) in &mesh_nodes(assets, animate_asset) {
            let Some(world) = self.node_world(animate_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(
                assets,
                animate_asset,
                mesh,
                name,
                world,
                &view,
                &projection,
                None,
                &channels,
                false,
                &mut draws,
            )?;
        }

        draws.sort_by(|a, b| {
            let group = |draw: &PreparedDraw<'_, '_>| u8::from(!draw.depth_write);
            group(a).cmp(&group(b)).then_with(|| {
                let (za, zb) = (a.world[14], b.world[14]);
                if a.depth_write { zb.total_cmp(&za) } else { za.total_cmp(&zb) }
            })
        });
        let skin_light = if palette_rows.is_empty() {
            None
        } else {
            let position = [main_light.world_position[0], main_light.world_position[1], main_light.world_position[2]];
            Some(PreparedLight {
                sequence: main_light.sequence,
                source_transform_name: main_light.source_transform_name,
                rgba: main_light.rgba,
                world_position: main_light.world_position,
                view_position: math::transform_point4(position, &view),
            })
        };
        let ui = UiKind::Shop {
            tv_root: root,
            tv_live: overlay.updates > 0,
            balloon_live: overlay.updates > 1,
            balloon_camera,
        };
        Ok(Some(ShopFrame {
            draws,
            palette_rows,
            camera,
            light: overlay_light(),
            skin_light,
            viewport: overlay.viewport,
            ui,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words<const N: usize>(text: &str) -> [u32; N] {
        let mut parts = text.split(',');
        let output = std::array::from_fn(|_| u32::from_str_radix(parts.next().unwrap(), 16).unwrap());
        assert!(parts.next().is_none());
        output
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
    fn balloon_refresh_keeps_callback_one_draw_camera_but_uses_callback_last_projection() {
        let fixture = std::fs::read_to_string(
            crate::test_content::fixture_root("OPENOSAKA_RUNTIME")
                .join("bodyblade-balloon-20261011-01/balloon-refresh-fixture.tsv"),
        )
        .unwrap();
        let snapshots: Vec<_> = fixture
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| {
                let mut fields = line.split('\t');
                let update = fields.next().unwrap().parse::<u32>().unwrap();
                let target = words::<3>(fields.next().unwrap()).map(f32::from_bits);
                let scalar = f32::from_bits(u32::from_str_radix(fields.next().unwrap(), 16).unwrap());
                let tip = words::<2>(fields.next().unwrap());
                let product = words::<16>(fields.next().unwrap()).map(f32::from_bits);
                assert!(fields.next().is_none());
                (update, target, scalar, tip, product)
            })
            .collect();
        assert_eq!(snapshots.len(), 2);
        let first = snapshots[0];
        let last = snapshots[1];
        assert_ne!(first.3, last.3, "captured callbacks must cross an integer pixel boundary");
        let store = crate::test_content::store();
        let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
        let assets = SceneAssets::resolve(&store, &names).unwrap();
        let clips = ShopClips::load(&store).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        let mut overlay = ShopOverlay {
            viewport: (640, 480),
            tv_root: [1600.0, -1550.0],
            balloon_root: [1600.0, -1550.0],
            card: None,
            display: CandidateDisplay::Card,
            ending_offer: false,
            dial_positions: [0.0; 8],
            updates: first.0,
            spin: 0.0,
            tv_query: 0.0,
            animate_query: 0.0,
        };
        let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
        // The pose passed is the static HGM pose, so it is also the authoritative one.
        scene
            .update(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                &crate::scene::model_source(osaka),
            )
            .unwrap();
        scene.set_shop(Some(overlay.clone())).unwrap();
        // Seed only the existing real setter's committed inputs reconstructed from captured P/VP.
        // This regression tests consumption/phase separation, not the separately verified camera FSM.
        scene.camera.bootstrap(first.2, first.1);
        scene
            .advance_pass(
                16.666666,
                CameraProjection {
                    fov_factor: f32::from_bits(0x3989_421d),
                    aspect: f32::from_bits(0x3faa_aaab),
                    near: 100.0,
                    far: 10000.0,
                },
            )
            .unwrap();
        scene.finish_pass();
        let mut prepared = scene.prepare().unwrap();
        let retained_camera = prepared.camera;
        let captured_first = overlay.projected_balloon_tip(&first.4).map(f32::to_bits);
        assert_eq!(captured_first, first.3);
        let tip = prepared
            .draws
            .iter()
            .find(|draw| draw.source_transform_name == "TvBalloon")
            .unwrap()
            .balloon_tip
            .unwrap()
            .map(f32::to_bits);
        assert_eq!(tip, first.3, "callback-one setter reproduces exact measured tip words");

        overlay.updates = last.0;
        scene.set_shop(Some(overlay.clone())).unwrap();
        scene.camera.bootstrap(last.2, last.1);
        scene.refresh_shop_balloon(&mut prepared).unwrap();
        assert_eq!(prepared.camera.view, retained_camera.view);
        assert_eq!(prepared.camera.projection, retained_camera.projection);
        assert_eq!(overlay.projected_balloon_tip(&last.4).map(f32::to_bits), last.3);
        let draw = prepared.draws.iter().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
        assert_eq!(
            draw.balloon_tip.unwrap().map(f32::to_bits),
            last.3,
            "callback-last actual snapshot replaces the first tip without replacing its queued camera"
        );
        let mut scratch = [0u8; 60];
        let bytes = draw.generated_vertex_bytes(&mut scratch).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), last.3[0]);
        assert_eq!(u32::from_le_bytes(bytes[44..48].try_into().unwrap()), last.3[1]);
    }

    /// A retained frame keeps the FOV it was captured with when the canvas changes, although the live camera's zoom
    /// has moved on since (later catch-up callbacks): only `P[0]` follows the new aspect, to the bits of a fresh
    /// projection with the captured scalar. Rows 1..3 of the perspective draws are untouched; skins take `P` exactly.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn reprojection_keeps_the_captured_fov_while_the_live_zoom_moves() {
        let store = crate::test_content::store();
        let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
        let assets = SceneAssets::resolve(&store, &names).unwrap();
        let clips = ShopClips::load(&store).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
        scene
            .update(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                &crate::scene::model_source(osaka),
            )
            .unwrap();
        let narrow = CameraProjection {
            fov_factor: f32::from_bits(0x3989_421d),
            aspect: f32::from_bits(0x3faa_aaab),
            near: 100.0,
            far: 10000.0,
        };
        let wide = CameraProjection { aspect: 1.25, ..narrow };
        let target = [0.0, 100.0, -100.0];
        scene.camera.bootstrap(1000.0, target);
        scene.advance_pass(16.666666, narrow).unwrap();
        let mut shown = scene.prepare().unwrap();
        let shown_projection = shown.camera.projection;
        let before: Vec<_> = shown.draws.iter().map(|draw| draw.matrix_rows).collect();

        // Later callbacks of the pass move the live zoom on; the shown frame is still the first callback's.
        scene.camera.bootstrap(2000.0, target);
        scene.advance_pass(16.666666, narrow).unwrap();
        assert_ne!(scene.prepare().unwrap().camera.projection[5], shown_projection[5], "the live zoom moved");
        scene.finish_pass();

        let layout = UiLayout { viewport: (600, 480), tv_open: [0.0; 2], tv_live: [0.0; 2] };
        let to = scene.reprojection(wide.aspect, layout).unwrap();
        shown.reproject(&to);
        assert_eq!(shown.camera.projection[5].to_bits(), shown_projection[5].to_bits(), "captured FOV");
        let fresh = math::projection(1000.0 * wide.fov_factor, wide.aspect, wide.near, wide.far);
        assert_eq!(
            shown.camera.projection.map(f32::to_bits),
            fresh.map(f32::to_bits),
            "projection of the captured scalar"
        );
        assert_eq!(shown.projection_rows, shader_rows(&fresh));
        for (draw, before) in shown.draws.iter().zip(&before) {
            assert!(draw.perspective_projection);
            if matches!(draw.shader_family, ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2) {
                assert_eq!(draw.matrix_rows, shown.projection_rows);
            } else {
                assert_eq!(draw.matrix_rows[1..], before[1..], "only the clip-X row follows the aspect");
            }
        }
    }
}
