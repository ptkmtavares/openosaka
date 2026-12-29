// The outline of a mod's material effect, for a shader that declares `fn outline` and `OUTLINE_WIDTH`: the draw again,
// its vertices moved out along their normals, with only the faces turned from the camera. Behind the surface the depth
// test leaves them out, so a line stays round the silhouette.

fn oo_outlined(lighting: oo_Lighting) -> oo_ModLitOutput {
    // The width is in the room's units: undo the scale of the space the draw is lit in.
    let scale = max(length(oo_world_direction(lighting.normal.xyz)), 1e-6);
    var moved = lighting;
    moved.position += lighting.normal.xyz * (OUTLINE_WIDTH / scale);
    moved.clip = oo_raster_position(oo_transform_position(vec4<f32>(moved.position, 1.0)));
    return oo_mod_lit(moved);
}

@vertex fn oo_vs_room_outline(input: oo_RoomInput) -> oo_ModLitOutput {
    return oo_outlined(oo_room_lighting(input));
}
@vertex fn oo_vs_static_outline(input: oo_StaticInput) -> oo_ModLitOutput {
    return oo_outlined(oo_static_lighting(input));
}
@vertex fn oo_vs_skin4_outline(input: oo_Skin4Input) -> oo_ModLitOutput {
    return oo_outlined(oo_skin4_lighting(input));
}
@vertex fn oo_vs_skin3_outline(input: oo_Skin3Input) -> oo_ModLitOutput {
    return oo_outlined(oo_skin3_lighting(input));
}
@vertex fn oo_vs_skin2_outline(input: oo_Skin2Input) -> oo_ModLitOutput {
    return oo_outlined(oo_skin2_lighting(input));
}
@vertex fn oo_vs_dynamic_outline(input: oo_StaticInput) -> oo_ModLitOutput {
    return oo_outlined(oo_dynamic_lighting(input));
}

@fragment fn oo_fs_outline(input: oo_ModLitOutput) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    return outline(oo_effect_input(input.uv, texel * input.diffuse, 1.0, input.lit_position, input.normal.xyz,
                                   input.color.rgb, texel.rgb));
}
