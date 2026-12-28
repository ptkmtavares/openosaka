//! The pictures of the shop's items that OpenOsaka ships for its menu, embedded as they are in `assets/brand/stickers`:
//! PNG files with a palette, decoded one at a time when the menu asks for them. A mod's `ui/sticker_<key>` is shown in
//! place of the one here (`menu_data::stickers_reply`).

use std::io::Cursor;

use openosaka_menu::host::StickerImage;

/// The table of `(item key, PNG file)`, in the order of the keys as bytes.
macro_rules! pictures {
    ($($key:ident,)*) => {
        &[$((stringify!($key), include_bytes!(concat!("../../../assets/brand/stickers/", stringify!($key), ".png")))),*]
    };
}

static PICTURES: &[(&str, &[u8])] = pictures![
    akazukinCap,
    alianCap,
    antenaCap,
    aoringoCap,
    asukaMimi,
    bodyBlade,
    bodyVac,
    bodyVibrator,
    chair,
    chiyoCap,
    chiyoMimi,
    chuchu,
    clothAzmanga,
    clothBlue,
    clothCheerLeader,
    clothDefault,
    clothHatan,
    clothPink,
    clothPink2,
    clothTrainingA,
    clothTrainingB,
    clothYamayuri,
    conga,
    diabolos,
    domohornWinkle,
    door,
    ending,
    etona,
    etonaBraceletL,
    etonaBraceletR,
    etonaKubiwa,
    etonaOsage,
    etonaWing,
    flypanB,
    furin,
    greenCap,
    haibane,
    haibaneRing,
    helmetCap,
    henshinBelt,
    houchou,
    iceCream,
    jazi,
    jaziYellow,
    kitarouCap,
    kosmosCap,
    kotatsu,
    kumaMimi,
    kurobuchiMegane,
    leotard,
    lightSaber,
    maidCap,
    milk,
    momo,
    momoMimi,
    mugiwaraCap,
    multiMimi,
    nekoMimi,
    nekoShippo,
    nenekoCap,
    nurseCap,
    osageCap,
    otama,
    pajamaOrange,
    papaMakura,
    punchingBag,
    reiMimi,
    reizouko,
    ribbonDeFronCap,
    saruMimi,
    saruShippo,
    segway,
    senpuki,
    shampooCap,
    starMegane,
    summerCap,
    swim,
    swimNoSholder1,
    swimNoSholder2,
    swimSholder1,
    swimSholder2,
    teleporter,
    tv,
    usaMimi,
    witchCap,
];

/// The shipped picture of the item `key`, or `None` when there is none.
///
/// # Errors
/// The embedded file does not decode.
pub(crate) fn shipped(key: &str) -> Result<Option<StickerImage>, png::DecodingError> {
    let Ok(at) = PICTURES.binary_search_by_key(&key, |&(name, _)| name) else { return Ok(None) };
    let mut decoder = png::Decoder::new(Cursor::new(PICTURES[at].1));
    decoder.set_transformations(png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let mut rgba = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let frame = reader.next_frame(&mut rgba)?;
    Ok(Some(StickerImage { key: key.to_owned(), size: [frame.width as usize, frame.height as usize], rgba }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_sim::Tables;

    /// A new item needs a picture and a removed one leaves none behind, and the pictures are found by a binary search.
    #[test]
    fn every_item_of_the_game_has_one_picture_the_menu_can_draw() {
        let tables = Tables::of(openosaka_rules::Ruleset::builtin());
        let items: Vec<&str> = tables.receivers().iter().map(|&(key, ..)| key).collect();
        assert_eq!(PICTURES.iter().map(|&(key, _)| key).collect::<Vec<_>>(), items);
        for key in items {
            let picture = shipped(key).unwrap().unwrap();
            assert_eq!(picture.size, [128, 128], "{key}");
            assert_eq!(picture.rgba.len(), 128 * 128 * 4, "{key} is RGBA");
            let alphas = || picture.rgba.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
            assert!(alphas().any(|alpha| alpha == 0) && alphas().any(|alpha| alpha == u8::MAX), "{key} is cut out");
        }
        assert_eq!(shipped("some-mod:leaf").unwrap(), None);
    }
}
