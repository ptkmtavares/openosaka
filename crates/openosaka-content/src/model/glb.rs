//! The GLB container and the bounds-checked reads of its JSON: chunk parsing, accessor elements and fixed-size arrays.
use crate::{ContentError, Result};
use openosaka_core::bytes::ByteReader;
use serde::Deserialize;
use serde_json::Value;
use std::fmt::Display;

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
    parse_glb_chunks_with(label, bytes, ChunkPolicy::Strict)
}

/// How a GLB reader treats the chunks after the JSON chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkPolicy {
    /// At most one `BIN` chunk and nothing else.
    Strict,
    /// Unknown and duplicate chunks are skipped.
    IgnoreExtra,
}

/// Element shape of an accessor (the glTF `type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessorType {
    /// One component.
    Scalar,
    /// Two components.
    Vec2,
    /// Three components.
    Vec3,
    /// Four components.
    Vec4,
    /// A 4x4 matrix, sixteen components.
    Mat4,
}

impl AccessorType {
    /// The glTF `type` string.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scalar => "SCALAR",
            Self::Vec2 => "VEC2",
            Self::Vec3 => "VEC3",
            Self::Vec4 => "VEC4",
            Self::Mat4 => "MAT4",
        }
    }

    /// The shape named by a glTF `type` string, when this reader supports it.
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Scalar, Self::Vec2, Self::Vec3, Self::Vec4, Self::Mat4].into_iter().find(|kind| kind.name() == name)
    }

    /// Components per element.
    pub const fn components(self) -> usize {
        match self {
            Self::Scalar => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 => 4,
            Self::Mat4 => 16,
        }
    }
}

/// Component type of an accessor (the glTF `componentType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentType {
    /// Signed 8-bit integer.
    Byte,
    /// Unsigned 8-bit integer.
    UnsignedByte,
    /// Signed 16-bit integer.
    Short,
    /// Unsigned 16-bit integer.
    UnsignedShort,
    /// Unsigned 32-bit integer.
    UnsignedInt,
    /// 32-bit float.
    Float,
}

impl ComponentType {
    /// The glTF `componentType` code.
    pub const fn code(self) -> u32 {
        match self {
            Self::Byte => 5120,
            Self::UnsignedByte => 5121,
            Self::Short => 5122,
            Self::UnsignedShort => UNSIGNED_SHORT,
            Self::UnsignedInt => 5125,
            Self::Float => FLOAT,
        }
    }

    /// The component type with glTF `componentType` code `code`.
    pub fn from_code(code: u32) -> Option<Self> {
        [Self::Byte, Self::UnsignedByte, Self::Short, Self::UnsignedShort, Self::UnsignedInt, Self::Float]
            .into_iter()
            .find(|component| component.code() == code)
    }

    /// Bytes per component.
    pub const fn width(self) -> usize {
        match self {
            Self::Byte | Self::UnsignedByte => 1,
            Self::Short | Self::UnsignedShort => 2,
            Self::UnsignedInt | Self::Float => 4,
        }
    }
}

/// What an accessor must be to be read: its shape and component type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessorRequest {
    /// Required element shape.
    pub kind: AccessorType,
    /// Required component type.
    pub component: ComponentType,
    /// Scalar model indices ignore the buffer view's stride.
    pub packed_scalar: bool,
}

impl AccessorRequest {
    /// A request that honours the buffer view's stride.
    pub const fn new(kind: AccessorType, component: ComponentType) -> Self {
        Self { kind, component, packed_scalar: false }
    }

    /// The same request, ignoring the buffer view's stride of a scalar accessor.
    pub const fn packed(self) -> Self {
        Self { packed_scalar: true, ..self }
    }
}

/// Parses a GLB, with `policy` for the chunks after the JSON chunk.
pub fn parse_glb_chunks_with<'a>(label: &str, bytes: &'a [u8], policy: ChunkPolicy) -> Result<(Value, &'a [u8])> {
    let (json, bin) = split_glb(label, bytes, policy)?;
    Ok((parse_json(label, json)?, bin))
}

/// Deserializes a GLB's JSON chunk, borrowing its strings from the chunk where the target type asks for that.
pub(crate) fn parse_json<'a, T: Deserialize<'a>>(label: &str, json: &'a [u8]) -> Result<T> {
    serde_json::from_slice(json).map_err(|e| ContentError::Format(format!("{label}: invalid GLB JSON: {e}")))
}

/// Splits a GLB into its JSON chunk and its binary chunk (empty without one), checking the container.
pub(crate) fn split_glb<'a>(label: &str, bytes: &'a [u8], policy: ChunkPolicy) -> Result<(&'a [u8], &'a [u8])> {
    let allow_extra = policy == ChunkPolicy::IgnoreExtra;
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
    Ok((&bytes[JSON_CHUNK_DATA..json_end], bin.unwrap_or_default()))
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

/// Where an accessor's elements lie: its own fields and those of its buffer view, as the document states them.
pub(crate) struct AccessorSpan {
    pub(crate) count: usize,
    pub(crate) view: usize,
    pub(crate) view_offset: usize,
    pub(crate) view_len: usize,
    pub(crate) view_stride: Option<usize>,
    pub(crate) offset: usize,
}

/// Refuses an accessor whose `type` or `componentType` is not the requested one.
pub(crate) fn check_accessor_type(
    label: impl Display + Copy,
    accessor_idx: usize,
    kind: Option<&str>,
    component: Option<u32>,
    request: AccessorRequest,
) -> Result<()> {
    let kind = kind.ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing type")))?;
    if kind != request.kind.name() {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has type {kind:?}, expected {:?}",
            request.kind.name()
        )));
    }
    let component = component
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing componentType")))?;
    if component != request.component.code() {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has componentType {component}, expected {}",
            request.component.code()
        )));
    }
    Ok(())
}

impl AccessorSpan {
    /// The elements of this accessor in `bin`, after checking that they lie inside their buffer view and the chunk.
    /// The accessor's type is [`check_accessor_type`]'s to check.
    pub(crate) fn elements<'a>(
        self,
        label: impl Display + Copy,
        bin: &'a [u8],
        accessor_idx: usize,
        request: AccessorRequest,
    ) -> Result<AccessorElements<'a>> {
        let Self { count, view: view_idx, view_offset, view_len, view_stride, offset: acc_offset } = self;
        let elem_size = request.kind.components() * request.component.width();
        let view_end = view_offset.checked_add(view_len).filter(|&end| end <= bin.len()).ok_or_else(|| {
            ContentError::Format(format!(
                "{label}: bufferView {view_idx} ({view_offset}..+{view_len}) exceeds BIN ({})",
                bin.len()
            ))
        })?;
        let stride = if request.packed_scalar && request.kind == AccessorType::Scalar {
            elem_size
        } else {
            view_stride.unwrap_or(elem_size)
        };
        if stride < elem_size {
            return Err(ContentError::Format(format!(
                "{label}: bufferView {view_idx} byteStride {stride} < element size {elem_size}"
            )));
        }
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
}

/// Reads a borrowed accessor that must match `request`.
pub fn read_accessor_elements<'a>(
    label: &str,
    json: &Value,
    bin: &'a [u8],
    accessor_idx: usize,
    request: AccessorRequest,
) -> Result<AccessorElements<'a>> {
    let accessors = json["accessors"]
        .as_array()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing accessors array")))?;
    let acc = accessors
        .get(accessor_idx)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} out of bounds")))?;
    let component = acc["componentType"].as_u64().and_then(|v| u32::try_from(v).ok());
    check_accessor_type(label, accessor_idx, acc["type"].as_str(), component, request)?;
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
    let span = AccessorSpan {
        count,
        view: view_idx,
        view_offset: optional_index(label, view, "byteOffset")?.unwrap_or(0),
        view_len: view["byteLength"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| ContentError::Format(format!("{label}: bufferView {view_idx} missing byteLength")))?,
        view_stride: optional_index(label, view, "byteStride")?,
        offset: optional_index(label, acc, "byteOffset")?.unwrap_or(0),
    };
    span.elements(label, bin, accessor_idx, request)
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
                    read_accessor_elements(
                        "test",
                        &document,
                        &[0; 4],
                        0,
                        AccessorRequest::new(AccessorType::Scalar, ComponentType::Float)
                    )
                    .is_err(),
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
