//! The GLB container and the bounds-checked reads of its JSON: chunk parsing, accessor elements and fixed-size arrays.
use crate::{ContentError, Result};
use openosaka_core::bytes::ByteReader;
use serde_json::Value;

/// glTF unsigned 16-bit accessor component type.
pub const UNSIGNED_SHORT: u32 = 5123;
/// glTF floating-point accessor component type.
pub const FLOAT: u32 = 5126;
/// glTF vertex buffer target.
pub const ARRAY_BUFFER: u32 = 34962;
/// glTF index buffer target.
pub const ELEMENT_ARRAY_BUFFER: u32 = 34963;
/// Length of the GLB file header.
pub const GLB_HEADER_LEN: usize = 12;
/// Length of a GLB chunk header.
pub const GLB_CHUNK_HEADER_LEN: usize = 8;
/// Byte offset of the first JSON chunk's payload.
const JSON_CHUNK_DATA: usize = GLB_HEADER_LEN + GLB_CHUNK_HEADER_LEN;

/// Parses the JSON and optional binary chunk of a GLB.
pub fn parse_glb_chunks<'a>(label: &str, bytes: &'a [u8]) -> Result<(Value, &'a [u8])> {
    parse_glb_chunks_with_extra_chunks(label, bytes, false)
}

/// Parses a GLB, optionally ignoring unknown and duplicate chunks after the JSON chunk.
pub fn parse_glb_chunks_with_extra_chunks<'a>(
    label: &str,
    bytes: &'a [u8],
    allow_extra: bool,
) -> Result<(Value, &'a [u8])> {
    if bytes.len() < JSON_CHUNK_DATA || &bytes[0..4] != b"glTF" {
        return Err(ContentError::Format(format!("{label}: invalid GLB magic")));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(ContentError::Format(format!("{label}: unsupported GLB version {version}")));
    }
    let total_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if total_len != bytes.len() {
        return Err(ContentError::Format(format!(
            "{label}: GLB header length {total_len} != byte length {}",
            bytes.len()
        )));
    }
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if &bytes[16..20] != b"JSON" {
        return Err(ContentError::Format(format!("{label}: first GLB chunk is not JSON")));
    }
    let json_end = JSON_CHUNK_DATA
        .checked_add(json_len)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| ContentError::Format(format!("{label}: JSON chunk exceeds GLB bounds")))?;
    let json: Value = serde_json::from_slice(&bytes[JSON_CHUNK_DATA..json_end])
        .map_err(|e| ContentError::Format(format!("{label}: invalid GLB JSON: {e}")))?;

    let mut rest = &bytes[json_end..];
    let mut bin = None;
    while !rest.is_empty() {
        if rest.len() < GLB_CHUNK_HEADER_LEN {
            return Err(ContentError::Format(format!("{label}: invalid chunk header")));
        }
        let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let end = GLB_CHUNK_HEADER_LEN
            .checked_add(len)
            .filter(|&end| end <= rest.len())
            .ok_or_else(|| ContentError::Format(format!("{label}: chunk exceeds GLB bounds")))?;
        if &rest[4..8] == b"BIN\0" && bin.is_none() {
            bin = Some(&rest[GLB_CHUNK_HEADER_LEN..end]);
        } else if !allow_extra {
            let kind = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
            let message = if &rest[4..8] == b"BIN\0" {
                "duplicate BIN chunk".to_owned()
            } else {
                format!("unknown chunk type 0x{kind:08x}")
            };
            return Err(ContentError::Format(format!("{label}: {message}")));
        }
        rest = &rest[end..];
    }
    let bin = bin.unwrap_or_default();
    Ok((json, bin))
}

/// Bounds-checked, borrowed elements of a strided glTF accessor.
pub struct AccessorElements<'a> {
    data: &'a [u8],
    start: usize,
    stride: usize,
    size: usize,
    count: usize,
}

impl<'a> AccessorElements<'a> {
    /// Number of elements in the accessor.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the accessor has no elements.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns one element without copying.
    pub fn get(&self, index: usize) -> Option<&'a [u8]> {
        if index >= self.count {
            return None;
        }
        let start = self.start + index * self.stride;
        self.data.get(start..start + self.size)
    }

    /// All elements as one slice when they are tightly packed.
    pub fn contiguous(&self) -> Option<&'a [u8]> {
        if self.stride != self.size {
            return None;
        }
        self.data.get(self.start..self.start.checked_add(self.count.checked_mul(self.size)?)?)
    }

    /// Visits elements in accessor order without allocating.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &'a [u8]> + '_ {
        (0..self.count).map(|index| {
            let start = self.start + index * self.stride;
            &self.data[start..start + self.size]
        })
    }
}

impl std::ops::Index<usize> for AccessorElements<'_> {
    type Output = [u8];

    #[expect(clippy::expect_used, reason = "indexing explicitly requires an in-range index")]
    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("accessor index out of bounds")
    }
}

/// Reads an optional non-negative integer without treating malformed values as absent.
pub(super) fn optional_index(label: &str, value: &Value, key: &str) -> Result<Option<usize>> {
    value
        .get(key)
        .map(|field| {
            field
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| ContentError::Format(format!("{label}: invalid {key}")))
        })
        .transpose()
}

/// Reads a borrowed accessor; `packed_scalar` ignores the view stride for scalar model indices.
pub fn read_accessor_elements<'a>(
    label: &str,
    json: &Value,
    bin: &'a [u8],
    accessor_idx: usize,
    expected_type: &str,
    expected_component: u32,
    packed_scalar: bool,
) -> Result<AccessorElements<'a>> {
    let accessors = json["accessors"]
        .as_array()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing accessors array")))?;
    let acc = accessors
        .get(accessor_idx)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} out of bounds")))?;
    let kind = acc["type"]
        .as_str()
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing type")))?;
    if kind != expected_type {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has type {kind:?}, expected {expected_type:?}"
        )));
    }
    let comp_type = acc["componentType"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing componentType")))?;
    if comp_type != expected_component {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has componentType {comp_type}, expected {expected_component}"
        )));
    }
    let components = match kind {
        "SCALAR" => 1usize,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => {
            return Err(ContentError::Format(format!("{label}: unsupported accessor type {kind:?}")));
        }
    };
    let comp_width = match comp_type {
        5120 | 5121 => 1usize,
        5122 | UNSIGNED_SHORT => 2,
        5125 | FLOAT => 4,
        _ => {
            return Err(ContentError::Format(format!("{label}: unsupported componentType {comp_type}")));
        }
    };
    let elem_size = components * comp_width;
    let count = acc["count"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing count")))?;
    let view_idx = acc["bufferView"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing bufferView")))?;
    let views = json["bufferViews"]
        .as_array()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing bufferViews array")))?;
    let view = views
        .get(view_idx)
        .ok_or_else(|| ContentError::Format(format!("{label}: bufferView {view_idx} out of bounds")))?;
    let view_offset = optional_index(label, view, "byteOffset")?.unwrap_or(0);
    let view_len = view["byteLength"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: bufferView {view_idx} missing byteLength")))?;
    let view_end = view_offset.checked_add(view_len).filter(|&end| end <= bin.len()).ok_or_else(|| {
        ContentError::Format(format!(
            "{label}: bufferView {view_idx} ({view_offset}..+{view_len}) exceeds BIN ({})",
            bin.len()
        ))
    })?;
    let declared_stride = optional_index(label, view, "byteStride")?;
    let stride = if packed_scalar && kind == "SCALAR" { elem_size } else { declared_stride.unwrap_or(elem_size) };
    if stride < elem_size {
        return Err(ContentError::Format(format!(
            "{label}: bufferView {view_idx} byteStride {stride} < element size {elem_size}"
        )));
    }
    let acc_offset = optional_index(label, acc, "byteOffset")?.unwrap_or(0);
    let start = view_offset
        .checked_add(acc_offset)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} offset overflow")))?;
    if count == 0 {
        return Ok(AccessorElements { data: bin, start, stride, size: elem_size, count });
    }
    (count - 1)
        .checked_mul(stride)
        .and_then(|s| s.checked_add(elem_size))
        .and_then(|s| start.checked_add(s))
        .filter(|&end| end <= view_end)
        .ok_or_else(|| {
            ContentError::Format(format!("{label}: accessor {accessor_idx} span exceeds bufferView {view_idx}"))
        })?;
    Ok(AccessorElements { data: bin, start, stride, size: elem_size, count })
}

pub(super) fn parse_f32_array<const N: usize>(label: &str, val: &Value) -> Result<[f32; N]> {
    let arr = val.as_array().ok_or_else(|| ContentError::Format(format!("{label}: expected array of {N} floats")))?;
    if arr.len() != N {
        return Err(ContentError::Format(format!("{label}: expected {N} floats, found {}", arr.len())));
    }
    let mut out = [0.0f32; N];
    for (slot, item) in out.iter_mut().zip(arr) {
        let f =
            item.as_f64().ok_or_else(|| ContentError::Format(format!("{label}: non-number in float array")))? as f32;
        if !f.is_finite() {
            return Err(ContentError::Format(format!("{label}: non-finite float")));
        }
        *slot = f;
    }
    Ok(out)
}

#[expect(clippy::expect_used, reason = "element width and component offset are validated by the caller")]
pub(super) fn f32_le(bytes: &[u8], offset: usize) -> f32 {
    ByteReader::new(&bytes[offset..]).f32_le().expect("validated accessor element")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn optional_accessor_offsets_and_stride_reject_malformed_values() {
        for (section, key) in
            [("bufferViews", "byteOffset"), ("bufferViews", "byteStride"), ("accessors", "byteOffset")]
        {
            for bad in [json!(-1), json!(1.5), json!("1"), json!(null)] {
                let mut document = json!({
                    "bufferViews": [{"byteLength": 4}],
                    "accessors": [{"bufferView": 0, "componentType": 5126, "count": 1, "type": "SCALAR"}]
                });
                document[section][0][key] = bad;
                assert!(
                    read_accessor_elements("test", &document, &[0; 4], 0, "SCALAR", FLOAT, false).is_err(),
                    "{section}.{key}"
                );
            }
        }
    }

    #[test]
    fn strict_reader_reports_duplicate_and_unknown_chunks() {
        let make = |kinds: &[[u8; 4]]| {
            let mut bytes = b"glTF".to_vec();
            bytes.extend_from_slice(&2u32.to_le_bytes());
            bytes.extend_from_slice(&(24u32 + 8 * kinds.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&4u32.to_le_bytes());
            bytes.extend_from_slice(b"JSON{}  ");
            for kind in kinds {
                bytes.extend_from_slice(&0u32.to_le_bytes());
                bytes.extend_from_slice(kind);
            }
            bytes
        };
        for (kinds, expected) in
            [(vec![*b"BIN\0", *b"BIN\0"], "duplicate BIN chunk"), (vec![*b"WHAT"], "unknown chunk type")]
        {
            let error = parse_glb_chunks("test", &make(&kinds)).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
