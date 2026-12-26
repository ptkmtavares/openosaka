//! Mod models: a glTF/GLB becomes the GLB the runtime reads, and is proven with the
//! runtime's own `decode_glb_model` + `validate_model`.
//!
//! The runtime's GLB is narrower than glTF: one skin, `u16` indices, `f32` attributes, one vertex layout per shader, a
//! mesh node has no transform of its own (it hangs under a transform node), and a node's rest pose is the nine Euler
//! scalars of `extras.openosaka.rest` (the quaternion is only a preview). This reader takes what a DCC tool writes and
//! produces exactly that:
//!
//! - vertex order is kept (`JOINTS_0` indices keep the input skin's joint order), so cloth indices of
//!   `extras.openosaka.cloth` stay valid; `TRIANGLES` and `TRIANGLE_STRIP` primitives are kept, other modes refused;
//! - indices, weights, joints, colours and UVs of other component types are converted to the runtime's; a missing
//!   `NORMAL` is generated (smooth), a missing `TEXCOORD_0` is zero, a missing index list is the identity;
//! - `extras.openosaka` on the input (what `openosaka-import` writes: `shader`, `source_type`, `cloth`, `extra`, `resource`,
//!   `rest`, `attribute`, `external_bone`, `influences`, `palette`, `geometry`, `asset.extras.openosaka.textures`) is kept;
//!   whatever it leaves out takes a default: `shader` is `skinned` with `JOINTS_0`, `room` with `COLOR_0` and
//!   no texture, else `static`; `influences` is the number of lanes that carry weight (2 to 4);
//! - images (embedded, data URIs or files next to the model) become `textures/<name>` resources of the mod, converted
//!   by [`super::texture_in`]; the model names them;
//! - a file already written by `openosaka-import` (`asset.generator` starting `openosaka-import`) is only validated.
//!
//! The input is a mod's file: indices and offsets are validated before use, and counts are bounded before allocation.
//! Neighbour files (`.bin`, images) are read through a callback that is only handed paths inside the model's own folder.

mod accessor;
mod emit;
mod extras;
pub(super) mod ir;
mod limits;
mod neighbour;
mod nodes;
mod primitive;
mod reader;

use super::anim_in::Gltf;
use super::reject;
use crate::Result;
use ir::Converted;
use openosaka_content::contract::validate_model;
use openosaka_content::model::decode_glb_model;
use openosaka_core::fs::read_bounded;
use reader::read_gltf;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// Largest model file, and the most one buffer or neighbour may be (a mod file is at most this).
pub(super) const MAX_INPUT: u64 = 256 << 20;
/// Reads one neighbour of the model, by a path inside the model's folder (see [`neighbour::neighbour`]).
pub(super) type Files<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>>;
/// Whether every name is a joint of OSAKA's skeleton; asked only when a skinned model other than OSAKA needs it (see
/// [`reader::Reader::nodes`]), so the skeleton is loaded on demand.
pub(super) type OsakaJoints<'a> = &'a dyn Fn(&[String]) -> Result<bool>;

/// Converts the model file `file` (`.glb` or `.gltf`) to the GLB the runtime reads. `name` is the model's
/// resource name (`<MODEL>.meshes` for a mesh patch). `osaka_joints` are the joint
/// names of OSAKA's skeleton: a skin of a model other than OSAKA whose joints are all among them is a garment (its
/// joints are external bones, flagged or not). Neighbours (`.bin`, images) are read from the file's
/// folder and below; a reference to anything else, a link that leaves the folder included, is refused. The textures
/// the model brings are converted for the check but only the GLB is returned: `mod build` writes them as
/// `textures/<name>` resources.
pub fn convert_model(name: &str, file: &Path, osaka_joints: &HashSet<String>) -> Result<Vec<u8>> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let shown = file.display();
    let bytes = read_bounded(file, MAX_INPUT).map_err(|e| reject(format!("{shown}: {e}")))?;
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    let files = |rel: &str| read_beside(dir, rel);
    Ok(convert_bytes(name, &ext, &bytes, &files, &|names| Ok(names.iter().all(|n| osaka_joints.contains(n))))?.glb)
}

/// `rel` (already checked by [`neighbour`]) under `dir`, never through a link that leaves it.
fn read_beside(dir: &Path, rel: &str) -> Result<Vec<u8>> {
    let outside = || reject(format!("`{rel}` points outside the model folder (symbolic link)"));
    let root = dir.canonicalize().map_err(|e| reject(format!("{}: {e}", dir.display())))?;
    let real = root.join(rel).canonicalize().map_err(|e| reject(format!("`{rel}`: {e}")))?;
    if !real.starts_with(&root) {
        return Err(outside());
    }
    if !real.is_file() {
        return Err(reject(format!("`{rel}` is not a file")));
    }
    read_bounded(&real, MAX_INPUT).map_err(|e| reject(format!("`{rel}`: {e}")))
}

/// The conversion on bytes already read. `ext` is lowercase (`glb` or `gltf`).
pub(super) fn convert_bytes(
    name: &str,
    ext: &str,
    bytes: &[u8],
    files: Files,
    osaka_joints: OsakaJoints,
) -> Result<Converted> {
    if bytes.len() as u64 > MAX_INPUT {
        return Err(reject("file exceeds the 256 MiB limit"));
    }
    let model = match ext {
        "glb" | "gltf" => {
            if ext == "glb" && already_runtime_format(bytes) {
                reader::check_extensions(&Gltf::parse(bytes)?.json)?;
                check(name, bytes)?;
                return Ok(Converted { glb: bytes.to_vec(), textures: Vec::new() });
            }
            read_gltf(name, ext == "glb", bytes, files, osaka_joints)?
        }
        other => {
            return Err(reject(format!(
                "unsupported model extension: .{other} (accepted: .glb, .gltf; export the model as glTF/GLB)"
            )));
        }
    };
    let glb = emit::emit(name, &model)?;
    check(name, &glb)?;
    Ok(Converted { glb, textures: model.textures.into_iter().map(|t| (t.logical, t.ktx2)).collect() })
}

/// The runtime's GLB for a model built in memory (the generated ones), proven like a converted file.
pub(super) fn write_model(name: &str, model: &ir::Model) -> Result<Vec<u8>> {
    let glb = emit::emit(name, model)?;
    check(name, &glb)?;
    Ok(glb)
}

/// The runtime's own loader and the model contract.
fn check(name: &str, glb: &[u8]) -> Result<()> {
    let model = decode_glb_model(name, glb).map_err(|e| reject(e.to_string()))?;
    if name.to_ascii_lowercase().ends_with(".meshes") {
        // A patch replaces meshes of another model, so what belongs to nodes would be lost.
        let lost = match (model.physics.is_some(), model.lights.is_empty()) {
            (true, _) => Some("physics"),
            (false, false) => Some("light"),
            (false, true) => None,
        };
        if let Some(lost) = lost {
            return Err(reject(format!(
                "{name}: a mesh patch cannot carry `{lost}` (it is read from the whole model: ship `models/{}.glb`)",
                &name[..name.len() - ".meshes".len()]
            )));
        }
    }
    validate_model(&model).map_err(|e| reject(e.to_string()))
}

/// `openosaka-import` wrote this file (`asset.generator`): it is the runtime's format already.
///
/// The generator string is the file's own claim, so it is trusted only for what the runtime reads as it is: a file whose
/// `extras.openosaka` is a String anywhere (the Blender form, which the runtime loader does not read) goes through the reader
/// like any glTF. The rest is checked by the runtime's own loader and the model contract in [`check`], the same code that reads it
/// when the game runs.
fn already_runtime_format(bytes: &[u8]) -> bool {
    Gltf::parse(bytes).is_ok_and(|g| {
        let says_so = g
            .json
            .pointer("/asset/generator")
            .and_then(Value::as_str)
            .is_some_and(|generator| generator.starts_with("openosaka-import"));
        let is_string = |element: &Value| element.pointer("/extras/openosaka").is_some_and(Value::is_string);
        let any_string =
            |key: &str| g.json.get(key).and_then(Value::as_array).is_some_and(|list| list.iter().any(is_string));
        let primitives_have_one = || {
            g.json.get("meshes").and_then(Value::as_array).is_some_and(|meshes| {
                meshes
                    .iter()
                    .filter_map(|mesh| mesh.get("primitives").and_then(Value::as_array))
                    .any(|prims| prims.iter().any(is_string))
            })
        };
        says_so
            && !is_string(&g.json["asset"])
            && !any_string("materials")
            && !any_string("nodes")
            && !primitives_have_one()
    })
}
