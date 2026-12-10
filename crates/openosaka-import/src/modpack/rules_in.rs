//! `rules/<name>.luau`: the rule files of a mod (manifest API 3). A file is Luau text; the build proves the rules load
//! with the mod's files added to the layers before it, the way the game will run them, and keeps the text.

use super::install::ModSource;
use super::reject;
use crate::Result;
use openosaka_content::{
    ContentStore, MAX_RULE_FILE_BYTES, MAX_RULE_FILES, ModRules, RULES_MANIFEST_API, RuleFile, is_valid_slug,
};
use openosaka_rules::Ruleset;

/// The directory of a mod's rule files.
pub(super) const DIR: &str = "rules";

/// Checks the files of `files` under `rules/`, if any, and that the rules still load with them: the built-in rules,
/// then the rule files of the layers `store` holds (the ones before this mod in the order), then this mod's.
pub(super) fn check(id: &str, api: u32, files: &[String], source: &mut ModSource, store: &ContentStore) -> Result<()> {
    let mut mine = ModRules { id: id.to_owned(), files: Vec::new() };
    let mut listed: Vec<(&str, &str)> = Vec::new();
    for rel in files {
        let Some(rest) = rel.strip_prefix("rules/") else { continue };
        if api < RULES_MANIFEST_API {
            return Err(reject(format!("{rel}: rules require manifest API {RULES_MANIFEST_API}")));
        }
        let slug = rest
            .rsplit_once('.')
            .filter(|(slug, ext)| ext.eq_ignore_ascii_case("luau") && is_valid_slug(slug))
            .map(|(slug, _)| slug)
            .ok_or_else(|| {
                reject(format!("{rel}: expected rules/<name>.luau, the name in lowercase letters, digits, `-` and `_`"))
            })?;
        if listed.len() >= MAX_RULE_FILES {
            return Err(reject(format!("{rel}: a mod may have at most {MAX_RULE_FILES} rule files")));
        }
        listed.push((rel, slug));
    }
    if listed.is_empty() {
        return Ok(());
    }
    listed.sort_unstable_by_key(|&(_, slug)| slug);
    for (rel, slug) in listed {
        let bytes = source.read(rel)?;
        if bytes.len() > MAX_RULE_FILE_BYTES {
            return Err(reject(format!("{rel}: a rule file may have at most {MAX_RULE_FILE_BYTES} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| reject(format!("{rel}: not UTF-8")))?;
        mine.files.push(RuleFile { name: format!("{id}/{slug}.luau"), source: text });
    }
    let mut chain = store.mod_rules().to_vec();
    chain.push(mine);
    Ruleset::with_mods(&chain).map_err(|error| reject(error.to_string()))?;
    Ok(())
}
