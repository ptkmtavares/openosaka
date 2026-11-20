// Six measured DX8 vertex programs, independent of the selected wgpu backend.
// Instruction sequences match the original's DX8 vertex programs.
// The values the programs read are GENERATED from source scene data, never captured GPU arrays. The original's
// constant registers are kept as named fields: per draw (`DrawBlock`, group 0) what the source rewrites for each
// draw, per frame (`FrameConstants` and `skin_palette`, group 1) what is the same for the whole frame.

// Per draw: a dynamic-offset block (one 256-byte slot per draw).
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
    // x: first row of the draw's bone palette in the bound `skin_palette` window; y: index of the draw's light in `frame.lights`.
    indices: vec4<u32>,
    // xy: clip-space scale (1.0 on each axis that is not expanded, and for full-surface ending fills).
    raster: vec4<f32>,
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
    // XY=(1/physical_width,-1/physical_height), Z is the RGB gain, W is unused. Backend owns Y conversion.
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

fn source_lighting(position: vec3<f32>, normal: vec4<f32>,
                   light_position: vec3<f32>, light_rgba: vec4<f32>, vertex_color: vec4<f32>,
                   global_multiplier: bool) -> vec4<f32> {
    let delta = light_position - position;
    let direction = delta * inverseSqrt(dot(delta, delta));
    // FLOAT3 normals have implicit W=1: the measured DP4 includes the +0.5
    // homogeneous bias. Do not replace it with clamped conventional Lambert.
    let amount = dot(normal, vec4<f32>(direction * frame.light_params.y, frame.light_params.y));
    var color = vec4<f32>(vec3<f32>(amount), frame.light_params.z) * light_rgba;
    color = vec4<f32>(color.xyz + draw.ambient.xyz, color.w);
    color *= vertex_color;
    color = min(color, frame.upper_clamp);
    color *= draw.material;
    if global_multiplier {
        color *= frame.global_multiplier;
    }
    // Legacy diffuse clamps at the vertex stage, before interpolation/texture.
    return presented_diffuse(color);
}

struct RoomInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_room(input: RoomInput) -> VertexOutput {
    var output: VertexOutput;
    let light = frame.lights[draw.indices.y];
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    output.diffuse = source_lighting(input.position, vec4<f32>(input.normal, 1.0),
                                    draw.object_light.xyz, light.rgba, input.color, true);
    output.uv = input.uv;
    return output;
}

struct StaticInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_static(input: StaticInput) -> VertexOutput {
    var output: VertexOutput;
    let light = frame.lights[draw.indices.y];
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    output.diffuse = source_lighting(input.position, vec4<f32>(input.normal, 1.0),
                                    draw.object_light.xyz, light.rgba, vec4<f32>(1.0), false);
    // DX8 FLOAT2 default Z=0,W=1, including source-generated translation rows.
    let uv = vec4<f32>(input.uv, 0.0, 1.0);
    output.uv = vec2<f32>(dot(uv, draw.uv[0]), dot(uv, draw.uv[1]));
    return output;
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
               registers: vec4<f32>, count: u32, uv: vec2<f32>) -> VertexOutput {
    let source_position = vec4<f32>(position, 1.0);
    var skinned_position = palette_position(u32(registers.x), source_position) * weights.x;
    var skinned_normal = palette_normal(u32(registers.x), normal) * weights.x;
    // The third-weight family must not read the unconsumed fourth register.
    for (var i = 1u; i < count; i += 1u) {
        skinned_position = palette_position(u32(registers[i]), source_position) * weights[i] + skinned_position;
        skinned_normal = palette_normal(u32(registers[i]), normal) * weights[i] + skinned_normal;
    }
    skinned_normal *= inverseSqrt(dot(skinned_normal, skinned_normal));
    let light = frame.lights[draw.indices.y];
    var output: VertexOutput;
    output.position = raster_position(transform_position(vec4<f32>(skinned_position, frame.upper_clamp.x)));
    output.diffuse = source_lighting(skinned_position, vec4<f32>(skinned_normal, frame.upper_clamp.x),
                                    light.view_position.xyz, light.rgba, vec4<f32>(1.0), true);
    output.uv = uv;
    return output;
}

struct Skin4Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec4<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_skin4(input: Skin4Input) -> VertexOutput {
    return skin_vertex(input.position, input.normal, input.weights, input.registers, 4u, input.uv);
}
struct Skin3Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec3<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_skin3(input: Skin3Input) -> VertexOutput {
    return skin_vertex(input.position, input.normal, vec4<f32>(input.weights, 0.0), input.registers, 3u, input.uv);
}

struct Skin2Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) weights: vec2<f32>,
    @location(4) registers: vec4<f32>,
    @location(5) uv: vec2<f32>,
}
@vertex fn vs_skin2(input: Skin2Input) -> VertexOutput {
    return skin_vertex(input.position, input.normal, vec4<f32>(input.weights, 0.0, 0.0), input.registers, 2u, input.uv);
}
@vertex fn vs_dynamic(input: StaticInput) -> VertexOutput {
    var output: VertexOutput;
    let light = frame.lights[draw.indices.y];
    output.position = raster_position(transform_position(vec4<f32>(input.position, 1.0)));
    output.diffuse = source_lighting(input.position, vec4<f32>(input.normal, 1.0),
                                    light.world_position.xyz, light.rgba, vec4<f32>(1.0), false);
    output.uv = input.uv;
    return output;
}
// TV shop overlay programs (`f000000e`: VA 0x50e050; `f000000c`: VA 0x513c58), decoded from the
// qualified EXE VS 1.1 bytecode.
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


// Generated TvBalloon triangle (`f0000001`, VA 0x50db38): position through c0..c3, colour c78
// (`mov oD0, c78`), texture coordinate from v1 (`mov oT0.xy, v1`); decoded from the qualified EXE.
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
    // Measured stage0 color AND alpha MODULATE, linear UNORM source pixels.
    return textureSample(source_texture, source_sampler, input.uv) * input.diffuse;
}
