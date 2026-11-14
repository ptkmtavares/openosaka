use super::reject;
use crate::Result;
use serde::Deserialize;

/// The only `api` of `mod.toml` this importer and the runtime accept.
pub(super) const MOD_API: u32 = 1;

/// Longest `name` / `version` accepted, in characters.
const MAX_TEXT: usize = 128;

/// `mod.toml` at the root of a mod: `api = 1`, `id`, `name`, `version`. The `[behavior]` section is reserved:
/// with `api = 1` a mod that declares it is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModManifest {
    /// API version; must be `1`.
    pub api: u32,
    /// Mod identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Mod version string.
    pub version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    api: u32,
    id: String,
    name: String,
    version: String,
}

impl ModManifest {
    /// Parses and validates `mod.toml`; errors explain the problem in English.
    pub fn parse(text: &str) -> Result<Self> {
        let table: toml::Table = text.parse().map_err(|e| reject(format!("invalid mod.toml: {e}")))?;
        match table.get("api") {
            None => return Err(reject("mod.toml: missing required key `api` (expected `api = 1`)")),
            Some(toml::Value::Integer(api)) if *api == i64::from(MOD_API) => {}
            Some(other) => {
                return Err(reject(format!("mod.toml: `api = {other}` is unsupported (expected `api = {MOD_API}`)")));
            }
        }
        if table.contains_key("behavior") {
            return Err(reject(
                "mod.toml: the [behavior] section is reserved and unsupported with `api = 1`; remove it",
            ));
        }
        let raw: Raw = table.try_into().map_err(|e| reject(format!("invalid mod.toml: {e}")))?;
        if !openosaka_content::is_valid_mod_id(&raw.id) {
            return Err(reject(format!("mod.toml: invalid ID {:?} (use `[a-z0-9][a-z0-9_-]{{0,63}}`)", raw.id)));
        }
        for (key, value) in [("name", &raw.name), ("version", &raw.version)] {
            if value.trim().is_empty() || value.chars().count() > MAX_TEXT || value.chars().any(char::is_control) {
                return Err(reject(format!(
                    "mod.toml: `{key}` must contain 1 to {MAX_TEXT} characters and no control characters"
                )));
            }
        }
        Ok(Self { api: raw.api, id: raw.id, name: raw.name, version: raw.version })
    }
}
