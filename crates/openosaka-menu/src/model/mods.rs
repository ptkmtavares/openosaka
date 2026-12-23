//! Mod dependency and conflict rules.
use super::{Action, Event, Shelf, ShelfClass, ShelfSource, State};
use crate::host::{
    ExitOp, FilePurpose, ItemClass, ModRow, ModStatus, ModsRequest, Relative, Request, Requirement, RuleOperation,
};
/// A dependency's status and its explanation.
#[derive(Debug, Clone)]
pub(crate) struct RequirementStatus {
    /// Whether the requirement is satisfied.
    pub(crate) ok: bool,
    /// Explanation shown to the player.
    pub(crate) text: String,
}
/// Explains whether a required mod is present, enabled, earlier and at the required version.
pub(crate) fn req_status(mods: &[ModRow], current: &ModRow, requirement: &Requirement) -> RequirementStatus {
    let Some((index, dep)) = mods.iter().enumerate().find(|(_, m)| m.id == requirement.id) else {
        return RequirementStatus { ok: false, text: "not installed".into() };
    };
    let text = if dep.state == ModStatus::Disabled {
        "turned off".to_owned()
    } else if mods.iter().position(|m| m.id == current.id).is_some_and(|current| index > current) {
        "loads later; move it earlier".to_owned()
    } else if requirement.version.as_ref().is_some_and(|version| dep.version.as_ref() != Some(version)) {
        format!(
            "version {}, needs {}",
            dep.version.as_deref().unwrap_or("unknown"),
            requirement.version.as_deref().unwrap_or("")
        )
    } else if dep.state != ModStatus::Ok {
        "not applied".to_owned()
    } else {
        return RequirementStatus { ok: true, text: "applied".into() };
    };
    RequirementStatus { ok: false, text }
}
/// Whether a mod applies after the queued removals.
pub(crate) fn mod_applied(mods: &[ModRow], row: &ModRow, ops: &[ExitOp]) -> bool {
    row.state == ModStatus::Ok
        && !ops.iter().any(|op| matches!(op, ExitOp::ModRemove(id) if *id == row.id))
        && row.requires.iter().all(|r| req_status(mods, row, r).ok)
}
/// A reason an enabled mod is left out.
pub(crate) fn mod_problem(mods: &[ModRow], row: &ModRow) -> Option<String> {
    match &row.state {
        ModStatus::Disabled => return None,
        ModStatus::Stale => {
            return Some(
                "Its files changed since it was last built. The game leaves it out until it is rebuilt.".into(),
            );
        }
        ModStatus::Ignored(reason) => return Some(format!("Left out: {reason}.")),
        ModStatus::Ok => {}
    }
    for requirement in &row.requires {
        let status = req_status(mods, row, requirement);
        if !status.ok {
            let name =
                mods.iter().find(|m| m.id == requirement.id).and_then(|m| m.name.as_deref()).unwrap_or(&requirement.id);
            return Some(format!("Left out: it needs {name}, which is {}.", status.text));
        }
    }
    None
}
/// Resource conflicts involving a mod, in load order; the last id wins.
pub(crate) fn overlaps(mods: &[ModRow], row: &ModRow, ops: &[ExitOp]) -> Vec<(String, Vec<String>)> {
    row.provides
        .iter()
        .filter_map(|resource| {
            let holders: Vec<_> = mods
                .iter()
                .filter(|m| mod_applied(mods, m, ops) && m.provides.iter().any(|p| p.path == resource.path))
                .map(|m| m.id.clone())
                .collect();
            (holders.len() > 1 && holders.contains(&row.id)).then(|| (resource.path.clone(), holders))
        })
        .collect()
}
/// The names of the rules of `kind` that `row` adds.
fn added<'a>(row: &'a ModRow, kind: &str) -> impl Iterator<Item = &'a str> {
    row.rule_changes
        .iter()
        .filter(move |change| change.operation == RuleOperation::Add && change.kind == kind)
        .map(|change| change.name.as_str())
}

/// The items `row` adds, in the order its rules add them, each with the kind the shelf groups it by: an item with an
/// accessory of its name is worn on top, one with a garment is an outfit, and the rest go in the room.
pub(crate) fn mod_items(row: &ModRow) -> Vec<(&str, ItemClass)> {
    added(row, "item")
        .map(|key| {
            let class = if added(row, "accessory").any(|name| name == key) {
                ItemClass::Accessory
            } else if added(row, "garment").any(|name| name == key) {
                ItemClass::Clothes
            } else {
                ItemClass::Room
            };
            (key, class)
        })
        .collect()
}

/// Whether `row` brings shader files, which `graphics.mod_shaders` turns on and off.
pub(crate) fn has_shaders(row: &ModRow) -> bool {
    row.provides.iter().any(|resource| resource.path.starts_with("shaders/"))
}

/// What `row` brings besides items, in a player's words, the most noticeable first. A mod that fits none of them says
/// how many files it has.
pub(crate) fn mod_summary(row: &ModRow) -> Vec<String> {
    let files = |prefix: &str| row.provides.iter().filter(|resource| resource.path.starts_with(prefix)).count();
    let counted = |count: usize, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {many}")),
    };
    let scripts = added(row, "script").count();
    let behaviors = if scripts > 0 { scripts } else { added(row, "action").count() };
    let replaced = row.provides.iter().filter(|resource| resource.replaces_base);
    let room = replaced.clone().any(|resource| {
        let path = resource.path.to_ascii_lowercase();
        path.starts_with("models/room") || path.starts_with("textures/room")
    });
    let lighting = row
        .rule_changes
        .iter()
        .any(|change| matches!(change.kind.as_str(), "palette" | "light_owner" | "overlay_light"));
    let mut summary: Vec<String> = [
        counted(behaviors, "new thing she does", "new things she does"),
        counted(added(row, "face").count(), "new face", "new faces"),
        counted(files("decor/"), "room decoration", "room decorations"),
        room.then(|| "Changes how the room looks".to_owned()),
        lighting.then(|| "Changes the lighting".to_owned()),
        counted(files("sounds/"), "sound", "sounds"),
        has_shaders(row).then(|| "Shader effects".to_owned()),
        // The stickers of its items already show the pictures a mod brings for them.
        counted(files("ui/sticker_"), "item picture", "item pictures").filter(|_| mod_items(row).is_empty()),
        counted(replaced.count(), "game file replaced", "game files replaced"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if summary.is_empty() && mod_items(row).is_empty() {
        summary.extend(counted(row.provides.len(), "file", "files"));
    }
    summary
}

pub(super) fn reduce(state: &mut State, action: &Action, out: &mut Vec<Request>) -> bool {
    match action {
        Action::AddModConfirm(path) => state.queue(ExitOp::ModAdd(path.clone()), out),
        Action::UpdateModConfirm(id, path) => {
            state.queue(ExitOp::ModUpdate { id: id.clone(), path: path.clone() }, out)
        }
        Action::UndoModToggle(id) => {
            let Some(running) = &state.mods_running else { return true };
            let Some(index) = running.mods.iter().position(|row| row.id == *id) else { return true };
            let was_on = running.mods[index].state != ModStatus::Disabled;
            out.push(Request::Mods(ModsRequest::SetEnabled(id.clone(), was_on)));
            // Turning a mod on puts it last: it goes back before the mod that followed it.
            let on_now = |other: &str| {
                state
                    .mods
                    .as_ref()
                    .is_some_and(|view| view.mods.iter().any(|row| row.id == other && row.state != ModStatus::Disabled))
            };
            if was_on
                && let Some(next) =
                    running.mods[index + 1..].iter().find(|row| row.state != ModStatus::Disabled && on_now(&row.id))
            {
                out.push(Request::Mods(ModsRequest::Move(id.clone(), Relative::Before(next.id.clone()))));
            }
        }
        Action::UndoModOrder => {
            if let (Some(running), Some(current)) = (&state.mods_running, &state.mods) {
                // Only mods that are on in both lists have a place to put back: the order file lists no other.
                let kept = super::pending::common_order(running, current);
                for pair in kept.windows(2) {
                    out.push(Request::Mods(ModsRequest::Move(pair[1].to_owned(), Relative::After(pair[0].to_owned()))));
                }
            }
        }
        Action::ToggleMod(id) => {
            if let Some(row) = state.mods.as_ref().and_then(|m| m.mods.iter().find(|m| m.id == *id)) {
                out.push(Request::Mods(ModsRequest::SetEnabled(id.clone(), row.state == ModStatus::Disabled)));
                state.events.push(Event::Queued { from: None });
            }
        }
        Action::SetModOption(name, word) => {
            out.push(Request::Mods(ModsRequest::SetOption(name.clone(), word.clone())));
        }
        Action::MoveMod(id, delta) => {
            if let Some(rows) = state.mods.as_ref().map(|m| &m.mods)
                && let Some(index) = rows.iter().position(|m| m.id == *id)
                && let Some(target) = index.checked_add_signed(*delta as isize).and_then(|i| rows.get(i))
            {
                let position =
                    if *delta < 0 { Relative::Before(target.id.clone()) } else { Relative::After(target.id.clone()) };
                out.push(Request::Mods(ModsRequest::Move(id.clone(), position)));
                state.events.push(Event::RowFlash(id.clone()));
            }
        }
        Action::ReorderMod(id, target, after) => {
            let pos = if *after { Relative::After(target.clone()) } else { Relative::Before(target.clone()) };
            out.push(Request::Mods(ModsRequest::Move(id.clone(), pos)));
            state.events.push(Event::RowFlash(id.clone()));
        }
        Action::RebuildMod(id) => {
            if !state.ops.iter().any(|op| matches!(op, ExitOp::ModBuild(existing) if existing == id)) {
                state.queue(ExitOp::ModBuild(id.clone()), out);
            }
        }
        Action::RemoveMod(id) => {
            state.dialog = Some(super::dialog::confirm(
                format!("Remove {id}?"),
                "It is removed when the game ends. Its files move to the recovery folder.".into(),
                super::Tone::Danger,
                "Remove",
                super::dialog::ButtonKind::Danger,
                Action::RemoveModConfirm(id.clone()),
            ));
        }
        Action::RemoveModConfirm(id) => {
            if !state.ops.iter().any(|op| matches!(op, ExitOp::ModRemove(existing) if existing == id)) {
                state.queue(ExitOp::ModRemove(id.clone()), out);
            }
        }
        Action::ShelfOpenMod(id) => {
            state.shelf = Some(Shelf { source: ShelfSource::Mod(id.clone()), class: ShelfClass::All });
        }
        Action::ToggleModDetails => state.mod_details = !state.mod_details,
        Action::UpdateMod(id) => out.push(Request::PickFile(FilePurpose::UpdateMod(id.clone()))),
        Action::AddMod => out.push(Request::PickFile(FilePurpose::AddMod)),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Provided, RuleChange};

    fn row(provides: &[(&str, bool)], adds: &[(&str, &str)]) -> ModRow {
        ModRow {
            id: "kit".into(),
            name: None,
            version: None,
            description: None,
            warnings: Vec::new(),
            position: Some(1),
            state: ModStatus::Ok,
            provides: provides
                .iter()
                .map(|&(path, replaces_base)| Provided { path: path.into(), replaces_base })
                .collect(),
            rule_changes: adds
                .iter()
                .map(|&(kind, name)| RuleChange {
                    operation: RuleOperation::Add,
                    kind: kind.into(),
                    name: name.into(),
                    file: "rules/10.luau".into(),
                })
                .collect(),
            requires: Vec::new(),
            options: Vec::new(),
        }
    }

    #[test]
    fn items_are_grouped_by_what_she_does_with_them() {
        let row = row(
            &[],
            &[
                ("item", "mask"),
                ("accessory", "mask"),
                ("item", "robe"),
                ("garment", "robe"),
                ("item", "lamp"),
                ("item_model", "lamp"),
            ],
        );
        assert_eq!(
            mod_items(&row),
            [("mask", ItemClass::Accessory), ("robe", ItemClass::Clothes), ("lamp", ItemClass::Room)]
        );
        assert!(mod_summary(&row).is_empty(), "the stickers say it all");
    }

    #[test]
    fn the_summary_says_what_a_player_notices() {
        let row = row(
            &[("models/ROOM.materials", true), ("sounds/openosaka-mod/kit/a", false), ("shaders/kit--glow", false)],
            &[("script", "kit:wave"), ("script", "kit:sing")],
        );
        assert_eq!(
            mod_summary(&row),
            [
                "2 new things she does",
                "Changes how the room looks",
                "1 sound",
                "Shader effects",
                "1 game file replaced"
            ]
        );
    }

    #[test]
    fn a_mod_of_plain_files_says_how_many() {
        assert_eq!(mod_summary(&row(&[("textures/NEW", false)], &[])), ["1 file"]);
    }
}
