// With room shadows the colour is computed per pixel, so the effect's input takes it from there.
@fragment fn oo_fs_effect_shadows(input: oo_PixelLitOutput) -> @location(0) vec4<f32> {
    let shaded = oo_room_shadowed(input);
    let texel = __SAMPLE_SOURCE__;
    return effect(oo_effect_input(input.uv, shaded.color, shaded.visible, input.lit_position, input.normal.xyz,
                                  input.color.rgb, texel.rgb));
}
