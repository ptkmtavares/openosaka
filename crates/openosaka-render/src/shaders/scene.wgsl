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
    // x: first row in the bound bone palette window; y: light index; z: receives a room shadow.
    indices: vec4<u32>,
    // xy: clip-space scale (1.0 on each axis that is not expanded, and for full-surface ending fills).
    raster: vec4<f32>,
    material_extra: vec4<f32>,
}

// One point light: c81 (colour, multiplies the lighting amount), c83 (view-space position), c84 (world position).
struct Light {
    rgba: vec4<f32>,
    view_position: vec4<f32>,
    world_position: vec4<f32>,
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
}

@group(0) @binding(0) var<uniform> draw: DrawBlock;
@group(0) @binding(1) var source_texture: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;
@group(1) @binding(0) var<uniform> frame: FrameConstants;
// Three rows (a 3x4 matrix) per bone; the bound window (a dynamic offset) starts at or before the first palette row of
// every draw that uses it, and `draw.indices.x` is relative to the window.
@group(1) @binding(1) var<uniform> skin_palette: array<vec4<f32>, __PALETTE_BINDING_ROWS__>;
@group(2) @binding(0) var room_visibility: texture_2d<f32>;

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
    return vec4<f32>(clip.xy * draw.raster.xy + frame.raster_origin.xy * clip.w, clip.zw);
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
@vertex fn vs_skin4(input: Skin4Input) -> VertexOutput {
    return vertex_lit(skin_vertex(input.position, input.normal, input.weights, input.registers, 4u, input.uv));
}
@vertex fn vs_skin4_pixel(input: Skin4Input) -> PixelLitOutput {
    return pixel_lit(skin_vertex(input.position, input.normal, input.weights, input.registers, 4u, input.uv));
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

// The source's lighting evaluated for every pixel instead of every vertex: the same formula and clamps, on the
// interpolated inputs with the normal brought back to unit length.
@fragment fn fs_modulate_pixel(input: PixelLitOutput) -> @location(0) vec4<f32> {
    let normal = vec4<f32>(normalize(input.normal.xyz), input.normal.w);
    let diffuse = source_lighting(input.lit_position, normal, input.light_position, frame.lights[draw.indices.y].rgba,
                                  input.color, input.global_multiplier != 0u);
    return __SAMPLE_SOURCE__ * diffuse;
}

// Shadow strengths fitted to the base room's desk in the fixed-camera lamp-on capture, in output RGB order.
const ROOM_SHADOW_STRENGTH: vec3<f32> = vec3<f32>(0.672, 0.590, 0.599);
const ROOM_DIRECT_WEIGHT: f32 = 0.78;
const ROOM_AMBIENT_WEIGHT: f32 = 0.55;

fn exposure(rgb: vec3<f32>) -> vec3<f32> {
    return round(saturate(rgb) * 255.0) / 255.0;
}

@fragment fn fs_room_shadows(input: PixelLitOutput) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    let normal = vec4<f32>(normalize(input.normal.xyz), input.normal.w);
    let light = direct_light(input.lit_position, normal, input.light_position, frame.lights[draw.indices.y].rgba);
    let global = input.global_multiplier != 0u;
    let full = texel * source_diffuse(light, draw.ambient.xyz, input.color, global);
    if draw.indices.z == 0u {
        return full;
    }
    let mask = textureLoad(room_visibility, vec2<i32>(input.position.xy), 0);
    if mask.z == 0.0 || all(mask.xy == vec2<f32>(1.0)) {
        return full;
    }
    // Separate the two light contributions after applying the source's clamp and texture modulation.
    let ambient = exposure(texel.rgb * source_diffuse(vec4<f32>(0.0), draw.ambient.xyz, input.color, global).rgb);
    let extra = exposure(texel.rgb * source_diffuse(vec4<f32>(0.0), draw.material_extra.xyz, input.color, global).rgb);
    let direct_loss = max(exposure(full.rgb) - ambient, vec3<f32>(0.0)) * (ROOM_DIRECT_WEIGHT * (1.0 - mask.x));
    let ambient_loss = max(ambient - extra, vec3<f32>(0.0)) * (ROOM_AMBIENT_WEIGHT * (1.0 - mask.y));
    return vec4<f32>(exposure(full.rgb) - ROOM_SHADOW_STRENGTH * (direct_loss + ambient_loss), full.a);
}

struct StandShadowOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) floor_xz: vec2<f32>,
    @location(1) @interpolate(flat) opacity: f32,
}

// The two supports span |x|=47..60 and z=-200..-150 on the base ROOM's floor. Source: imported TvStandShape / TvStand_m3.
const STAND_CENTER_Z: f32 = -175.0;
const SUPPORT_CENTER_X: f32 = 53.5;
const SUPPORT_HALF_SIZE: vec2<f32> = vec2<f32>(6.5, 25.0);
const CONTACT_FALLOFF: f32 = 15.0;
// Lift just above the receiving surface so both draws do not compete for the same depth.
const CONTACT_LIFT: f32 = 0.1;

@vertex fn vs_tv_stand_shadow(@builtin(vertex_index) index: u32) -> StandShadowOutput {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let extent = SUPPORT_HALF_SIZE + vec2<f32>(SUPPORT_CENTER_X, 0.0) + CONTACT_FALLOFF;
    let floor_xz = vec2<f32>(0.0, STAND_CENTER_Z) + corner * extent;
    let light = frame.lights[draw.indices.y].rgba;
    var output: StandShadowOutput;
    output.position = raster_position(transform_position(vec4<f32>(floor_xz.x, CONTACT_LIFT, floor_xz.y, 1.0)));
    output.floor_xz = floor_xz;
    // The warm channels distinguish the two night palettes without reading the actor or lamp state.
    output.opacity = 0.18 + 0.26 * saturate(max(light.r, light.g));
    return output;
}

@fragment fn fs_tv_stand_shadow(input: StandShadowOutput) -> @location(0) vec4<f32> {
    let support = vec2<f32>(abs(input.floor_xz.x) - SUPPORT_CENTER_X, input.floor_xz.y - STAND_CENTER_Z);
    let distance = length(max(abs(support) - SUPPORT_HALF_SIZE, vec2<f32>(0.0)));
    let coverage = 1.0 - smoothstep(0.0, CONTACT_FALLOFF, distance);
    return vec4<f32>(0.0, 0.0, 0.0, coverage * input.opacity);
}
