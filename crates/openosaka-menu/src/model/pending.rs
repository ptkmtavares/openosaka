//! Pending settings and exit operations.
use super::{Action, State};
use crate::catalog;
use crate::host::{ExitOp, ModRow, ModStatus, ModsView, Request};
use std::path::Path;
/// A ticket line and the action that undoes it.
#[derive(Debug, Clone)]
pub(crate) struct Pending {
    /// Where the change is stored.
    pub(crate) place: &'static str,
    /// Description shown on the ticket.
    pub(crate) text: String,
    /// Action that removes the change.
    pub(crate) undo: Action,
}
/// The changes and operations waiting for the next start, in display order.
pub(crate) fn pending_items(state: &State) -> Vec<Pending> {
    let mut items: Vec<_> = catalog::entries()
        .filter(|entry| super::pending_setting(state, entry))
        .map(|entry| Pending {
            place: "Saved in the settings file",
            text: change_text(state, entry),
            undo: Action::UndoSetting(entry.key),
        })
        .collect();
    if let (Some(current), Some(running)) = (&state.mods, &state.mods_running) {
        for row in &current.mods {
            if let Some(old) = running.mods.iter().find(|old| old.id == row.id)
                && (row.state == ModStatus::Disabled) != (old.state == ModStatus::Disabled)
            {
                let name = row.name.as_deref().unwrap_or(&row.id);
                items.push(Pending {
                    place: "Saved in the mod order",
                    text: format!("Turn {name} {}", if row.state == ModStatus::Disabled { "off" } else { "on" }),
                    undo: Action::UndoModToggle(row.id.clone()),
                });
            }
        }
        for row in &current.mods {
            let Some(old) = running.mods.iter().find(|old| old.id == row.id) else { continue };
            for option in &row.options {
                if let Some(was) = old.options.iter().find(|was| was.name == option.name)
                    && was.words.get(was.chosen) != option.words.get(option.chosen)
                    && let (Some(was), Some(word)) = (was.words.get(was.chosen), option.words.get(option.chosen))
                {
                    let name = row.name.as_deref().unwrap_or(&row.id);
                    items.push(Pending {
                        place: "Saved in the settings file",
                        text: format!("{name}: {} to {word}", option.label),
                        undo: Action::SetModOption(option.name.clone(), was.clone()),
                    });
                }
            }
        }
        if common_order(current, running) != common_order(running, current) {
            items.push(Pending {
                place: "Saved in the mod order",
                text: "Mod load order".into(),
                undo: Action::UndoModOrder,
            });
        }
    }
    items.extend(state.ops.iter().enumerate().map(|(index, op)| Pending {
        place: "Runs when the game ends",
        text: op_text(state, op),
        undo: if matches!(op, ExitOp::RecoverSave(_)) { Action::UndoRecover } else { Action::Unqueue(index) },
    }));
    items
}
/// The ids of the mods of `view` that `other` also has turned on, in the load order of `view`: turning a mod on or off
/// is a change of its own and not of the order the rest keep.
pub(super) fn common_order<'a>(view: &'a ModsView, other: &ModsView) -> Vec<&'a str> {
    let on = |row: &&ModRow| row.state != ModStatus::Disabled;
    view.mods
        .iter()
        .filter(on)
        .filter(|row| other.mods.iter().filter(on).any(|other| other.id == row.id))
        .map(|row| row.id.as_str())
        .collect()
}
/// What a changed setting waits to do: its label and the value running now beside the value saved.
fn change_text(state: &State, entry: &catalog::Entry) -> String {
    let Some(key) = openosaka_config::keys::key(entry.key) else {
        return entry.label.to_owned();
    };
    let shown = |values: &std::collections::HashMap<&'static str, Option<toml::Value>>| {
        super::summary(key, values.get(key.name).and_then(Option::as_ref))
    };
    format!("{}: {} to {}", entry.label, shown(&state.running), shown(&state.values))
}
/// A waiting operation as one sentence.
fn op_text(state: &State, op: &ExitOp) -> String {
    let file = |path: &Path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let mod_name = |id: &str| {
        state
            .mods
            .as_ref()
            .and_then(|view| view.mods.iter().find(|row| row.id == id))
            .and_then(|row| row.name.clone())
            .unwrap_or_else(|| id.to_owned())
    };
    match op {
        ExitOp::RenamePlaying(to) => {
            let from = state.snapshot.as_ref().map_or_else(|| "the playing save".to_owned(), |s| s.save.to_string());
            format!("Rename {from} to {to}")
        }
        ExitOp::ModAdd(path) => format!("Install {}", file(path)),
        ExitOp::ModUpdate { id, path } => format!("Update {} from {}", mod_name(id), file(path)),
        ExitOp::RecoverSave(name) => format!("Restore {name} from its backup"),
        ExitOp::ModBuild(id) => format!("Rebuild {}", mod_name(id)),
        ExitOp::ModRemove(id) => format!("Remove {}", mod_name(id)),
    }
}
pub(super) fn reduce(state: &mut State, action: &Action, out: &mut Vec<Request>) -> bool {
    match action {
        Action::UndoPending(index) => {
            if let Some(item) = pending_items(state).get(*index) {
                super::reduce(state, item.undo.clone(), out);
            }
        }
        Action::Unqueue(index) => {
            if *index < state.ops.len() {
                state.ops.remove(*index);
                out.push(Request::Unqueue(*index));
            }
        }
        Action::Restart => {
            state.dialog = None;
            state.sheet = false;
            state.busy = Some(super::Busy { text: "Saving and starting again...".into() });
            out.push(Request::Restart);
        }
        Action::Quit => {
            let count = pending_items(state).len();
            state.dialog = Some(super::dialog::confirm(
                "Quit OpenOsaka?".into(),
                if count == 0 {
                    "Osaka keeps her routine while you are away.".into()
                } else {
                    format!("{count} {} for the next start.", if count == 1 { "change waits" } else { "changes wait" })
                },
                super::Tone::Info,
                "Quit",
                super::dialog::ButtonKind::Plum,
                Action::QuitConfirm,
            ));
        }
        Action::QuitConfirm => {
            state.dialog = None;
            state.sheet = false;
            state.busy = Some(super::Busy { text: "Saving and quitting...".into() });
            out.push(Request::Quit);
        }
        _ => return false,
    }
    true
}
