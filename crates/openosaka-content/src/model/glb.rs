//! The GLB container and the bounds-checked reads of its JSON: chunk parsing, accessor elements and fixed-size arrays.
use crate::{ContentError, Result};
use serde_json::Value;

pub(super) const UNSIGNED_SHORT: u32 = 5123;
pub(crate) const FLOAT: u32 = 5126;
/// Bytes before a GLB's first chunk payload: the 12-byte file header plus the 8-byte JSON chunk header (glTF 2.0).
const GLB_HEADER_LEN: usize = 20;

pub(crate) fn parse_glb_chunks<'a>(label: &str, bytes: &'a [u8]) -> Result<(Value, &'a [u8])> {
    if bytes.len() < GLB_HEADER_LEN || &bytes[0..4] != b"glTF" {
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
    let json_end = GLB_HEADER_LEN
        .checked_add(json_len)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| ContentError::Format(format!("{label}: JSON chunk exceeds GLB bounds")))?;
    let json: Value = serde_json::from_slice(&bytes[GLB_HEADER_LEN..json_end])
        .map_err(|e| ContentError::Format(format!("{label}: invalid GLB JSON: {e}")))?;

    let rest = &bytes[json_end..];
    let bin = if rest.is_empty() {
        &[][..]
    } else {
        if rest.len() < 8 || &rest[4..8] != b"BIN\0" {
            return Err(ContentError::Format(format!("{label}: invalid BIN chunk header")));
        }
        let bin_len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if 8usize.checked_add(bin_len) != Some(rest.len()) {
            return Err(ContentError::Format(format!(
                "{label}: BIN chunk length {bin_len} does not match remaining {} bytes",
                rest.len() - 8
            )));
        }
        &rest[8..]
    };
    Ok((json, bin))
}

pub(crate) fn read_accessor_elements<'a>(
    label: &str,
    json: &Value,
    bin: &'a [u8],
    accessor_idx: usize,
    expected_type: &str,
    expected_component: u32,
) -> Result<Vec<&'a [u8]>> {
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
        UNSIGNED_SHORT => 2usize,
        FLOAT => 4,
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
    let view_offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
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
    let stride = view.get("byteStride").and_then(Value::as_u64).map_or(elem_size, |s| s as usize);
    if stride < elem_size {
        return Err(ContentError::Format(format!(
            "{label}: bufferView {view_idx} byteStride {stride} < element size {elem_size}"
        )));
    }
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let start = view_offset
        .checked_add(acc_offset)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} offset overflow")))?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let span = (count - 1)
        .checked_mul(stride)
        .and_then(|s| s.checked_add(elem_size))
        .and_then(|s| start.checked_add(s))
        .filter(|&end| end <= view_end)
        .ok_or_else(|| {
            ContentError::Format(format!("{label}: accessor {accessor_idx} span exceeds bufferView {view_idx}"))
        })?;
    let _ = span;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = start + i * stride;
        out.push(&bin[off..off + elem_size]);
    }
    Ok(out)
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

pub(super) fn f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

pub(super) fn u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
