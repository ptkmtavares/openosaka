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

struct oo_EffectVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) diffuse: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lit_position: vec3<f32>,
    @location(3) normal: vec4<f32>,
    @location(5) color: vec4<f32>,
}

fn oo_effect_vertex(lighting: oo_Lighting) -> oo_EffectVertex {
    let lit = oo_vertex_lit(lighting);
    return oo_EffectVertex(lit.position, lit.diffuse, lit.uv, lighting.position, lighting.normal, lighting.color);
}

// The effect's input: the colour the game would draw, the lights of mods included, so that what the effect does with it
// (a `discard`, an alpha) covers their light too.
fn oo_effect_input(uv: vec2<f32>, color: vec4<f32>, lit: oo_PixelLitOutput, texel: vec3<f32>) -> Effect {
    let added = clamp(color.rgb + oo_mod_light(lit, texel), vec3<f32>(0.0), vec3<f32>(1.0));
    let lighted = select(color.rgb, added, oo_frame.mod_count.x > 0u);
    return Effect(uv, vec4<f32>(lighted, color.a), oo_world(lit.lit_position), oo_frame.effect.x, 1.0);
}

@vertex fn oo_vs_room_effect(input: oo_RoomInput) -> oo_EffectVertex {
    return oo_effect_vertex(oo_room_lighting(input));
}
@vertex fn oo_vs_static_effect(input: oo_StaticInput) -> oo_EffectVertex {
    return oo_effect_vertex(oo_static_lighting(input));
}
@vertex fn oo_vs_skin4_effect(input: oo_Skin4Input) -> oo_EffectVertex {
    return oo_effect_vertex(
        oo_skin_vertex(input.position, input.normal, input.weights, input.registers, 4u, input.uv));
}
@vertex fn oo_vs_skin3_effect(input: oo_Skin3Input) -> oo_EffectVertex {
    return oo_effect_vertex(oo_skin3_lighting(input));
}
@vertex fn oo_vs_skin2_effect(input: oo_Skin2Input) -> oo_EffectVertex {
    return oo_effect_vertex(oo_skin2_lighting(input));
}
@vertex fn oo_vs_dynamic_effect(input: oo_StaticInput) -> oo_EffectVertex {
    return oo_effect_vertex(oo_dynamic_lighting(input));
}

@fragment fn oo_fs_effect(input: oo_EffectVertex) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    let lit = oo_PixelLitOutput(input.position, input.uv, input.lit_position, input.normal, vec3<f32>(0.0), input.color,
                                0u);
    return effect(oo_effect_input(input.uv, texel * input.diffuse, lit, texel.rgb));
}
