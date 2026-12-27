//! Data-only confirmation dialogs.

use super::{Action, State, reduce as dispatch};
use crate::host::{Cue, Request};
/// Where the bubble is anchored after its first placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BubbleSide {
    /// Bubble above its anchor.
    Above,
    /// Bubble below its anchor.
    Below,
}
/// Visual severity of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Informational message.
    Info,
    /// Warning message.
    Warn,
    /// Destructive or failure message.
    Danger,
}
/// Visual role of a dialog button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    /// Secondary action.
    Normal,
    /// Main action.
    Primary,
    /// Destructive action.
    Danger,
    /// Quit action.
    Plum,
}
/// A name validation rule.
#[derive(Debug, Clone)]
pub(crate) enum InputRule {
    /// Save name, excluding the original name during rename.
    Save { except: Option<String> },
    /// Preset name.
    Preset,
}
/// An editable dialog field.
#[derive(Debug, Clone)]
pub(crate) struct DialogInput {
    /// Current field contents.
    pub(crate) value: String,
    /// Whether the field has been edited.
    pub(crate) touched: bool,
    /// Validation applied before activation.
    pub(crate) rule: InputRule,
}
/// A button and the action dispatched on activation.
#[derive(Debug, Clone)]
pub(crate) struct Button {
    /// Visual role.
    pub(crate) kind: ButtonKind,
    /// Button label.
    pub(crate) label: String,
    /// Action dispatched when pressed, or none for Cancel.
    pub(crate) action: Option<Action>,
    /// Whether the button is disabled.
    pub(crate) disabled: bool,
    /// Whether field validation must succeed.
    pub(crate) needs_valid: bool,
    /// Whether the button receives initial focus.
    pub(crate) focus: bool,
}
/// Bubble content. `side` is set by the view and kept while the bubble is open and the window keeps its size.
#[derive(Debug, Clone)]
pub(crate) struct Dialog {
    /// Dialog heading.
    pub(crate) title: String,
    /// Explanatory text.
    pub(crate) text: String,
    /// Visual severity.
    pub(crate) tone: Tone,
    /// Control that opened the bubble, if available.
    pub(crate) anchor: Option<egui::Id>,
    /// Placement chosen by the view, retained while open.
    pub(crate) side: Option<BubbleSide>,
    /// Optional editable field.
    pub(crate) input: Option<DialogInput>,
    /// Optional checkbox label and current value.
    pub(crate) check: Option<(String, bool)>,
    /// Buttons in display order.
    pub(crate) buttons: Vec<Button>,
}
/// Creates a confirmation with Cancel focused.
pub(super) fn confirm(
    title: String,
    text: String,
    tone: Tone,
    label: &str,
    kind: ButtonKind,
    action: Action,
) -> Dialog {
    Dialog {
        title,
        text,
        tone,
        anchor: None,
        side: None,
        input: None,
        check: None,
        buttons: vec![
            Button {
                label: "Cancel".into(),
                kind: ButtonKind::Normal,
                action: None,
                disabled: false,
                needs_valid: false,
                focus: true,
            },
            Button {
                label: label.into(),
                kind,
                action: Some(action),
                disabled: false,
                needs_valid: false,
                focus: false,
            },
        ],
    }
}
pub(super) fn reduce(state: &mut State, action: &Action, out: &mut Vec<Request>) -> bool {
    match action {
        Action::DialogInput(value) => {
            if let Some(input) = state.dialog.as_mut().and_then(|d| d.input.as_mut()) {
                input.value.clone_from(value);
                input.touched = true;
            }
        }
        Action::DialogCheck(value) => {
            if let Some((_, checked)) = state.dialog.as_mut().and_then(|d| d.check.as_mut()) {
                *checked = *value;
            }
        }
        Action::DialogClose => state.dialog = None,
        Action::DialogPress(index) => {
            let Some(dialog) = state.dialog.as_ref() else {
                return true;
            };
            let Some(button) = dialog.buttons.get(*index) else {
                return true;
            };
            if button.disabled
                || button.needs_valid
                    && dialog
                        .input
                        .as_ref()
                        .is_some_and(|input| super::input_error(state, &input.rule, &input.value).is_some())
            {
                return true;
            }
            let action = button.action.clone();
            let destructive = button.kind == ButtonKind::Danger;
            let input = dialog.input.as_ref().map(|v| v.value.clone()).unwrap_or_default();
            let checked = dialog.check.as_ref().is_some_and(|(_, v)| *v);
            state.dialog = None;
            if let Some(action) = action {
                // The reply distinguishes a successful deletion from one the host refused.
                if !matches!(action, Action::DeleteSaveConfirm(_) | Action::PresetDeleteConfirm(_)) {
                    out.push(Request::Cue(if destructive { Cue::Delete } else { Cue::Apply }));
                }
                let action = match action {
                    Action::CopySaveConfirm(from, _) => Action::CopySaveConfirm(from, input),
                    Action::RenameSaveConfirm(from, _) => Action::RenameSaveConfirm(from, input),
                    Action::NewSaveConfirm(_, _) => Action::NewSaveConfirm(input, checked),
                    Action::ImportSaveConfirm(path, _) => Action::ImportSaveConfirm(path, input),
                    Action::PresetSave(_) => Action::PresetSave(input),
                    other => other,
                };
                dispatch(state, action, out);
            }
        }
        _ => return false,
    }
    true
}
