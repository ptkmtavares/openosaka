//! Helpers of the `anim` tests shared by the tier-1 and tier-2 cases.
use serde_json::Value;

pub(crate) struct Glb {
    pub(crate) json: Value,
    pub(crate) bin: Vec<u8>,
}

pub(crate) fn parse_glb(bytes: &[u8]) -> Glb {
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json = serde_json::from_slice(&bytes[20..20 + json_len]).expect("JSON chunk");
    let rest = &bytes[20 + json_len..];
    let bin = if rest.is_empty() { Vec::new() } else { rest[8..].to_vec() };
    Glb { json, bin }
}

impl Glb {
    /// Floats of an accessor, `components` per element.
    pub(crate) fn floats(&self, accessor: usize) -> (Vec<f32>, usize) {
        let a = &self.json["accessors"][accessor];
        let components = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC3" => 3,
            "VEC4" => 4,
            other => panic!("accessor type {other}"),
        };
        assert_eq!(a["componentType"], 5126);
        let view = &self.json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let count = a["count"].as_u64().unwrap() as usize;
        let values = self.bin[start..start + count * components * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        (values, components)
    }

    pub(crate) fn animation(&self) -> &Value {
        &self.json["animations"][0]
    }

    pub(crate) fn tracks(&self) -> &[Value] {
        self.json["extensions"]["OPENOSAKA_scalar_tracks"]["tracks"].as_array().unwrap()
    }
}
