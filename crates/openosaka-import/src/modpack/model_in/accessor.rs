//! The glTF document and its accessors: bounds-checked reads of the buffers, one element at a time.

use super::limits::{MAX_BYTE_STRIDE, MAX_VERTICES};
use crate::Result;
use crate::modpack::anim_in::index;
use crate::modpack::reject;
use serde_json::Value;
use std::borrow::Cow;

pub(super) const ARRAY_BUFFER: u32 = 34962;
pub(super) const ELEMENT_ARRAY_BUFFER: u32 = 34963;
pub(super) const UNSIGNED_SHORT: u32 = 5123;
pub(super) const TRIANGLES: u64 = 4;
pub(super) const TRIANGLE_STRIP: u64 = 5;
/// glTF accessor component types (the OpenGL enum values stored in `componentType`).
pub(super) const COMPONENT_BYTE: u32 = 5120;
pub(super) const COMPONENT_UNSIGNED_BYTE: u32 = 5121;
pub(super) const COMPONENT_SHORT: u32 = 5122;
pub(super) const COMPONENT_UNSIGNED_INT: u32 = 5125;
pub(super) const COMPONENT_FLOAT: u32 = 5126;
/// Divisors that map a normalized integer accessor onto its float range: the largest magnitude of each type.
const UBYTE_NORM: f32 = 255.0;
const BYTE_NORM: f32 = 127.0;
const USHORT_NORM: f32 = 65535.0;
const SHORT_NORM: f32 = 32767.0;

/// One accessor, checked against its view and buffer.
pub(super) struct Raw<'d> {
    data: &'d [u8],
    start: usize,
    stride: usize,
    pub(super) count: usize,
    pub(super) component: u32,
    pub(super) ncomp: usize,
    pub(super) normalized: bool,
}

impl Raw<'_> {
    fn width(&self) -> usize {
        match self.component {
            COMPONENT_BYTE | COMPONENT_UNSIGNED_BYTE => 1,
            COMPONENT_SHORT | UNSIGNED_SHORT => 2,
            // Float and unsigned-int components are four bytes; other component types fall through here.
            _ => crate::model::F32_BYTES,
        }
    }

    /// Component `k` of element `i` as a float (integers: normalized when the accessor says so).
    fn float(&self, i: usize, k: usize) -> Option<f32> {
        let at = i.checked_mul(self.stride)?.checked_add(self.start)?.checked_add(k.checked_mul(self.width())?)?;
        let bytes = self.data.get(at..at.checked_add(self.width())?)?;
        let v = match (self.component, self.normalized) {
            (COMPONENT_FLOAT, _) => return Some(f32::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_UNSIGNED_BYTE, true) => f32::from(bytes[0]) / UBYTE_NORM,
            (COMPONENT_UNSIGNED_BYTE, false) => f32::from(bytes[0]),
            (COMPONENT_BYTE, true) => (f32::from(bytes[0] as i8) / BYTE_NORM).max(-1.0),
            (COMPONENT_BYTE, false) => f32::from(bytes[0] as i8),
            (UNSIGNED_SHORT, true) => f32::from(u16::from_le_bytes(bytes.try_into().ok()?)) / USHORT_NORM,
            (UNSIGNED_SHORT, false) => f32::from(u16::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_SHORT, true) => (f32::from(i16::from_le_bytes(bytes.try_into().ok()?)) / SHORT_NORM).max(-1.0),
            (COMPONENT_SHORT, false) => f32::from(i16::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_UNSIGNED_INT, _) => u32::from_le_bytes(bytes.try_into().ok()?) as f32,
            _ => return None,
        };
        Some(v)
    }

    /// Unsigned component `k` of element `i` (`u8`, `u16` or `u32` accessors).
    pub(super) fn uint(&self, i: usize, k: usize) -> Option<u32> {
        let at = i.checked_mul(self.stride)?.checked_add(self.start)?.checked_add(k.checked_mul(self.width())?)?;
        let bytes = self.data.get(at..at.checked_add(self.width())?)?;
        match self.component {
            COMPONENT_UNSIGNED_BYTE => Some(u32::from(bytes[0])),
            UNSIGNED_SHORT => Some(u32::from(u16::from_le_bytes(bytes.try_into().ok()?))),
            COMPONENT_UNSIGNED_INT => Some(u32::from_le_bytes(bytes.try_into().ok()?)),
            _ => None,
        }
    }
}

/// The input document, with its buffers loaded.
pub(super) struct Doc<'a> {
    pub(super) json: &'a Value,
    pub(super) buffers: Vec<Cow<'a, [u8]>>,
}

impl Doc<'_> {
    pub(super) fn array(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }

    /// Accessor `idx` of one of `kinds` (`SCALAR`, `VEC3`...), at most `max` elements.
    pub(super) fn accessor(&self, idx: usize, kinds: &[&str], max: usize, here: &str) -> Result<Raw<'_>> {
        let this = format!("{here}: accessor {idx}");
        let found = self.array("accessors").get(idx).ok_or_else(|| reject(format!("{this} does not exist")))?;
        if found.get("sparse").is_some() {
            return Err(reject(format!(
                "{this} is sparse (`sparse`), which is unsupported; export data without a sparse accessor"
            )));
        }
        let kind = found.get("type").and_then(Value::as_str).unwrap_or_default();
        let ncomp = match kind {
            "SCALAR" => 1usize,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return Err(reject(format!("{this}: unsupported type `{kind}`"))),
        };
        if !kinds.contains(&kind) {
            return Err(reject(format!("{this} is {kind}, expected one of {}", kinds.join(" or "))));
        }
        let component = index(found.get("componentType"))
            .and_then(|c| u32::try_from(c).ok())
            .filter(|c| matches!(*c, COMPONENT_BYTE..=UNSIGNED_SHORT | COMPONENT_UNSIGNED_INT | COMPONENT_FLOAT))
            .ok_or_else(|| reject(format!("{this}: invalid componentType")))?;
        let count = index(found.get("count")).ok_or_else(|| reject(format!("{this}: invalid `count`")))?;
        if count == 0 {
            return Err(reject(format!("{this} has no elements")));
        }
        if count > max {
            return Err(reject(format!("{this} has {count} elements; the maximum here is {max}")));
        }
        let normalized = found.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let view_index = index(found.get("bufferView"))
            .ok_or_else(|| reject(format!("{this} has no bufferView (accessor has no data)")))?;
        let view = self
            .array("bufferViews")
            .get(view_index)
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} does not exist")))?;
        let buffer = index(view.get("buffer"))
            .and_then(|b| self.buffers.get(b))
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} uses a missing buffer")))?;
        let view_start = view.get("byteOffset").map_or(Some(0), |_| index(view.get("byteOffset")));
        let view_len = index(view.get("byteLength"));
        let view_end = view_start
            .zip(view_len)
            .and_then(|(start, len)| start.checked_add(len))
            .filter(|&end| end <= buffer.len())
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} extends past the end of the buffer")))?;
        let raw = Raw { data: buffer, start: 0, stride: 0, count, component, ncomp, normalized };
        let element = ncomp.checked_mul(raw.width()).ok_or_else(|| reject(format!("{this}: invalid size")))?;
        let stride = match view.get("byteStride") {
            // Index accessors are always tightly packed.
            _ if kind == "SCALAR" => element,
            None => element,
            Some(_) => index(view.get("byteStride"))
                .filter(|&s| (element..=MAX_BYTE_STRIDE).contains(&s))
                .ok_or_else(|| reject(format!("{this}: invalid byteStride for bufferView {view_index} (must be {element} to {MAX_BYTE_STRIDE})")))?,
        };
        let offset = found.get("byteOffset").map_or(Some(0), |_| index(found.get("byteOffset")));
        let first = view_start
            .zip(offset)
            .and_then(|(a, b)| a.checked_add(b))
            .ok_or_else(|| reject(format!("{this}: invalid byteOffset")))?;
        (count - 1)
            .checked_mul(stride)
            .and_then(|span| span.checked_add(element))
            .and_then(|span| first.checked_add(span))
            .filter(|&end| end <= view_end)
            .ok_or_else(|| reject(format!("{this} extends past bufferView {view_index}")))?;
        Ok(Raw { start: first, stride, ..raw })
    }

    /// `count * ncomp` finite floats.
    pub(super) fn floats(&self, raw: &Raw, here: &str) -> Result<Vec<f32>> {
        let mut out = Vec::with_capacity(raw.count * raw.ncomp);
        for i in 0..raw.count {
            for k in 0..raw.ncomp {
                let v = raw
                    .float(i, k)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| reject(format!("{here}: non-finite value or out-of-buffer data at element {i}")))?;
                out.push(v);
            }
        }
        Ok(out)
    }

    /// An attribute of `ncomp` floats per vertex: `FLOAT`, or a normalized `u8`/`u16` when `normalized_ok`.
    pub(super) fn attribute<const N: usize>(
        &self,
        idx: usize,
        what: &str,
        normalized_ok: bool,
        vertices: Option<usize>,
        here: &str,
    ) -> Result<Vec<[f32; N]>> {
        let kind = match N {
            2 => "VEC2",
            3 => "VEC3",
            _ => "VEC4",
        };
        let raw = self.accessor(idx, &[kind], MAX_VERTICES, &format!("{here}, {what}"))?;
        let integer = raw.component != COMPONENT_FLOAT;
        if integer
            && !(normalized_ok && raw.normalized && matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT))
        {
            return Err(reject(format!(
                "{here}: {what} must be FLOAT{}",
                if normalized_ok { " or normalized u8/u16" } else { "" }
            )));
        }
        if vertices.is_some_and(|n| n != raw.count) {
            return Err(reject(format!(
                "{here}: {what} has {} elements; POSITION has {}",
                raw.count,
                vertices.unwrap_or_default()
            )));
        }
        let flat = self.floats(&raw, &format!("{here}, {what}"))?;
        Ok(flat.as_chunks::<N>().0.iter().map(|c| std::array::from_fn(|k| c[k])).collect())
    }
}
