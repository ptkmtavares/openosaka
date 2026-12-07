//! Lossless editing of the runtime's `order.txt`.

use super::{reject, transaction};
use crate::Result;
use std::io::ErrorKind;
use std::path::Path;

/// Where to place an enabled mod relative to another enabled mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeOrder<'a> {
    /// Place immediately before this mod.
    Before(&'a str),
    /// Place immediately after this mod.
    After(&'a str),
}

fn text(mods: &Path) -> Result<String> {
    let path = mods.join(openosaka_content::ORDER_FILE);
    transaction::check_file(&path)?;
    match openosaka_content::read_order_file(mods) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn read(mods: &Path) -> Result<Vec<String>> {
    Ok(openosaka_content::parse_order(&text(mods)?).ids)
}
fn require_installed(mods: &Path, id: &str) -> Result<()> {
    if super::build::installed(mods)?.mods.iter().any(|(name, _)| name == id) {
        Ok(())
    } else {
        Err(reject(format!("mod `{id}` is not installed")))
    }
}

fn line_id(line: &str) -> &str {
    line.trim()
}

fn newline(text: &str) -> &str {
    match text.find('\n') {
        Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

fn save(mods: &Path, before: &str, after: &str) -> Result<bool> {
    if before == after {
        return Ok(false);
    }
    if after.len() as u64 > openosaka_content::MAX_ORDER_BYTES {
        return Err(reject(format!("order.txt exceeds the {}-byte limit", openosaka_content::MAX_ORDER_BYTES)));
    }
    openosaka_core::fs::replace_file(&mods.join(openosaka_content::ORDER_FILE), after.as_bytes())?;
    Ok(true)
}

pub(super) fn replace_order(mods: &Path, ids: &[String]) -> Result<bool> {
    let before = text(mods)?;
    let body = before.strip_prefix('\u{feff}').unwrap_or(&before);
    let existing: Vec<_> = body.lines().map(line_id).filter(|line| openosaka_content::is_valid_slug(line)).collect();
    if existing.iter().copied().eq(ids.iter().map(String::as_str)) {
        return Ok(false);
    }
    let (bom, body) = before.strip_prefix('\u{feff}').map_or(("", before.as_str()), |s| ("\u{feff}", s));
    let eol = newline(&before);
    let mut after = bom.to_owned();
    let mut inserted = false;
    for line in body.split_inclusive('\n') {
        if openosaka_content::is_valid_slug(line_id(line)) {
            if !inserted {
                for id in ids {
                    after.push_str(id);
                    after.push_str(eol);
                }
                inserted = true;
            }
        } else {
            after.push_str(line);
        }
    }
    if !inserted {
        if !after.is_empty() && after != "\u{feff}" && !after.ends_with('\n') {
            after.push_str(eol);
        }
        for id in ids {
            after.push_str(id);
            after.push_str(eol);
        }
    }
    save(mods, &before, &after)
}

pub(super) fn append(mods: &Path, id: &str) -> Result<bool> {
    let before = text(mods)?;
    if openosaka_content::parse_order(&before).ids.iter().any(|x| x == id) {
        return Ok(false);
    }
    let eol = newline(&before);
    let mut after = before.clone();
    if !after.is_empty() && after != "\u{feff}" && !after.ends_with('\n') {
        after.push_str(eol);
    }
    after.push_str(id);
    after.push_str(eol);
    save(mods, &before, &after)
}

pub(super) fn prune(mods: &Path, id: &str) -> Result<bool> {
    let before = text(mods)?;
    let (bom, body) = before.strip_prefix('\u{feff}').map_or(("", before.as_str()), |s| ("\u{feff}", s));
    let mut after = bom.to_owned();
    for line in body.split_inclusive('\n') {
        if line_id(line) != id {
            after.push_str(line);
        }
    }
    save(mods, &before, &after)
}

/// Enables or disables an installed mod without rebuilding it. Returns whether `order.txt` changed.
pub fn set_enabled(mods: &Path, id: &str, enabled: bool) -> Result<bool> {
    transaction::validate_id(id)?;
    let _lock = transaction::lock(mods)?;
    if enabled {
        require_installed(mods, id)?;
        append(mods, id)
    } else {
        if !read(mods)?.iter().any(|listed| listed == id) {
            require_installed(mods, id)?;
            return Ok(false);
        }
        prune(mods, id)
    }
}

/// Moves a listed installed mod relative to another. Returns whether `order.txt` changed.
pub fn move_mod(mods: &Path, id: &str, relative: RelativeOrder<'_>) -> Result<bool> {
    transaction::validate_id(id)?;
    let (target, before_target) = match relative {
        RelativeOrder::Before(x) => (x, true),
        RelativeOrder::After(x) => (x, false),
    };
    transaction::validate_id(target)?;
    if id == target {
        return Err(reject("cannot move a mod relative to itself"));
    }
    let _lock = transaction::lock(mods)?;
    require_installed(mods, id)?;
    require_installed(mods, target)?;
    let before = text(mods)?;
    let ids = openosaka_content::parse_order(&before).ids;
    if !ids.iter().any(|x| x == id) || !ids.iter().any(|x| x == target) {
        return Err(reject(format!("both `{id}` and `{target}` must be enabled")));
    }
    let from = ids.iter().position(|x| x == id);
    let to = ids.iter().position(|x| x == target);
    let body = before.strip_prefix('\u{feff}').unwrap_or(&before);
    if body.lines().filter(|line| line_id(line) == id).count() == 1
        && ((before_target && from.zip(to).is_some_and(|(a, b)| a + 1 == b))
            || (!before_target && from.zip(to).is_some_and(|(a, b)| b + 1 == a)))
    {
        return Ok(false);
    }
    let (bom, body) = before.strip_prefix('\u{feff}').map_or(("", before.as_str()), |s| ("\u{feff}", s));
    let eol = newline(&before);
    let mut after = bom.to_owned();
    let mut inserted = false;
    for line in body.split_inclusive('\n') {
        let name = line_id(line);
        if name == id {
            continue;
        }
        if name == target && !inserted && before_target {
            after.push_str(id);
            after.push_str(eol);
            inserted = true;
        }
        after.push_str(line);
        if name == target && !inserted && !before_target {
            if !after.ends_with('\n') {
                after.push_str(eol);
            }
            after.push_str(id);
            after.push_str(eol);
            inserted = true;
        }
    }
    save(mods, &before, &after)
}
