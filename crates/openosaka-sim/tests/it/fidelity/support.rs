//! Readers for the original's captured verification receipts.

pub(super) fn reverse_json(name: &str) -> serde_json::Value {
    let path = openosaka_testkit::reverse().join("verification").join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
