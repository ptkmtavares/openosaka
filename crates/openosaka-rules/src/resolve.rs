//! The rules of a session from the mods a content store applies.
//!
//! A mod's layer can pass `mod build` and still break the rules that are in force now: another mod declared the same
//! prototype, a mod it changed things in was updated. [`resolve`] runs the rule files of the applied mods after the
//! built-in ones; when they do not load, or name an asset the content lacks, it leaves out the first mod to blame, and
//! every mod that requires it, and tries again. The game keeps running on what is left, each mod left out with a warning of the store that says why.

use crate::{ContentAssets, ModRulesError, Ruleset, ScriptError};
use openosaka_content::{ContentError, ContentStore};
use std::fmt;

/// The content and the rules a session runs on.
pub struct Resolution {
    /// The store without the mods that were left out; `None` when none was.
    reduced: Option<ContentStore>,
    /// The ruleset the applied mods declare; `None` when no applied mod has rules, which is the built-in one.
    ruleset: Option<Ruleset>,
    /// The mods whose rules did not load, in the order they were found. The mods that require them are not listed: the
    /// store's warnings name them.
    skipped: Vec<String>,
}

impl Resolution {
    /// The store the session runs on: `opened` itself, or the reduced store when a mod was left out.
    pub fn content<'a>(&'a self, opened: &'a ContentStore) -> &'a ContentStore {
        self.reduced.as_ref().unwrap_or(opened)
    }

    /// The rules the session runs on.
    pub fn ruleset(&self) -> &Ruleset {
        self.ruleset.as_ref().unwrap_or_else(|| Ruleset::builtin())
    }

    /// The mods left out because their rules did not load, in the order they were found.
    pub fn skipped(&self) -> &[String] {
        &self.skipped
    }
}

/// Why the rules of a session could not be resolved.
#[derive(Debug)]
pub enum ResolveError {
    /// The store could not be reopened without a mod.
    Content(ContentError),
    /// The rules do not load and no applied mod is to blame.
    Rules(ModRulesError),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content(error) => write!(f, "reopening the content without a mod: {error}"),
            Self::Rules(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ResolveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(error) => Some(error),
            Self::Rules(error) => Some(error),
        }
    }
}

/// The rules of the session `opened` starts, leaving out the mods whose rules do not load.
pub fn resolve(opened: &ContentStore) -> Result<Resolution, ResolveError> {
    let mut reduced: Option<ContentStore> = None;
    let mut skipped = Vec::new();
    loop {
        let current = reduced.as_ref().unwrap_or(opened);
        if current.mods().is_empty() {
            return Ok(Resolution { reduced, ruleset: None, skipped });
        }
        let rules = current.mod_rules();
        let loaded = (!rules.is_empty()).then(|| Ruleset::with_mods(rules)).transpose();
        let (id, reason, script) = match loaded {
            Ok(ruleset) => {
                // A mod without rules can still replace a model the built-in rules name.
                let effective = ruleset.as_ref().unwrap_or_else(|| Ruleset::builtin());
                let assets = ContentAssets::new(current, effective);
                let Some(missing) = effective.missing_assets(&assets).into_iter().next() else {
                    return Ok(Resolution { reduced, ruleset, skipped });
                };
                let owner = effective.marker_replacement_owner(current, &missing);
                let owner = owner.unwrap_or_else(|| missing.owner.clone());
                let reason = if rules.iter().any(|mine| mine.id == owner) {
                    format!("its rules name an asset the content lacks: {}", missing.what)
                } else {
                    format!("its files do not fit the game: {}", missing.what)
                };
                let script = ScriptError::invalid(missing.what);
                (owner, reason, script)
            }
            Err(ModRulesError::Mod { id, error }) => {
                let reason = format!("its rules do not load: {error}");
                (id, reason, error)
            }
            Err(error) => return Err(ResolveError::Rules(error)),
        };
        let next = current.without_mods(&[(id.as_str(), reason.as_str())]).map_err(ResolveError::Content)?;
        if next.mods().len() == current.mods().len() {
            return Err(ResolveError::Rules(ModRulesError::Mod { id, error: script }));
        }
        skipped.push(id);
        reduced = Some(next);
    }
}
