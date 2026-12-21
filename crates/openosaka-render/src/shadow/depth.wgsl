// Pure functions of the shadow depth maps: no bindings, so the scene's shader includes them as well as the lighting
// comparison's.

// Near distance of the depth-only atlas: nearer fragments are clipped.
const ATLAS_NEAR: f32 = 0.01;
// Distance at which the scene's 16-bit shadow depth reaches zero, which is the cleared value: a caster farther than
// this casts no shadow. 2048 units steps the depth by 0.03 of a unit, under the smallest bias the scene shader takes.
const ATLAS_FAR: f32 = 2048.0;

// The reversed linear depth the scene's shadow maps store for a distance `z` along a face or view: one at the light, so
// a nearer caster compares greater. A 16-bit depth is too coarse for the reciprocal a perspective projection gives.
fn atlas_depth(z: f32) -> f32 {
    return clamp(1.0 - z / ATLAS_FAR, 0.0, 1.0);
}

// Face UV, major distance and face index of a direction in the light-space cube.
fn cube_projection(direction: vec3f) -> vec4f {
    let a = abs(direction);
    var face: i32;
    var uv: vec2f;
    var major: f32;
    if a.x >= a.y && a.x >= a.z {
        major = a.x;
        if direction.x >= 0.0 { face = 0; uv = vec2f(-direction.z, direction.y); }
        else { face = 1; uv = vec2f(direction.z, direction.y); }
    } else if a.y >= a.z {
        major = a.y;
        if direction.y >= 0.0 { face = 2; uv = vec2f(direction.x, -direction.z); }
        else { face = 3; uv = vec2f(direction.x, direction.z); }
    } else {
        major = a.z;
        if direction.z >= 0.0 { face = 4; uv = vec2f(direction.x, direction.y); }
        else { face = 5; uv = vec2f(-direction.x, direction.y); }
    }
    let xy = vec2f(uv.x / major, -uv.y / major) * 0.5 + vec2f(0.5);
    return vec4f(xy, major, f32(face));
}
