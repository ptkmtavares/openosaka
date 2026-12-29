// The material effect of a mod: the vertex programs of the scene, with every module-scope name of theirs prefixed `oo_`
// so that it cannot clash with the author's, then `fn effect` in place of the fragment program.

// The draw's own texture, level 0.
fn texel(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(oo_source_texture, oo_source_sampler, uv, 0.0);
}

@group(3) @binding(0) var oo_map1: texture_2d<f32>;
@group(3) @binding(1) var oo_map2: texture_2d<f32>;
@group(3) @binding(2) var oo_map_sampler: sampler;

// The material's maps, filtered as the draw's own texture is; one it does not name is zero.
fn map1(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleBias(oo_map1, oo_map_sampler, uv, __MIP_BIAS__);
}
fn map2(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleBias(oo_map2, oo_map_sampler, uv, __MIP_BIAS__);
}

fn oo_world(lit_position: vec3<f32>) -> vec3<f32> {
    let lit = vec4<f32>(lit_position, 1.0);
    return vec3<f32>(dot(oo_draw.lit_to_world[0], lit), dot(oo_draw.lit_to_world[1], lit),
                     dot(oo_draw.lit_to_world[2], lit));
}

// The effect's input: the colour the game would draw, the lights of mods included, so that what the effect does with it
// (a `discard`, an alpha) covers their light too.
fn oo_effect_input(uv: vec2<f32>, color: vec4<f32>, shadow: f32, lit_position: vec3<f32>, normal: vec3<f32>,
                   vertex_color: vec3<f32>, texel: vec3<f32>) -> Effect {
    let position = oo_world(lit_position);
    let to_eye = oo_frame.eye.xyz - position;
    let gain = oo_frame.raster_origin.z;
    let light = oo_frame.lights[oo_draw.indices.y];
    let lamps = oo_lamp_light(lit_position, normal);
    let surface = texel * oo_own_color(vertex_color);
    let added = oo_with_mod_lights(color, surface * lamps * gain, texel);
    let lighted = select(color, added, oo_frame.mod_count.x > 0u);
    let dim = min(oo_draw.ambient.rgb, oo_frame.upper_clamp.rgb);
    let bright = min(light.rgba.rgb + oo_draw.ambient.rgb, oo_frame.upper_clamp.rgb);
    return Effect(uv, lighted, position, oo_frame.effect.x, 1.0, oo_seen_normal(position, normal, to_eye),
                  normalize(to_eye), normalize(light.world_position.xyz - position), shadow,
                  vec4<f32>(surface, color.a), bright * gain, dim * gain, lamps * gain);
}

@fragment fn oo_fs_effect(input: oo_ModLitOutput) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    return effect(oo_effect_input(input.uv, texel * input.diffuse, 1.0, input.lit_position, input.normal.xyz,
                                  input.color.rgb, texel.rgb));
}
