// The material effect of a mod: the vertex programs of the scene, with every module-scope name of theirs prefixed `oo_`
// so that it cannot clash with the author's, then `fn effect` in place of the fragment program.

// The draw's own texture, level 0.
fn texel(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(oo_source_texture, oo_source_sampler, uv, 0.0);
}

fn oo_world(lit_position: vec3<f32>) -> vec3<f32> {
    let lit = vec4<f32>(lit_position, 1.0);
    return vec3<f32>(dot(oo_draw.lit_to_world[0], lit), dot(oo_draw.lit_to_world[1], lit),
                     dot(oo_draw.lit_to_world[2], lit));
}

// The effect's input: the colour the game would draw, the lights of mods included, so that what the effect does with it
// (a `discard`, an alpha) covers their light too.
fn oo_effect_input(uv: vec2<f32>, color: vec4<f32>, lit_position: vec3<f32>, normal: vec3<f32>, vertex_color: vec3<f32>,
                   texel: vec3<f32>) -> Effect {
    let added = oo_with_mod_lights(color, oo_mod_light(lit_position, normal, vertex_color, texel), texel);
    let lighted = select(color, added, oo_frame.mod_count.x > 0u);
    return Effect(uv, lighted, oo_world(lit_position), oo_frame.effect.x, 1.0);
}

@fragment fn oo_fs_effect(input: oo_ModLitOutput) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    return effect(oo_effect_input(input.uv, texel * input.diffuse, input.lit_position, input.normal.xyz,
                                  input.color.rgb, texel.rgb));
}
