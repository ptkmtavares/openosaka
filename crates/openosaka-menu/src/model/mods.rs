//! Mod dependency and conflict rules.
use super::{Action, Event, State};
use crate::host::{ExitOp, FilePurpose, ModRow, ModStatus, ModsRequest, Relative, Request, Requirement};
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
        Action::UpdateMod(id) => out.push(Request::PickFile(FilePurpose::UpdateMod(id.clone()))),
        Action::AddMod => out.push(Request::PickFile(FilePurpose::AddMod)),
        _ => return false,
    }
    true
}
