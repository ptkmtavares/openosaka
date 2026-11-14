use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde_json::Value;

/// Root of a local fixture tree (tier 2): the directory named by `var`.
fn fixture_root(var: &str) -> PathBuf {
    let dir = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
    assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
    dir
}

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(|| {
        let dir = std::env::var_os("OPENOSAKA_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
        assert!(
            dir.join("base/content.toml").is_file(),
            "OPENOSAKA_CONTENT={} holds no imported base content",
            dir.display()
        );
        dir
    });
    &CONTENT
}

/// The original game's distributed legacy `tsu_han.dat` (tier 2: `OPENOSAKA_ORIGINAL`, read only).
pub(crate) fn distributed_save_bytes() -> Vec<u8> {
    let path = fixture_root("OPENOSAKA_ORIGINAL").join("tsu_han.dat");
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// FNV-1a over little-endian words, for compact digests.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    pub(crate) fn str(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.bytes(value.as_bytes());
    }
    pub(crate) fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// `$OPENOSAKA_RUNTIME/content-cutover/reference.json`: the observations of the legacy original-pack pipeline, frozen
/// before the cutover. Read only: tests never regenerate or overwrite it.
pub(crate) fn reference_path() -> PathBuf {
    fixture_root("OPENOSAKA_RUNTIME").join("content-cutover/reference.json")
}

/// One frozen section of [`reference_path`]; a missing file or section is a failure, never a refreeze.
pub(crate) fn reference(section: &str) -> Value {
    static REFERENCE: LazyLock<Value> = LazyLock::new(|| {
        let path = reference_path();
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    });
    REFERENCE.get(section).cloned().unwrap_or_else(|| panic!("{} has no section {section}", reference_path().display()))
}

/// Path and values of the first difference between two JSON values (depth first, keys in order).
pub(crate) fn first_difference(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => {
            for (key, value) in expected {
                let child = format!("{path}.{key}");
                match actual.get(key) {
                    Some(other) => {
                        if let Some(difference) = first_difference(value, other, &child) {
                            return Some(difference);
                        }
                    }
                    None => return Some(format!("{child}: missing in the observation")),
                }
            }
            actual
                .keys()
                .find(|key| !expected.contains_key(*key))
                .map(|key| format!("{path}.{key}: not in the reference"))
        }
        (Value::Array(expected), Value::Array(actual)) => {
            for (index, (value, other)) in expected.iter().zip(actual).enumerate() {
                if let Some(difference) = first_difference(value, other, &format!("{path}[{index}]")) {
                    return Some(difference);
                }
            }
            (expected.len() != actual.len())
                .then(|| format!("{path}: length {} in the reference, {} observed", expected.len(), actual.len()))
        }
        _ => (expected != actual).then(|| format!("{path}: reference {expected} vs observed {actual}")),
    }
}

/// Asserts `observed` equals the frozen `section` exactly.
pub(crate) fn assert_matches_reference(section: &str, observed: &Value) {
    if let Some(difference) = first_difference(&reference(section), observed, section) {
        panic!("{}: differs from the frozen reference at {difference}", reference_path().display());
    }
}
