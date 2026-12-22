// With room shadows the colour is computed per pixel, so the effect's input takes it from there.
@fragment fn oo_fs_effect_shadows(input: oo_PixelLitOutput) -> @location(0) vec4<f32> {
    let color = oo_room_shadowed(input);
    return effect(Effect(input.uv, color, oo_world(input.lit_position), oo_frame.effect.x, 1.0));
}
