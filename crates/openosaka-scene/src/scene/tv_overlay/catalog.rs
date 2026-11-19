//! What the shop shows for a candidate: the card texture and the clothing sprite the constructor pairs with each registry key, the
//! item handle clips and the display kind of a key.
use super::{CandidateDisplay, SceneError, TextureLoader};

/// The evidenced item-pose clip: LIGHTSABER's captured `ha` scale is 0.154287 at the first hold.
/// BODYBLADE selects its receiver's secondary skinned group and keeps the source bone rest pose;
/// no visibility clip or blade-variant selector is involved.
/// `(model, clip group)`; the group is the source member `OSAKALIGHTSABERHANDLE00` of `animation00.bin`.
pub const ITEM_HANDLE_GROUPS: &[(&str, &str)] = &[("LIGHTSABER", "osakaLightSaberHandle00")];

/// Registry key to the `TV_ITEM` card texture the constructor pairs with it
/// (79 static pairs; uppercase catalog names).
const CANDIDATE_TV_ITEMS: &[(&str, &str)] = &[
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
fn clothing_sprite(key: &str) -> Option<&'static str> {
    CLOTHING_SPRITES.iter().find(|(candidate, _)| *candidate == key).map(|(_, sprite)| *sprite)
}

/// Candidate display kind for a registry key (`00426090`): the caller supplies the constructor-backed
/// `ACCESSORY_NODES` OSAKA group for `004e5440` accessories; clothing uses its `clothR_*` sprite, and
/// `004e550c` item receivers use their `ITEM_MODELS` model under `*Handling`.
pub fn candidate_display(key: &str, clothing: bool, accessory_node: Option<&'static str>) -> CandidateDisplay {
    if clothing {
        clothing_sprite(key).map_or(CandidateDisplay::Card, CandidateDisplay::Clothing)
    } else if let Some(node) = accessory_node {
        CandidateDisplay::Accessory(node)
    } else if let Some(&(_, model, _)) = super::ITEM_MODELS.iter().find(|(item, _, _)| *item == key) {
        CandidateDisplay::Item(model)
    } else {
        CandidateDisplay::Card
    }
}

/// Loads every shop texture: the candidate cards and the clothing sprites that exist in the content.
pub(in crate::scene) fn load_shop_textures(textures: &mut TextureLoader<'_, '_>) -> Result<(), SceneError> {
    for &(_, card) in CANDIDATE_TV_ITEMS {
        textures.load(card)?;
    }
    for &(_, sprite) in CLOTHING_SPRITES {
        textures.load_present(sprite)?;
    }
    Ok(())
}
