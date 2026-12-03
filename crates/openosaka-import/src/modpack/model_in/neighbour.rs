//! The files a glTF names by `uri`: neighbours checked to lie inside the model's folder, `data:` URIs, percent
//! decoding and base64.

use super::{Files, MAX_INPUT};
use crate::modpack::reject;
use crate::{ImportError, Result};

pub(super) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        if b == b'%' {
            let hex = bytes.get(at + 1..at + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            at += 3;
        } else {
            out.push(b);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The path a model's `uri` (percent-encoded) names, inside the model's folder: `/`-separated,
/// relative, with no `..`, `:` (drive or scheme), `\` or control character. Anything else is outside the folder.
fn neighbour(reference: &str, what: &str) -> Result<String> {
    let outside = || {
        reject(format!(
            "{what}: `{reference}` points outside the model folder (only files alongside the model or in its subfolders are accepted)"
        ))
    };
    let decoded = percent_decode(reference).ok_or_else(outside)?;
    if decoded.is_empty()
        || decoded.starts_with('/')
        || decoded.contains(['\\', ':'])
        || decoded.chars().any(char::is_control)
    {
        return Err(outside());
    }
    let mut parts = Vec::new();
    for part in decoded.split('/') {
        match part {
            "." => {}
            "" | ".." => return Err(outside()),
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(outside());
    }
    Ok(parts.join("/"))
}

/// Decodes standard or URL-safe base64, with optional correctly sized padding.
fn base64(text: &str) -> Option<Vec<u8>> {
    let unpadded = text.trim_end_matches('=');
    let padding = text.len() - unpadded.len();
    let remainder = unpadded.len() % 4;
    if remainder == 1 || (padding != 0 && (padding > 2 || !text.len().is_multiple_of(4) || padding != 4 - remainder)) {
        return None;
    }
    let text = unpadded;
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    (acc == 0).then_some(out)
}

/// The bytes a glTF `uri` names: a `data:` URI or a neighbour file.
pub(super) fn read_uri(uri: &str, files: Files, what: &str) -> Result<Vec<u8>> {
    let Some(data) = uri.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("data:")).map(|_| &uri[5..]) else {
        return files(&neighbour(uri, what)?).map_err(|e| match e {
            ImportError::Mod(message) => ImportError::Mod(format!("{what}: {message}")),
            other => other,
        });
    };
    let (head, payload) = data.split_once(',').ok_or_else(|| reject(format!("{what}: `data:` URI is missing `,`")))?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return Err(reject(format!("{what}: only base64 `data:` URIs are supported")));
    }
    if payload.len() as u64 / 4 * 3 > MAX_INPUT {
        return Err(reject(format!("{what}: `data:` URI exceeds the 256 MiB limit")));
    }
    base64(payload).ok_or_else(|| reject(format!("{what}: invalid base64 in `data:` URI")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbour_rejects_malformed_percent_escapes() {
        for uri in ["file%+f.bin", "file%-f.bin", "file%2.bin", "file%GG.bin", "%2e%2e/file"] {
            assert!(read_uri(uri, &|_| Ok(vec![]), "buffer").is_err(), "{uri}");
        }
        assert_eq!(
            read_uri("file%20name.bin", &|path| Ok(path.as_bytes().to_vec()), "buffer").unwrap(),
            b"file name.bin"
        );
    }

    #[test]
    fn data_uri_rejects_invalid_base64_but_accepts_unpadded_payloads() {
        for payload in ["A", "AB", "AA=", "AA===", "AAAA=", "AA=A"] {
            assert!(
                read_uri(&format!("data:application/octet-stream;base64,{payload}"), &|_| Ok(vec![]), "buffer")
                    .is_err(),
                "{payload}"
            );
        }
        for payload in ["AA", "AA=="] {
            assert_eq!(
                read_uri(&format!("data:application/octet-stream;base64,{payload}"), &|_| Ok(vec![]), "buffer")
                    .unwrap(),
                [0]
            );
        }
    }
}
