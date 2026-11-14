//! What a model's elements say beyond glTF: the `extras.openosaka` block (an object, or the String Blender writes) and a
//! node's rest pose as the nine scalars the runtime stores.

use super::limits::MAX_EXTRAS_JSON;
use crate::Result;
use crate::modpack::anim_in::euler;
use crate::modpack::reject;
use serde_json::{Map, Value};

/// `extras.openosaka` of a glTF element as an object. Blender can only author a String custom property for a nested block, so
/// the value may be an object (what `openosaka-import` and hand-written glTF carry) or a String holding the JSON of one. `extras`
/// is the element's `extras` (anything but an object has no `openosaka`); `what` names the element in the errors. A String over
/// [`MAX_EXTRAS_JSON`] bytes, one that is not JSON and one that is not an object are refused.
pub(super) fn osaka_extras(extras: Option<&Value>, what: &str) -> Result<Option<Map<String, Value>>> {
    let Some(value) = extras.and_then(|extras| extras.get("openosaka")) else { return Ok(None) };
    match value {
        Value::Object(map) => Ok(Some(map.clone())),
        Value::String(text) => {
            if text.len() > MAX_EXTRAS_JSON {
                return Err(reject(format!(
                    "{what}: `extras.openosaka` is a String of {} bytes, at most {MAX_EXTRAS_JSON}",
                    text.len()
                )));
            }
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Ok(Some(map)),
                Ok(_) => Err(reject(format!("{what}: `extras.openosaka` is a String, but its JSON is not an object"))),
                Err(error) => {
                    Err(reject(format!("{what}: `extras.openosaka` is a String that is not valid JSON ({error})")))
                }
            }
        }
        _ => Err(reject(format!("{what}: `extras.openosaka` must be an object or a String of JSON"))),
    }
}

pub(super) fn finite<const N: usize>(value: Option<&Value>, what: &str) -> Result<Option<[f32; N]>> {
    let Some(value) = value else { return Ok(None) };
    let items =
        value.as_array().filter(|a| a.len() == N).ok_or_else(|| reject(format!("{what}: expected {N} numbers")))?;
    let mut out = [0.0f32; N];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = item
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| reject(format!("{what}: invalid or non-finite number")))?;
    }
    Ok(Some(out))
}

/// Largest per-component difference at which a node's rest scalars count as the identity (our choice).
const IDENTITY_EPS: f32 = 1e-6;
/// Smallest rotation quaternion norm accepted; below it the rotation is zero or undefined.
const UNIT_NORM_MIN: f64 = 1e-6;
/// Smallest matrix column length accepted; a zero-length column has no rotation axis.
const MIN_MATRIX_SCALE: f64 = 1e-9;

pub(super) const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// A boolean custom property: `true`, or the Int `1` Blender exports for a checked box.
pub(super) fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true) || value.as_f64() == Some(1.0)
}

pub(super) fn is_identity(rest: &[f32; 9]) -> bool {
    rest.iter().zip(IDENTITY).all(|(a, b)| (a - b).abs() < IDENTITY_EPS)
}

/// Quaternion `[x, y, z, w]` of a column-major 4x4 matrix's rotation part (columns of unit length).
fn matrix_quaternion(m: [[f64; 3]; 3]) -> [f64; 4] {
    // m[column][row]
    let (m00, m10, m20) = (m[0][0], m[0][1], m[0][2]);
    let (m01, m11, m21) = (m[1][0], m[1][1], m[1][2]);
    let (m02, m12, m22) = (m[2][0], m[2][1], m[2][2]);
    let trace = m00 + m11 + m22;
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]
    }
}

fn unit_quaternion(q: [f64; 4], what: &str) -> Result<[f32; 4]> {
    let norm = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(norm.is_finite() && norm > UNIT_NORM_MIN) {
        return Err(reject(format!("{what}: zero or invalid rotation")));
    }
    Ok(q.map(|v| (v / norm) as f32))
}

/// The nine rest scalars `[t, euler rx ry rz, s]` of a glTF node (`matrix`, or `translation`/`rotation`/`scale`).
pub(super) fn rest_of(node: &Value, what: &str) -> Result<[f32; 9]> {
    if let Some(m) = finite::<16>(node.get("matrix"), &format!("{what}: matrix"))? {
        let m = m.map(f64::from);
        let column = |c: usize| [m[4 * c], m[4 * c + 1], m[4 * c + 2]];
        let length = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let mut scale = [length(column(0)), length(column(1)), length(column(2))];
        if scale.iter().any(|s| !s.is_finite() || *s < MIN_MATRIX_SCALE) {
            return Err(reject(format!("{what}: matrix has zero scale")));
        }
        let [a, b, c] = [column(0), column(1), column(2)];
        let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        if det < 0.0 {
            scale[0] = -scale[0];
        }
        let unit = |v: [f64; 3], s: f64| [v[0] / s, v[1] / s, v[2] / s];
        let q = unit_quaternion(matrix_quaternion([unit(a, scale[0]), unit(b, scale[1]), unit(c, scale[2])]), what)?;
        let e = euler(q, None);
        return Ok([
            m[12] as f32,
            m[13] as f32,
            m[14] as f32,
            e[0],
            e[1],
            e[2],
            scale[0] as f32,
            scale[1] as f32,
            scale[2] as f32,
        ]);
    }
    let t = finite::<3>(node.get("translation"), &format!("{what}: translation"))?.unwrap_or([0.0; 3]);
    let s = finite::<3>(node.get("scale"), &format!("{what}: scale"))?.unwrap_or([1.0; 3]);
    let e = match finite::<4>(node.get("rotation"), &format!("{what}: rotation"))? {
        Some(q) => euler(unit_quaternion(q.map(f64::from), what)?, None),
        None => [0.0; 3],
    };
    Ok([t[0], t[1], t[2], e[0], e[1], e[2], s[0], s[1], s[2]])
}
