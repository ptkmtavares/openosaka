//! Save naming and operations.
use super::{Action, Button, Dialog, DialogInput, InputRule, Shelf, ShelfClass, State, Tone};
use crate::host::{ExitOp, FilePurpose, Request, SavesRequest};
use openosaka_config::SaveName;
use std::path::PathBuf;
/// The longest save name, in characters. Source: the `SaveName` contract of the configuration.
const MAX_NAME_CHARS: usize = 64;
/// A player's name, checked against the save-name contract and explained in menu wording.
pub(crate) fn name_rule(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Give it a name.".into());
    }
    if !name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Some("Lowercase letters, digits, - and _, starting with a letter or a digit.".into());
    }
    // Every character is ASCII here: the length in bytes is the length in characters.
    if name.len() > MAX_NAME_CHARS {
        return Some(format!("At most {MAX_NAME_CHARS} characters."));
    }
    if SaveName::new(name).is_err() {
        return Some(format!("{name} is a Windows device name."));
    }
    None
}
/// Checks a dialog field's syntax and uniqueness.
pub(crate) fn input_error(state: &State, rule: &InputRule, value: &str) -> Option<String> {
    if matches!(rule, InputRule::Preset) && ["default", "original"].contains(&value) {
        return Some(format!("{value} is a built-in preset."));
    }
    if let Some(error) = name_rule(value) {
        return Some(error);
    }
    match rule {
        InputRule::Save { except } => {
            if except.as_deref() == Some(value) {
                Some("Type a new name.".into())
            } else if state.saves.as_ref().is_some_and(|saves| saves.iter().any(|save| save.name.as_str() == value)) {
                Some(format!("A save named {value} exists. A save is never replaced."))
            } else {
                None
            }
        }
        InputRule::Preset => state.presets.as_ref().and_then(|presets| {
            presets.iter().any(|p| p.name == value).then(|| format!("A preset named {value} exists."))
        }),
    }
}
/// `stem` followed by `tail`, with the end of the stem cut so that the whole fits a save name.
fn fit(stem: &str, tail: &str) -> String {
    let room = MAX_NAME_CHARS.saturating_sub(tail.len());
    stem.chars().take(room).chain(tail.chars()).collect()
}
/// Returns the first unused name made of `stem` and `tail`, then of `stem`, `tail` and `-2`, `-3`..., each cut to the
/// longest name a save can have.
pub(crate) fn unique_name(state: &State, stem: &str, tail: &str) -> String {
    let taken =
        |name: &str| state.saves.as_ref().is_some_and(|saves| saves.iter().any(|save| save.name.as_str() == name));
    let mut candidate = fit(stem, tail);
    let mut n = 2;
    while taken(&candidate) {
        candidate = fit(stem, &format!("{tail}-{n}"));
        n += 1;
    }
    candidate
}
fn button(label: &str, action: Option<Action>, valid: bool) -> Button {
    Button {
        kind: if action.is_some() { super::dialog::ButtonKind::Primary } else { super::dialog::ButtonKind::Normal },
        label: label.into(),
        action,
        disabled: false,
        needs_valid: valid,
        focus: false,
    }
}
fn name_dialog(title: String, text: &str, value: String, except: Option<String>, action: Action) -> Dialog {
    Dialog {
        title,
        text: text.into(),
        tone: Tone::Info,
        anchor: None,
        side: None,
        input: Some(DialogInput { value, touched: false, rule: InputRule::Save { except } }),
        check: None,
        buttons: vec![button("Cancel", None, false), button("Continue", Some(action), true)],
    }
}
/// Opens the name prompt after the import picker returns.
pub(super) fn import_dialog(state: &mut State, path: PathBuf) {
    state.dialog = Some(name_dialog(
        "Import a save".into(),
        "Choose a name for the imported save.",
        unique_name(state, "from-friend", ""),
        None,
        Action::ImportSaveConfirm(path, String::new()),
    ));
}
pub(super) fn reduce(state: &mut State, action: &Action, out: &mut Vec<Request>) -> bool {
    match action {
        Action::ShelfOpen(name) => {
            state.shelf = Some(Shelf { save: name.clone(), class: ShelfClass::All });
            if state.owned_wanted(name) {
                out.push(Request::Saves(SavesRequest::Owned(name.clone())));
            }
        }
        Action::ShelfClass(class) => {
            if let Some(shelf) = &mut state.shelf {
                shelf.class = *class;
            }
        }
        Action::ShelfClose => state.shelf = None,
        Action::CopySave(name) => {
            let playing = state.snapshot.as_ref().is_some_and(|s| s.save == *name);
            state.dialog = Some(name_dialog(
                format!("Copy {name}"),
                if playing {
                    "The copy takes the money and items as of the last save."
                } else {
                    "The copy takes its money and items."
                },
                unique_name(state, name.as_str(), "-copy"),
                None,
                Action::CopySaveConfirm(name.clone(), String::new()),
            ))
        }
        Action::RenameSave(name) => {
            let playing = state.snapshot.as_ref().is_some_and(|s| s.save == *name);
            state.dialog = Some(name_dialog(
                format!("Rename {name}"),
                if playing {
                    "The playing save is renamed when the game ends."
                } else {
                    "The save is renamed at once."
                },
                name.to_string(),
                Some(name.to_string()),
                Action::RenameSaveConfirm(name.clone(), String::new()),
            ))
        }
        Action::CopySaveConfirm(from, name) => {
            if let Ok(to) = SaveName::new(name) {
                out.push(Request::Saves(SavesRequest::Copy(from.clone(), to)));
            }
        }
        Action::RenameSaveConfirm(from, name) => {
            if let Ok(to) = SaveName::new(name) {
                if state.snapshot.as_ref().is_some_and(|s| s.save == *from) {
                    if state.snapshot.as_ref().is_some_and(|s| s.forced.iter().any(|key| key == "game.save")) {
                        state.toast("The command line chose this save for the run.".into(), Tone::Danger);
                        return true;
                    }
                    if let Some(index) = state.ops.iter().position(|op| matches!(op, ExitOp::RenamePlaying(_))) {
                        super::reduce(state, Action::Unqueue(index), out);
                    }
                    state.queue(ExitOp::RenamePlaying(to), out);
                } else {
                    out.push(Request::Saves(SavesRequest::Rename(from.clone(), to)));
                }
            }
        }
        Action::DeleteSave(name) | Action::DeleteSaveConfirm(name)
            if state.snapshot.as_ref().is_some_and(|s| s.save == *name) =>
        {
            state.toast("The save that plays cannot be deleted.".into(), Tone::Danger)
        }
        Action::DeleteSave(name) | Action::DeleteSaveConfirm(name)
            if state.values.get("game.save").and_then(Option::as_ref).and_then(toml::Value::as_str)
                == Some(name.as_str()) =>
        {
            state.toast("The save that plays next cannot be deleted.".into(), Tone::Danger)
        }
        Action::DeleteSave(name) => {
            state.dialog = Some(Dialog {
                title: format!("Delete {name}?"),
                text: "Its files and backup go. This cannot be undone.".into(),
                tone: Tone::Danger,
                anchor: None,
                side: None,
                input: None,
                check: None,
                buttons: vec![
                    button("Cancel", None, false),
                    button("Delete", Some(Action::DeleteSaveConfirm(name.clone())), false),
                ],
            });
        }
        Action::DeleteSaveConfirm(name) => out.push(Request::Saves(SavesRequest::Delete(name.clone()))),
        Action::ExportSave(name) => out.push(Request::SaveFile {
            purpose: FilePurpose::ExportSave(name.clone()),
            suggested: format!("{name}.save"),
        }),
        Action::ImportSave => out.push(Request::PickFile(FilePurpose::ImportSave)),
        Action::ImportSaveConfirm(path, name) => {
            if let Ok(name) = SaveName::new(name) {
                out.push(Request::Saves(SavesRequest::Import(path.clone(), name)));
            }
        }
        Action::NewSave => {
            let mut dialog = name_dialog(
                "New save".into(),
                "It starts on the original's first day.",
                unique_name(state, "new", ""),
                None,
                Action::NewSaveConfirm(String::new(), false),
            );
            dialog.check = Some(("Play it from the next start".into(), true));
            state.dialog = Some(dialog);
        }
        Action::NewSaveConfirm(name, play) => {
            if let Ok(name) = SaveName::new(name) {
                state.create_and_play = play.then(|| name.clone());
                out.push(Request::Saves(SavesRequest::Create(name)));
            }
        }
        Action::PlaySave(name) => {
            if let Some(row) = state.saves.as_ref().and_then(|rows| rows.iter().find(|row| row.name == *name))
                && !matches!(
                    row.condition,
                    crate::host::SaveCondition::Ready { .. } | crate::host::SaveCondition::NeedsRecovery
                )
            {
                state.toast("This save cannot be played.".into(), Tone::Danger);
                return true;
            }
            if let Some(index) = state.ops.iter().position(|op| matches!(op, ExitOp::RecoverSave(n) if n != name)) {
                super::reduce(state, Action::Unqueue(index), out);
            }
            if let Some(row) = state.saves.as_ref().and_then(|rows| rows.iter().find(|row| row.name == *name)) {
                match &row.condition {
                    crate::host::SaveCondition::NeedsRecovery => {
                        if !state.ops.iter().any(|op| matches!(op, ExitOp::RecoverSave(n) if n == name)) {
                            state.queue(ExitOp::RecoverSave(name.clone()), out);
                        }
                    }
                    crate::host::SaveCondition::Ready { .. } => {}
                    _ => {
                        state.toast("This save cannot be played.".into(), Tone::Danger);
                        return true;
                    }
                }
            }
            super::reduce(state, Action::Set("game.save", name.to_string()), out);
            // A start over was for the save that plays now, not for the one that takes its place.
            let playing = state.snapshot.as_ref().is_some_and(|s| s.save == *name);
            if !playing
                && state.values.get("game.initialize").and_then(Option::as_ref).and_then(toml::Value::as_bool)
                    == Some(true)
            {
                super::reduce(state, Action::Set("game.initialize", "false".into()), out);
            }
        }
        Action::UnplaySave => {
            if let Some(index) = state.ops.iter().position(|op| matches!(op, ExitOp::RecoverSave(_))) {
                super::reduce(state, Action::Unqueue(index), out);
            }
            if let Some(name) = state.snapshot.as_ref().map(|s| s.save.to_string()) {
                super::reduce(state, Action::Set("game.save", name), out);
            }
        }
        Action::UndoRecover => {
            if let Some(index) = state.ops.iter().position(|op| matches!(op, ExitOp::RecoverSave(_))) {
                super::reduce(state, Action::Unqueue(index), out);
                super::reduce(state, Action::UnplaySave, out);
            }
        }
        Action::StartOver => {
            let name = state.snapshot.as_ref().map(|s| s.save.to_string()).unwrap_or_default();
            state.dialog = Some(super::dialog::confirm(
                format!("Start {name} over?"),
                "Its money and items will be replaced at the next start.".into(),
                Tone::Danger,
                "Start over",
                super::dialog::ButtonKind::Danger,
                Action::StartOverConfirm,
            ));
        }
        Action::StartOverConfirm => {
            // `game.initialize` applies to the save `game.save` names at the next start: it must name this one.
            if let Some(name) = state.snapshot.as_ref().map(|s| s.save.to_string()) {
                super::reduce(state, Action::Set("game.save", name), out);
            }
            super::reduce(state, Action::Set("game.initialize", "true".into()), out);
        }
        Action::UndoStartOver => super::reduce(state, Action::Set("game.initialize", "false".into()), out),
        _ => return false,
    }
    true
}
