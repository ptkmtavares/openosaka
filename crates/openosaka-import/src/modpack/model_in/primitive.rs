//! The meshes of a glTF: each primitive's attributes and indices converted to the runtime's vertex data, the shader a
//! material gets when the model names none, and the normals a primitive without them is given.

use super::accessor::{
    COMPONENT_FLOAT, COMPONENT_UNSIGNED_BYTE, COMPONENT_UNSIGNED_INT, TRIANGLE_STRIP, TRIANGLES, UNSIGNED_SHORT,
};
use super::extras::osaka_extras;
use super::ir::{MatOut, MeshOut, PrimOut, SkinData};
use super::limits::{MAX_INDICES, MAX_MATERIALS, MAX_PRIMITIVES, MAX_TOTAL_INDICES, MAX_TOTAL_VERTICES, MAX_VERTICES};
use super::reader::{Reader, Usage};
use crate::Result;
use crate::modpack::anim_in::index;
use crate::modpack::reject;
use serde_json::{Map, Value, json};

impl Reader<'_, '_> {
    pub(super) fn meshes(&self, materials: &mut Vec<MatOut>, usage: &mut Vec<Usage>) -> Result<Vec<MeshOut>> {
        let list = self.doc.array("meshes");
        let (mut total, mut vertices, mut indices) = (0usize, 0usize, 0usize);
        let mut out = Vec::with_capacity(list.len());
        for (m, mesh) in list.iter().enumerate() {
            let name = mesh
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("mesh{m}"), str::to_owned);
            let prims = mesh
                .get("primitives")
                .and_then(Value::as_array)
                .filter(|p| !p.is_empty())
                .ok_or_else(|| reject(format!("mesh `{name}` has no primitives")))?;
            total += prims.len();
            if total > MAX_PRIMITIVES {
                return Err(reject(format!("model exceeds {MAX_PRIMITIVES} primitives")));
            }
            let mut converted = Vec::with_capacity(prims.len());
            for (p, prim) in prims.iter().enumerate() {
                let prim = self.primitive(&name, p, prim, materials)?;
                usage.resize(materials.len(), Usage::default());
                let u = &mut usage[prim.material];
                u.uses += 1;
                u.skinned += usize::from(prim.skin.is_some());
                u.coloured += usize::from(prim.colors.is_some());
                vertices += prim.positions.len();
                indices += prim.indices.len();
                if vertices > MAX_TOTAL_VERTICES || indices > MAX_TOTAL_INDICES {
                    return Err(reject(format!(
                        "model exceeds {MAX_TOTAL_VERTICES} vertices or {MAX_TOTAL_INDICES} total indices"
                    )));
                }
                converted.push(prim);
            }
            out.push(MeshOut { name, prims: converted });
        }

        Ok(out)
    }

    fn primitive(&self, mesh: &str, p: usize, prim: &Value, materials: &mut Vec<MatOut>) -> Result<PrimOut> {
        let doc = self.doc;
        let osaka = osaka_extras(prim.get("extras"), &format!("mesh `{mesh}` primitive {p}"))?;
        let osaka = osaka.as_ref();
        let geometry = osaka.and_then(|o| o.get("geometry")).and_then(Value::as_str).map(str::to_owned);
        let here =
            format!("mesh `{mesh}` primitive {p} (`{}`)", geometry.clone().unwrap_or_else(|| format!("{mesh}[{p}]")));
        let strip = match prim.get("mode").map_or(Some(TRIANGLES), Value::as_u64) {
            Some(TRIANGLES) => false,
            Some(TRIANGLE_STRIP) => true,
            other => {
                return Err(reject(format!(
                    "{here}: unsupported mode {} (only TRIANGLES, 4, and TRIANGLE_STRIP, 5)",
                    other.map_or("invalid".to_owned(), |m| m.to_string())
                )));
            }
        };
        let attributes = prim
            .get("attributes")
            .and_then(Value::as_object)
            .ok_or_else(|| reject(format!("{here}: missing `attributes`")))?;
        let attr = |key: &str| -> Result<Option<usize>> {
            attributes
                .get(key)
                .map(|v| index(Some(v)).ok_or_else(|| reject(format!("{here}: invalid {key} accessor"))))
                .transpose()
        };
        let position = attr("POSITION")?.ok_or_else(|| reject(format!("{here}: missing POSITION")))?;
        let positions = doc.attribute::<3>(position, "POSITION", false, None, &here)?;
        let count = positions.len();
        let uvs = match attr("TEXCOORD_0")? {
            Some(a) => doc.attribute::<2>(a, "TEXCOORD_0", true, Some(count), &here)?,
            None => vec![[0.0; 2]; count],
        };
        let colors = match attr("COLOR_0")? {
            Some(a) => {
                // VEC3 or VEC4; the runtime has RGBA.
                let raw = doc.accessor(a, &["VEC3", "VEC4"], MAX_VERTICES, &format!("{here}, COLOR_0"))?;
                if raw.count != count {
                    return Err(reject(format!("{here}: COLOR_0 has {} elements; POSITION has {count}", raw.count)));
                }
                if raw.component != COMPONENT_FLOAT
                    && !(raw.normalized && matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT))
                {
                    return Err(reject(format!("{here}: COLOR_0 must be FLOAT or normalized u8/u16")));
                }
                let flat = doc.floats(&raw, &format!("{here}, COLOR_0"))?;
                Some(
                    flat.chunks_exact(raw.ncomp)
                        .map(|c| [c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)])
                        .collect::<Vec<_>>(),
                )
            }
            None => None,
        };
        let skin = self.primitive_skin(&attr, count, &here)?;
        let indices = self.primitive_indices(prim, count, strip, &here)?;
        let normals = match attr("NORMAL")? {
            Some(a) => doc.attribute::<3>(a, "NORMAL", false, Some(count), &here)?,
            None => smooth_normals(&positions, &indices, strip),
        };
        let material = match prim.get("material") {
            None => default_material(materials),
            Some(m) => index(Some(m))
                .filter(|&m| m < doc.array("materials").len())
                .ok_or_else(|| reject(format!("{here}: material {m} does not exist")))?,
        };
        if materials.len() > MAX_MATERIALS {
            return Err(reject(format!("model exceeds {MAX_MATERIALS} materials")));
        }
        Ok(PrimOut {
            geometry,
            positions,
            normals,
            uvs,
            colors,
            skin,
            indices,
            strip,
            material,
            influences: osaka.and_then(|o| o.get("influences")).and_then(Value::as_u64),
            palette: osaka.and_then(|o| o.get("palette")).cloned(),
        })
    }

    fn primitive_skin(
        &self,
        attr: &impl Fn(&str) -> Result<Option<usize>>,
        count: usize,
        here: &str,
    ) -> Result<Option<SkinData>> {
        let doc = self.doc;
        let skin = match (attr("JOINTS_0")?, attr("WEIGHTS_0")?) {
            (Some(j), Some(w)) => {
                let raw = doc.accessor(j, &["VEC4"], MAX_VERTICES, &format!("{here}, JOINTS_0"))?;
                if raw.count != count || !matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT) {
                    return Err(reject(format!("{here}: JOINTS_0 must be VEC4 u8 or u16 with one element per vertex")));
                }
                let mut joints = Vec::with_capacity(count);
                for i in 0..count {
                    let mut lane = [0u16; 4];
                    for (k, slot) in lane.iter_mut().enumerate() {
                        let value = raw.uint(i, k).and_then(|v| u16::try_from(v).ok());
                        *slot = value
                            .ok_or_else(|| reject(format!("{here}: JOINTS_0 extends past the end of the buffer")))?;
                    }
                    joints.push(lane);
                }
                let weights = doc.attribute::<4>(w, "WEIGHTS_0", true, Some(count), here)?;
                Some((joints, weights))
            }
            (None, None) => None,
            _ => {
                return Err(reject(format!(
                    "{here}: JOINTS_0 and WEIGHTS_0 must either both be present or both be absent"
                )));
            }
        };
        Ok(skin)
    }

    fn primitive_indices(&self, prim: &Value, count: usize, strip: bool, here: &str) -> Result<Vec<u16>> {
        let doc = self.doc;
        let indices = match index(prim.get("indices")) {
            Some(a) => {
                let raw = doc.accessor(a, &["SCALAR"], MAX_INDICES, &format!("{here}, indices"))?;
                if !matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT | COMPONENT_UNSIGNED_INT) {
                    return Err(reject(format!("{here}: indices must be u8, u16, or u32")));
                }
                (0..raw.count)
                    .map(|i| {
                        raw.uint(i, 0)
                            .filter(|&v| (v as usize) < count)
                            .and_then(|v| u16::try_from(v).ok())
                            .ok_or_else(|| reject(format!("{here}: index {i} points outside the {count} vertices")))
                    })
                    .collect::<Result<Vec<u16>>>()?
            }
            None if prim.get("indices").is_some() => return Err(reject(format!("{here}: invalid `indices`"))),
            None => (0..count).map(|i| i as u16).collect(),
        };
        if indices.len() < 3 || (!strip && indices.len() % 3 != 0) {
            return Err(reject(format!(
                "{here}: {} indices; {} ",
                indices.len(),
                if strip {
                    "a TRIANGLE_STRIP requires at least 3"
                } else {
                    "TRIANGLES requires a multiple of 3 (and at least 3)"
                }
            )));
        }
        Ok(indices)
    }
}

/// The material of a primitive without one: a plain white one, added on first use.
fn default_material(materials: &mut Vec<MatOut>) -> usize {
    if let Some(at) = materials.iter().position(|m| m.name == "default") {
        return at;
    }
    materials.push(MatOut { name: "default".to_owned(), rgba: [1.0; 4], texture: None, osaka: Map::new() });
    materials.len() - 1
}

/// §6.1: `skinned` with `JOINTS_0`, `room` with `COLOR_0` and no texture, else `static`; `extras.openosaka.shader` wins.
pub(super) fn infer_shader(material: &mut MatOut, usage: Usage) -> Result<()> {
    if material.osaka.contains_key("shader") {
        return Ok(());
    }
    if usage.skinned != 0 && usage.skinned != usage.uses {
        return Err(reject(format!(
            "material `{}` is used by primitives both with and without JOINTS_0; split it into separate materials",
            material.name
        )));
    }
    let shader = if usage.skinned != 0 {
        "skinned"
    } else if usage.uses != 0 && usage.coloured == usage.uses && material.texture.is_none() {
        "room"
    } else {
        "static"
    };
    material.osaka.insert("shader".to_owned(), json!(shader));
    Ok(())
}

/// Area-weighted vertex normals (vertex order kept); a vertex no triangle reaches faces +Y.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u16], strip: bool) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f64; 3]; positions.len()];
    let mut add = |a: u16, b: u16, c: u16| {
        let at = |i: u16| positions.get(usize::from(i)).map(|p| p.map(f64::from));
        let (Some(pa), Some(pb), Some(pc)) = (at(a), at(b), at(c)) else { return };
        let (u, v) = ([pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]], [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in [a, b, c] {
            if let Some(sum) = sums.get_mut(usize::from(i)) {
                for k in 0..3 {
                    sum[k] += cross[k];
                }
            }
        }
    };
    if strip {
        for (n, w) in indices.windows(3).enumerate() {
            if n % 2 == 0 {
                add(w[0], w[1], w[2]);
            } else {
                add(w[1], w[0], w[2]);
            }
        }
    } else {
        for t in indices.as_chunks::<3>().0 {
            add(t[0], t[1], t[2]);
        }
    }
    sums.into_iter()
        .map(|s| {
            let length = s.iter().map(|c| c * c).sum::<f64>().sqrt();
            if length.is_finite() && length > 1e-20 {
                [(s[0] / length) as f32, (s[1] / length) as f32, (s[2] / length) as f32]
            } else {
                [0.0, 1.0, 0.0]
            }
        })
        .collect()
}
