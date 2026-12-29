// DX8 vertex programs, independent of the selected wgpu backend.
// Instruction sequences match the original's DX8 vertex programs.
// The values the programs read are GENERATED from source scene data, never captured GPU arrays. The original's
// constant registers are kept as named fields: per draw (`DrawBlock`, group 0) what the source rewrites for each
// draw, per frame (`FrameConstants` and `skin_palette`, group 1) what is the same for the whole frame.

// Per draw: a dynamic-offset block, aligned to the device's uniform offset alignment.
struct DrawBlock {
    // The draw's transform: c0..c3 (room, static and overlay programs), c4..c7 (dynamic cloth) or c8..c11 (skins).
    matrix: array<vec4<f32>, 4>,
    // c78: multiplies the lit colour after the clamp; unlit draws use it as the diffuse colour.
    material: vec4<f32>,
    // c80: added to the lit colour; the draw's ambient plus its material extra.
    ambient: vec4<f32>,
    // c82: object-space light direction for the room, static and overlay lighting.
    object_light: vec4<f32>,
    // c91, c92: texture-coordinate rows.
    uv: array<vec4<f32>, 2>,
    // x: first row in the bound bone palette window; y: light index; z: how the draw receives room shadows (0: it does
    // not; see `Receiver::kind`); w: 0.
    indices: vec4<u32>,
    // How the draw lands on the target (see `raster_row`). xy: clip-space scale; z: shift in Y; w: factor of the depth.
    raster: vec4<f32>,
    material_extra: vec4<f32>,
    // Rows from the space of `PixelLitOutput::lit_position` to the world, for room shadows.
    lit_to_world: array<vec4<f32>, 3>,
}

// One point light: c81 (colour, multiplies the lighting amount), c83 (view-space position), c84 (world position).
struct Light {
    rgba: vec4<f32>,
    view_position: vec4<f32>,
    world_position: vec4<f32>,
}

// One point light of a mod. Not in the original.
struct ModLight {
    // Position in the world; w is the radius at which it has faded to nothing.
    position: vec4<f32>,
    // Red, green and blue times how bright it is; w is 0.
    color: vec4<f32>,
}

// Per frame.
struct FrameConstants {
    // API raster-origin conversion in canonical wgpu/D3D clip coordinates:
    // XY=(1/physical_width,-1/physical_height), Z is the RGB gain, W is unused.
    raster_origin: vec4<f32>,
    // c74: multiplies the lit colour; source lighting does so only when the draw sets `global_multiplier`.
    global_multiplier: vec4<f32>,
    // c75: `.y` scales the light direction, `.z` is the lit colour's alpha; `.x` is unused.
    light_params: vec4<f32>,
    // c76: upper clamp for the lit colour; its `.x`, written as 1, is also the `w` of skinned positions and normals.
    upper_clamp: vec4<f32>,
    lights: array<Light, __MAX_LIGHTS__>,
    // x: how many of `mod_lights` show.
    mod_count: vec4<u32>,
    mod_lights: array<ModLight, __MAX_MOD_LIGHTS__>,
    // For mods' shaders: the camera in the room; w is 0. Zero when no material has one.
    eye: vec4<f32>,
    // For mods' shaders: x is their clock in seconds, y the screen effect's fade.
    effect: vec4<f32>,
}

@group(0) @binding(0) var<uniform> draw: DrawBlock;
@group(0) @binding(1) var source_texture: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;
@group(1) @binding(0) var<uniform> frame: FrameConstants;
// Three rows (a 3x4 matrix) per bone; the bound window (a dynamic offset) starts at or before the first palette row of
// every draw that uses it, and `draw.indices.x` is relative to the window.
@group(1) @binding(1) var<uniform> skin_palette: array<vec4<f32>, __PALETTE_BINDING_ROWS__>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) diffuse: vec4<f32>,
    @location(1) uv: vec2<f32>,
}

fn transform_position(value: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(dot(draw.matrix[0], value), dot(draw.matrix[1], value),
                     dot(draw.matrix[2], value), dot(draw.matrix[3], value));
}

fn raster_position(clip: vec4<f32>) -> vec4<f32> {
    let shift = frame.raster_origin.xy + vec2<f32>(0.0, draw.raster.z);
    return vec4<f32>(clip.xy * draw.raster.xy + shift * clip.w, clip.z * draw.raster.w, clip.w);
}

fn presented_diffuse(color: vec4<f32>) -> vec4<f32> {
    let diffuse = clamp(color, vec4<f32>(0.0), vec4<f32>(1.0));
    let gain = frame.raster_origin.z;
    if gain == 1.0 {
        return diffuse;
    }
    // Brightness commutes with interpolation and texture modulation, so apply it per vertex, without scaling alpha.
    return vec4<f32>(diffuse.rgb * gain, diffuse.a);
}

fn direct_light(position: vec3<f32>, normal: vec4<f32>, light_position: vec3<f32>,
                light_rgba: vec4<f32>) -> vec4<f32> {
    let delta = light_position - position;
    let direction = delta * inverseSqrt(dot(delta, delta));
    // FLOAT3 normals have implicit W=1: the measured DP4 includes the +0.5
    // homogeneous bias. Do not replace it with clamped conventional Lambert.
    let amount = dot(normal, vec4<f32>(direction * frame.light_params.y, frame.light_params.y));
    return vec4<f32>(vec3<f32>(amount), frame.light_params.z) * light_rgba;
}

fn source_diffuse(light: vec4<f32>, ambient: vec3<f32>, vertex_color: vec4<f32>,
                  global_multiplier: bool) -> vec4<f32> {
    var color = vec4<f32>(light.xyz + ambient, light.w);
    color *= vertex_color;
    color = min(color, frame.upper_clamp);
    color *= draw.material;
    if global_multiplier {
        color *= frame.global_multiplier;
    }
    // Legacy diffuse clamps at the vertex stage, before interpolation/texture.
    return presented_diffuse(color);
}

fn source_lighting(position: vec3<f32>, normal: vec4<f32>, light_position: vec3<f32>,
                   light_rgba: vec4<f32>, vertex_color: vec4<f32>, global_multiplier: bool) -> vec4<f32> {
    return source_diffuse(direct_light(position, normal, light_position, light_rgba),
                          draw.ambient.xyz, vertex_color, global_multiplier);
}

// What a lit vertex program hands to `source_lighting`, in the space it lights in, before lighting it per vertex
// (`vertex_lit`, the source's way) or per pixel (`pixel_lit`).
struct Lighting {
    clip: vec4<f32>,
    uv: vec2<f32>,
    position: vec3<f32>,
    normal: vec4<f32>,
    light_position: vec3<f32>,
    color: vec4<f32>,
    global_multiplier: bool,
}

fn vertex_lit(lighting: Lighting) -> VertexOutput {
    var output: VertexOutput;
    output.position = lighting.clip;
    output.diffuse = source_lighting(lighting.position, lighting.normal, lighting.light_position,
                                     frame.lights[draw.indices.y].rgba, lighting.color, lighting.global_multiplier);
    output.uv = lighting.uv;
    return output;
}

// The per-pixel programs' output: `source_lighting`'s inputs, interpolated, instead of its result.
struct PixelLitOutput {
    @builtin(position) position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lit_position: vec3<f32>,
    @location(3) normal: vec4<f32>,
    @location(4) @interpolate(flat) light_position: vec3<f32>,
    @location(5) color: vec4<f32>,
    @location(6) @interpolate(flat) global_multiplier: u32,
}

fn pixel_lit(lighting: Lighting) -> PixelLitOutput {
    return PixelLitOutput(lighting.clip, lighting.uv, lighting.position, lighting.normal, lighting.light_position,
                          lighting.color, u32(lighting.global_multiplier));
}

// The output of the programs that draw a surface with the lights of mods: `vertex_lit`'s colour, and what
// `mod_light` reads per pixel.
struct ModLitOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) diffuse: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lit_position: vec3<f32>,
    @location(3) normal: vec4<f32>,
    @location(5) color: vec4<f32>,
}

fn mod_lit(lighting: Lighting) -> ModLitOutput {
    let lit = vertex_lit(lighting);
    return ModLitOutput(lit.position, lit.diffuse, lit.uv, lighting.position, lighting.normal, lighting.color);
}

struct RoomInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
fn room_lighting(input: RoomInput) -> Lighting {
    return Lighting(raster_position(transform_position(vec4<f32>(input.position, 1.0))), input.uv, input.position,
                    vec4<f32>(input.normal, 1.0), draw.object_light.xyz, input.color, true);
}
@vertex fn vs_room(input: RoomInput) -> VertexOutput {
    return vertex_lit(room_lighting(input));
}
@vertex fn vs_room_pixel(input: RoomInput) -> PixelLitOutput {
    return pixel_lit(room_lighting(input));
}
@vertex fn vs_room_lights(input: RoomInput) -> ModLitOutput {
    return mod_lit(room_lighting(input));
}

struct StaticInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(5) uv: vec2<f32>,
}
fn static_lighting(input: StaticInput) -> Lighting {
    // DX8 FLOAT2 default Z=0,W=1, including source-generated translation rows.
    let uv = vec4<f32>(input.uv, 0.0, 1.0);
    return Lighting(raster_position(transform_position(vec4<f32>(input.position, 1.0))),
                    vec2<f32>(dot(uv, draw.uv[0]), dot(uv, draw.uv[1])), input.position,
                    vec4<f32>(input.normal, 1.0), draw.object_light.xyz, vec4<f32>(1.0), false);
}
@vertex fn vs_static(input: StaticInput) -> VertexOutput {
    return vertex_lit(static_lighting(input));
}
@vertex fn vs_static_pixel(input: StaticInput) -> PixelLitOutput {
    return pixel_lit(static_lighting(input));
}
@vertex fn vs_static_lights(input: StaticInput) -> ModLitOutput {
    return mod_lit(static_lighting(input));
}

fn palette_position(address: u32, position: vec4<f32>) -> vec3<f32> {
    let row = draw.indices.x + address;
    return vec3<f32>(dot(skin_palette[row], position),
                     dot(skin_palette[row + 1u], position),
                     dot(skin_palette[row + 2u], position));
}
fn palette_normal(address: u32, normal: vec3<f32>) -> vec3<f32> {
    let row = draw.indices.x + address;
    return vec3<f32>(dot(skin_palette[row].xyz, normal),
                     dot(skin_palette[row + 1u].xyz, normal),
                     dot(skin_palette[row + 2u].xyz, normal));
}
fn skin_vertex(position: vec3<f32>, normal: vec3<f32>, weights: vec4<f32>,
               registers: vec4<f32>, count: u32, uv: vec2<f32>) -> Lighting {
    let source_position = vec4<f32>(position, 1.0);
    var skinned_position = palette_position(u32(registers.x), source_position) * weights.x;
    var skinned_normal = palette_normal(u32(registers.x), normal) * weights.x;
    // The third-weight family must not read the unconsumed fourth register.
    for (var i = 1u; i < count; i += 1u) {
        skinned_position = palette_position(u32(registers[i]), source_position) * weights[i] + skinned_position;
        skinned_normal = palette_normal(u32(registers[i]), normal) * weights[i] + skinned_normal;
    }
    skinned_normal *= inverseSqrt(dot(skinned_normal, skinned_normal));
    return Lighting(raster_position(transform_position(vec4<f32>(skinned_position, frame.upper_clamp.x))), uv,
                    skinned_position, vec4<f32>(skinned_normal, frame.upper_clamp.x),
                    frame.lights[draw.indices.y].view_position.xyz, vec4<f32>(1.0), true);
}

struct Skin4Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec4<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
fn skin4_lighting(input: Skin4Input) -> Lighting {
    return skin_vertex(input.position, input.normal, input.weights, input.registers, 4u, input.uv);
}
@vertex fn vs_skin4(input: Skin4Input) -> VertexOutput {
    return vertex_lit(skin4_lighting(input));
}
@vertex fn vs_skin4_pixel(input: Skin4Input) -> PixelLitOutput {
    return pixel_lit(skin4_lighting(input));
}
@vertex fn vs_skin4_lights(input: Skin4Input) -> ModLitOutput {
    return mod_lit(skin4_lighting(input));
}
struct Skin3Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec3<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
fn skin3_lighting(input: Skin3Input) -> Lighting {
    return skin_vertex(input.position, input.normal, vec4<f32>(input.weights, 0.0), input.registers, 3u, input.uv);
}
@vertex fn vs_skin3(input: Skin3Input) -> VertexOutput {
    return vertex_lit(skin3_lighting(input));
}
@vertex fn vs_skin3_pixel(input: Skin3Input) -> PixelLitOutput {
    return pixel_lit(skin3_lighting(input));
}
@vertex fn vs_skin3_lights(input: Skin3Input) -> ModLitOutput {
    return mod_lit(skin3_lighting(input));
}

struct Skin2Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec2<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
fn skin2_lighting(input: Skin2Input) -> Lighting {
    return skin_vertex(input.position, input.normal, vec4<f32>(input.weights, 0.0, 0.0), input.registers, 2u, input.uv);
}
@vertex fn vs_skin2(input: Skin2Input) -> VertexOutput {
    return vertex_lit(skin2_lighting(input));
}
@vertex fn vs_skin2_pixel(input: Skin2Input) -> PixelLitOutput {
    return pixel_lit(skin2_lighting(input));
}
@vertex fn vs_skin2_lights(input: Skin2Input) -> ModLitOutput {
    return mod_lit(skin2_lighting(input));
}
fn dynamic_lighting(input: StaticInput) -> Lighting {
    return Lighting(raster_position(transform_position(vec4<f32>(input.position, 1.0))), input.uv, input.position,
                    vec4<f32>(input.normal, 1.0), frame.lights[draw.indices.y].world_position.xyz, vec4<f32>(1.0),
                    false);
}
@vertex fn vs_dynamic(input: StaticInput) -> VertexOutput {
    return vertex_lit(dynamic_lighting(input));
}
@vertex fn vs_dynamic_pixel(input: StaticInput) -> PixelLitOutput {
    return pixel_lit(dynamic_lighting(input));
}
@vertex fn vs_dynamic_lights(input: StaticInput) -> ModLitOutput {
    return mod_lit(dynamic_lighting(input));
}
// TV shop overlay programs, VS 1.1 bytecode. Source: original vertex shaders at 0x50e050 and 0x513c58.
// Unlike source_lighting, the light is an unnormalised dp4 with c82 (halved direction, bias 0.5 in w).
fn overlay_light(normal: vec3<f32>, light_rgba: vec4<f32>) -> vec4<f32> {
    let amount = dot(vec4<f32>(normal, 1.0), draw.object_light);
    return vec4<f32>(amount, amount, amount, frame.light_params.z) * light_rgba;
}
@vertex fn vs_overlay_static(input: StaticInput) -> VertexOutput {
    var output: VertexOutput;
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    var color = overlay_light(input.normal, frame.lights[draw.indices.y].rgba);
    color = vec4<f32>(color.xyz + draw.ambient.xyz, color.w);
    color = min(color, frame.upper_clamp);
    color *= draw.material;
    output.diffuse = presented_diffuse(color * frame.global_multiplier);
    let uv = vec4<f32>(input.uv, 0.0, 1.0);
    output.uv = vec2<f32>(dot(uv, draw.uv[0]), dot(uv, draw.uv[1]));
    return output;
}
@vertex fn vs_overlay_room(input: RoomInput) -> VertexOutput {
    var output: VertexOutput;
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    var color = overlay_light(input.normal, frame.lights[draw.indices.y].rgba);
    color = vec4<f32>(color.xyz + draw.ambient.xyz, color.w);
    color *= input.color;
    color = min(color, frame.upper_clamp);
    color *= draw.material;
    output.diffuse = presented_diffuse(color * frame.global_multiplier);
    output.uv = input.uv;
    return output;
}


// Generated TvBalloon triangle: position through c0..c3, colour c78, texture coordinate from v1.
// Source: original VS 1.1 bytecode at 0x50db38.
struct FlatInput {
    @location(0) position: vec3<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_overlay_flat(input: FlatInput) -> VertexOutput {
    var output: VertexOutput;
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    output.diffuse = presented_diffuse(draw.material);
    output.uv = input.uv;
    return output;
}

@fragment fn fs_modulate(input: VertexOutput) -> @location(0) vec4<f32> {
    // Stage 0 modulates both colour and alpha using linear UNORM source pixels.
    return __SAMPLE_SOURCE__ * input.diffuse;
}

// A direction of the space a draw is lit in, turned to the world.
fn world_direction(lit: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(draw.lit_to_world[0].xyz, lit), dot(draw.lit_to_world[1].xyz, lit),
                     dot(draw.lit_to_world[2].xyz, lit));
}

// The unit normal in the world of a surface at `p`, on the side seen from `to_eye`. It is the shading normal, which is
// smooth across the triangles: the flat face normal of a curved body changes from one facet to the next, and with it
// which facets are shadowed, in stair steps. The face normal only picks the side the surface is seen from.
fn seen_normal(p: vec3<f32>, lit_normal: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    let face = cross(dpdx(p), dpdy(p));
    var facing = select(normalize(to_eye), normalize(face), dot(face, face) > 1e-20);
    facing = select(facing, -facing, dot(facing, to_eye) < 0.0);
    let smooth_world = world_direction(lit_normal);
    if dot(smooth_world, smooth_world) <= 1e-12 { return facing; }
    let n = normalize(smooth_world);
    return select(n, -n, dot(n, facing) < 0.0);
}

// The light of the lights of mods on a surface the room's light lights: a half-Lambert towards each light, fading
// smoothly to nothing at its radius. Evaluated per pixel: the room's triangles are large.
fn lamp_light(lit_position: vec3<f32>, lit_normal: vec3<f32>) -> vec3<f32> {
    let lit = vec4<f32>(lit_position, 1.0);
    let position = vec3<f32>(dot(draw.lit_to_world[0], lit), dot(draw.lit_to_world[1], lit),
                             dot(draw.lit_to_world[2], lit));
    let turned = world_direction(lit_normal);
    let normal = turned * inverseSqrt(max(dot(turned, turned), 1e-12));
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < frame.mod_count.x; i++) {
        let light = frame.mod_lights[i];
        let delta = light.position.xyz - position;
        let distance_squared = dot(delta, delta);
        let reach = max(1.0 - distance_squared / (light.position.w * light.position.w), 0.0);
        let facing = 0.5 + 0.5 * dot(normal, delta * inverseSqrt(max(distance_squared, 1e-8)));
        sum += light.color.rgb * (reach * reach * facing);
    }
    return sum;
}

// The colour of a surface but for its texture: the vertex colour and the material's.
fn own_color(vertex_color: vec3<f32>) -> vec3<f32> {
    return clamp(vertex_color, vec3<f32>(0.0), vec3<f32>(1.0)) * draw.material.rgb;
}

// What the lights of mods add to the colour of a surface with the texture colour `texel`.
fn mod_light(lit_position: vec3<f32>, lit_normal: vec3<f32>, color: vec3<f32>, texel: vec3<f32>) -> vec3<f32> {
    return texel * own_color(color) * lamp_light(lit_position, lit_normal) * frame.raster_origin.z;
}

// `drawn`, the colour the game would draw, with the lights of mods in it. As with the light of the game
// (`source_diffuse`), light brightens a surface up to its own colour and no further.
// They are part of the draw's own colour and not a pass over it: a second pass has to test against the depth of the
// first, and any slack in that test also lights what lies just behind the surface, in bright lines along silhouettes and
// where two surfaces meet.
fn with_mod_lights(drawn: vec4<f32>, added: vec3<f32>, texel: vec3<f32>) -> vec4<f32> {
    let own = texel * clamp(frame.upper_clamp.rgb * draw.material.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(min(drawn.rgb + added, max(drawn.rgb, own * frame.raster_origin.z)), drawn.a);
}

@fragment fn fs_mod_lights(input: ModLitOutput) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    return with_mod_lights(texel * input.diffuse,
                           mod_light(input.lit_position, input.normal.xyz, input.color.rgb, texel.rgb), texel.rgb);
}
