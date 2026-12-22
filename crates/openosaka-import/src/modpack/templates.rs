//! `mod init --template item|behavior`: projects that build and play as written, made of shapes and sounds computed
//! here so that no file of the original game is copied into the repository.

use super::author::{blip, manifest, write_project};
use super::clip::compile_bytes;
use super::reject;
use crate::Result;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

/// Where the starter item stands, in room units: clear floor between the TV stand and the bed, outside the part of the
/// floor the actor strolls over.
const ITEM_SPOT: [f32; 3] = [200.0, 0.0, -60.0];
/// Half width and half height of the starter item's fruit, in room units (the actor is about 150 tall).
const FRUIT_RADIUS: [f32; 2] = [20.0, 16.0];
/// Rings from pole to pole and sectors around the fruit.
const FRUIT_DIVISIONS: [u16; 2] = [10, 20];
/// The shop's plate image, the size of the game's own cards.
const CARD_SIZE: [u32; 2] = [256, 64];
/// The menu's sticker.
const STICKER_SIZE: u32 = 128;
/// Screen pixels per dot of the card's lettering.
const DOT: u32 = 5;
/// `5`, `0` and the yen sign, 7 dots wide and 7 high, one bit per dot: the starter price on the card.
const FIVE: [u8; 7] = [0b011_1110, 0b010_0000, 0b011_1100, 0b000_0010, 0b000_0010, 0b010_0010, 0b001_1100];
const ZERO: [u8; 7] = [0b001_1100, 0b010_0010, 0b010_0010, 0b010_0010, 0b010_0010, 0b010_0010, 0b001_1100];
const YEN: [u8; 7] = [0b111_1111, 0b100_1001, 0b100_1001, 0b111_1111, 0b100_0001, 0b100_0001, 0b100_0011];

/// The clip file of the starter behaviour: she dozes off on her feet, catches herself and looks around.
const DOZE: &str = r#"{ "period": 240, "base": "osakaStand01@0",
  "nodes": {
    "spine1": { "rx": [[0, -1], [30, -1], [132, 9], [142, -6], [185, -1]] },
    "head": {
      "rx": [[0, 0], [30, 0], [132, 32], [142, -14], [160, -6], [185, 0]],
      "ry": [[0, 0], [155, 0], [170, 34], [185, 34], [205, -34], [215, -34], [232, 0]]
    }
  },
  "textures": {
    "osaka_face": {
      "face": [[0, 1], [40, 1], [40, 7], [90, 7], [90, 2], [136, 2], [136, 4], [190, 4], [190, 5], [222, 5], [222, 1]]
    }
  }
}
"#;
/// The frame of [`DOZE`] where her head snaps back up.
const SNAP_FRAME: u32 = 138;

/// Creates a project with a room item the TV shop sells: rules, a model, the shop's card and the menu's sticker.
///
/// # Errors
///
/// `id` is not a mod id, `directory` exists, or a file cannot be written.
pub fn init_item(id: &str, directory: &Path) -> Result<()> {
    let manifest = manifest(id)?;
    let upper = id.to_ascii_uppercase().replace('-', "_");
    let rules = format!(
        r#"-- A thing for the room. The TV shop offers it in the evening, and the room shows it once she owns it.
-- The card textures/TV_ITEM_{upper}.png has the price painted on it: redraw it when you change the price.
data:extend {{
  {{ type = "item", name = "{id}", class = "room", price = 500 }},
  {{ type = "item_model", name = "{id}", model = "{upper}", element = "{id}_root" }},
  {{ type = "shop_card", name = "{id}", texture = "TV_ITEM_{upper}" }},
}}
"#
    );
    let [x, y, z] = ITEM_SPOT;
    let readme = format!(
        r#"# {id}

A giant mikan for the floor of the room, sold by the TV shop for 500 yen.

See it, then buy it in a test save:

    openosaka mod add .
    openosaka debug preview --item {id} --out preview

## Make it yours

- `rules/item.luau`: the price. Base items and other mods use other names; keep `{id}` for yours.
- `models/{upper}.glb`: export your own model over it. The shop shows the node whose name ends in `Handling` and
  turns it around; the room puts the model where its nodes place it. The starter stands at x {x}, y {y}, z {z} in
  room units (1 Blender unit, with +Z up, is 1 room unit). Keep the node names, `{id}Root` above `{id}Init` above
  `{id}Handling`, move `{id}Init` to move the item, and parent your meshes to `{id}Handling`.
- `textures/TV_ITEM_{upper}.png`: {card_width} by {card_height} pixels, white name and price on a transparent
  background.
- `ui/sticker_{id}.png`: {sticker} by {sticker} pixels, the item on the menu's shelf.

Export from Blender with the script (run it with `blender -b file.blend --python-exit-code 1 --python export.py`):

```python
import bpy

bpy.ops.export_scene.gltf(
    filepath="models/{upper}.glb",
    export_format="GLB",
    export_yup=True,
    export_apply=True,
    export_extras=True,
    export_animations=False,
)
```

After an edit, `openosaka mod build {id}` converts the installed copy again; `openosaka mod update .` copies this
folder over it first.
"#,
        card_width = CARD_SIZE[0],
        card_height = CARD_SIZE[1],
        sticker = STICKER_SIZE,
    );
    write_project(
        directory,
        &[
            manifest,
            ("rules/item.luau".into(), rules.into_bytes()),
            (format!("models/{upper}.glb"), fruit_model(id)?),
            (format!("textures/TV_ITEM_{upper}.png"), card()?),
            (format!("ui/sticker_{id}.png"), sticker()?),
            ("README.md".into(), readme.into_bytes()),
        ],
    )
}

/// Creates a project with a behaviour: she dozes off on her feet and wakes with a start. It has a clip compiled from a
/// clip file over her standing pose, a face change, a sound on an animation marker and the chance to be picked.
///
/// # Errors
///
/// `id` is not a mod id, the content does not open, `directory` exists, or a file cannot be written.
pub fn init_behavior(content_dir: &Path, mods_dir: &Path, id: &str, directory: &Path) -> Result<()> {
    let manifest = manifest(id)?;
    let clip = format!("{id}Doze");
    let source: Value = serde_json::from_str(DOZE).map_err(|e| reject(e.to_string()))?;
    let compiled = compile_bytes(content_dir, mods_dir, &source, &clip, &HashSet::new())?;
    let rules = format!(
        r#"-- She dozes off on her feet, catches herself and looks around as if nothing had happened.
data:extend {{
  {{ type = "action", name = "{id}:doze", kind = "clip", group = "{clip}", zero_root = false }},
  {{ type = "script", name = "{id}:doze", run = function(a)
    a.cue("{id}:doze")
  end }},
  -- One of the things she does when nothing is queued. A higher weight makes it more frequent.
  {{ type = "choice_record", name = "{id}:doze", stage = "fallback_awake", key = "{id}:doze", weight = 10 }},

  -- A blip on the frame where her head comes back up.
  {{ type = "audio_event", name = "{id}:blip", sound = "openosaka-mod/{id}/blip", trigger = "manual" }},
  {{ type = "animation_marker", name = "{id}:snap", clip = "{clip}", frame = {SNAP_FRAME} }},
  {{ type = "script", name = "{id}:startle", run = function(a)
    a.sound("{id}:blip")
  end }},
  {{ type = "marker_script", name = "{id}:snap", marker = "{id}:snap", script = "{id}:startle" }},
}}
"#
    );
    let readme = format!(
        r#"# {id}

She dozes off on her feet and wakes with a start.

See it:

    openosaka mod add .
    openosaka debug preview --script {id}:doze --out preview

## Make it yours

- `rules/doze.luau`: when it happens, how often, and what else the script does.
- `doze.clip.json`: the motion and the face. After editing it, compile it again and update the installed mod:

      openosaka mod clip compile doze.clip.json anims/{clip}.glb
      openosaka mod update .

- `sounds/openosaka-mod/{id}/blip.wav`: the sound of the start.

The compiled clip holds her standing pose, which comes from the game you imported.
"#
    );
    write_project(
        directory,
        &[
            manifest,
            ("rules/doze.luau".into(), rules.into_bytes()),
            ("doze.clip.json".into(), DOZE.as_bytes().to_vec()),
            (format!("anims/{clip}.glb"), compiled.bytes),
            (format!("sounds/openosaka-mod/{id}/blip.wav"), blip(990.0)?),
            ("README.md".into(), readme.into_bytes()),
        ],
    )
}

/// A squashed sphere with a leaf, under `<id>Root > <id>Init > <id>Handling`.
fn fruit_model(id: &str) -> Result<Vec<u8>> {
    let [rings, sectors] = FRUIT_DIVISIONS;
    let [wide, high] = FRUIT_RADIUS;
    let mut fruit = Mesh::default();
    for ring in 0..=rings {
        let (sin, cos) = (std::f32::consts::PI * f32::from(ring) / f32::from(rings)).sin_cos();
        for sector in 0..sectors {
            let (z, x) = (std::f32::consts::TAU * f32::from(sector) / f32::from(sectors)).sin_cos();
            fruit.positions.push([wide * sin * x, high + high * cos, wide * sin * z]);
        }
    }
    for ring in 0..rings {
        for sector in 0..sectors {
            let next = (sector + 1) % sectors;
            let (a, b) = (ring * sectors + sector, ring * sectors + next);
            let (c, d) = (a + sectors, b + sectors);
            // Counterclockwise seen from outside.
            fruit.indices.extend([a, b, c, b, d, c]);
        }
    }
    let top = 2.0 * high;
    let leaf = Mesh {
        positions: vec![[0.0, top, 0.0], [7.0, top + 5.0, -6.0], [15.0, top + 2.0, 0.0], [7.0, top + 5.0, 6.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
    };
    glb_of(id, &[(fruit, "peel", [1.0, 0.5, 0.05, 1.0]), (leaf, "leaf", [0.2, 0.5, 0.12, 1.0])])
}

#[derive(Default)]
struct Mesh {
    positions: Vec<[f32; 3]>,
    indices: Vec<u16>,
}

fn glb_of(id: &str, parts: &[(Mesh, &str, [f32; 4])]) -> Result<Vec<u8>> {
    let mut bin = Vec::new();
    let (mut views, mut accessors, mut primitives, mut materials) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (mesh, name, color) in parts {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for position in &mesh.positions {
            for axis in 0..3 {
                low[axis] = low[axis].min(position[axis]);
                high[axis] = high[axis].max(position[axis]);
            }
        }
        let start = bin.len();
        bin.extend(mesh.positions.iter().flatten().flat_map(|v| v.to_le_bytes()));
        views.push(json!({ "buffer": 0, "byteOffset": start, "byteLength": bin.len() - start }));
        let start = bin.len();
        bin.extend(mesh.indices.iter().flat_map(|v| v.to_le_bytes()));
        views.push(json!({ "buffer": 0, "byteOffset": start, "byteLength": bin.len() - start }));
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        accessors.push(json!({ "bufferView": views.len() - 2, "componentType": 5126, "count": mesh.positions.len(),
                               "type": "VEC3", "min": low, "max": high }));
        accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5123, "count": mesh.indices.len(),
                               "type": "SCALAR" }));
        primitives.push(json!({ "attributes": { "POSITION": accessors.len() - 2 }, "indices": accessors.len() - 1,
                                "material": materials.len() }));
        materials.push(json!({ "name": format!("{id}_{name}"),
                               "pbrMetallicRoughness": { "baseColorFactor": color } }));
    }
    let root = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": views,
        "accessors": accessors,
        "materials": materials,
        "meshes": [{ "primitives": primitives }],
        "nodes": [
            { "name": format!("{id}Root"), "children": [1] },
            { "name": format!("{id}Init"), "translation": ITEM_SPOT, "children": [2] },
            { "name": format!("{id}Handling"), "children": [3] },
            { "name": format!("{id}Shape"), "mesh": 0 },
        ],
        "scenes": [{ "nodes": [0] }],
        "scene": 0,
    });
    crate::model::glb(&root, &bin)
}

/// An RGBA image, drawn by asking `color` for the straight-alpha colour at every pixel.
fn image([width, height]: [u32; 2], color: impl Fn(u32, u32) -> [u8; 4]) -> Result<Vec<u8>> {
    let pixels: Vec<u8> =
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| color(x, y)).collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .map_err(|e| reject(format!("encoding PNG: {e}")))?;
    Ok(bytes)
}

/// The mikan icon centred on `(cx, cy)` with radius `r`: the colour at a pixel, `None` outside it.
fn mikan(x: f32, y: f32, [cx, cy]: [f32; 2], r: f32) -> Option<[u8; 3]> {
    let leaf = ((x - cx - r * 0.35) / (r * 0.45)).powi(2) + ((y - cy + r * 0.95) / (r * 0.2)).powi(2);
    if leaf <= 1.0 {
        return Some([52, 128, 40]);
    }
    let (dx, dy) = ((x - cx) / r, (y - cy) / (r * 0.85));
    (dx * dx + dy * dy <= 1.0).then(|| {
        let shine = (dx + 0.4).powi(2) + (dy + 0.4).powi(2) < 0.06;
        if shine { [255, 214, 140] } else { [250, 138, 16] }
    })
}

/// The shop's plate: the mikan and `500` yen in white.
fn card() -> Result<Vec<u8>> {
    let glyphs = [FIVE, ZERO, ZERO, YEN];
    let (left, top) = (92, (CARD_SIZE[1] - 7 * DOT) / 2);
    image(CARD_SIZE, |x, y| {
        if let Some([r, g, b]) = mikan(x as f32, y as f32, [40.0, 36.0], 24.0) {
            return [r, g, b, 255];
        }
        let lit = x >= left && y >= top && {
            let (column, row) = ((x - left) / DOT, (y - top) / DOT);
            let (glyph, dot) = (column / 8, column % 8);
            row < 7
                && dot < 7
                && glyphs.get(glyph as usize).is_some_and(|glyph| glyph[row as usize] >> (6 - dot) & 1 == 1)
        };
        if lit { [255; 4] } else { [255, 255, 255, 0] }
    })
}

/// The menu's sticker: the mikan with a white die-cut edge.
fn sticker() -> Result<Vec<u8>> {
    let centre = [STICKER_SIZE as f32 / 2.0, STICKER_SIZE as f32 / 2.0 + 6.0];
    image([STICKER_SIZE; 2], |x, y| {
        let (x, y) = (x as f32, y as f32);
        match mikan(x, y, centre, 44.0) {
            Some([r, g, b]) => [r, g, b, 255],
            // White wherever the shape is a few pixels away.
            None if (0..16).any(|step| {
                let (sin, cos) = (std::f32::consts::TAU * step as f32 / 16.0).sin_cos();
                mikan(x + 6.0 * cos, y + 6.0 * sin, centre, 44.0).is_some()
            }) =>
            {
                [255; 4]
            }
            None => [255, 255, 255, 0],
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modpack::check;

    #[test]
    fn the_item_starter_builds_as_written() {
        let scratch = openosaka_testkit::Scratch::new("mod-item-starter");
        let root: &Path = scratch.as_ref();
        let source = root.join("source");
        crate::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
        init_item("nap-item", &source).unwrap();
        let report = check(root, &root.join("mods"), &source, None).expect("the starter item builds");
        for resource in ["models/NAP_ITEM", "textures/TV_ITEM_NAP_ITEM", "ui/sticker_nap-item"] {
            assert!(report.resources.iter().any(|built| built == resource), "{resource}: {:?}", report.resources);
        }
    }
}
