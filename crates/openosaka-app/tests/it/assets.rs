//! The Windows executable resource stays synchronized with the published icon.

#[test]
fn windows_resource_contains_each_favicon_image() {
    let icon = include_bytes!("../../../../assets/brand/icons/favicon.ico");
    let resource = include_bytes!("../../assets/openosaka.res");
    let count = usize::from(u16::from_le_bytes([icon[4], icon[5]]));
    assert!(count > 0, "the icon must contain an image");
    for index in 0..count {
        let entry = 6 + index * 16;
        let size = u32::from_le_bytes(icon[entry + 8..entry + 12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(icon[entry + 12..entry + 16].try_into().unwrap()) as usize;
        let image = &icon[offset..offset + size];
        assert!(
            resource.windows(image.len()).any(|window| window == image),
            "favicon image {index} is not in the Windows resource; regenerate assets/openosaka.res"
        );
    }
}
