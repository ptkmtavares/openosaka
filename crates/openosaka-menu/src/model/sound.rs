//! Selects feedback for changes made by the reducer, independently of how controls draw or receive input.

use super::{Action, Event, SettingsView, State, Tab, Tone};
use crate::host::{Cue, Request};

pub(super) struct Feedback {
    panels: [bool; 3],
    events: usize,
    requests: usize,
}

impl Feedback {
    pub(super) fn observe(state: &State, requests: &[Request]) -> Self {
        Self { panels: panels(state), events: state.events.len(), requests: requests.len() }
    }

    pub(super) fn finish(self, state: &State, out: &mut Vec<Request>, input: Option<Cue>, write: Option<Cue>) {
        let requests = &out[self.requests..];
        let mut toasts = state.events[self.events..].iter().filter_map(|event| match event {
            Event::Toast { tone, .. } => Some(*tone),
            _ => None,
        });
        let cue = if toasts.clone().any(|tone| tone == Tone::Danger) {
            Some(Cue::Error)
        } else if requests.iter().any(|request| matches!(request, Request::Resume | Request::Quit | Request::Restart)) {
            None
        } else if let Some(input) = input {
            Some(input)
        } else if requests.iter().any(|request| matches!(request, Request::Cue(_))) {
            None
        } else if write.is_some()
            && requests.iter().any(|request| matches!(request, Request::Write(_) | Request::WriteWallpaper(_)))
        {
            write
        } else {
            let current = panels(state);
            if current.iter().zip(self.panels).any(|(&after, before)| after && !before) {
                Some(Cue::PanelOpen)
            } else if current.iter().zip(self.panels).any(|(&after, before)| !after && before) {
                Some(Cue::PanelClose)
            } else if toasts.next().is_some() {
                Some(Cue::Notice)
            } else {
                None
            }
        };
        if let Some(cue) = cue {
            out.push(Request::Cue(cue));
        }
    }
}

fn panels(state: &State) -> [bool; 3] {
    [state.dialog.is_some(), state.sheet, state.shelf.is_some()]
}

pub(super) fn interaction(state: &State, action: &Action) -> Option<Cue> {
    let moved = match action {
        Action::Tab(tab) => state.tab != *tab,
        Action::View(SettingsView::Group(group)) => {
            state.view != SettingsView::All || state.group != Some(*group) || !state.settings_search.is_empty()
        }
        Action::View(view) => state.view != *view || !state.settings_search.is_empty(),
        Action::SelectSetting(key) => state.selected_setting != *key,
        Action::SelectPreset(name) => state.selected_preset != *name,
        Action::SelectSave(name) => state.selected_save.as_ref() != Some(name),
        Action::SelectMod(id) => state.selected_mod.as_ref() != Some(id),
        Action::SaveSort(sort) => state.save_sort != *sort,
        Action::ModFilter(filter) => state.mod_filter != *filter,
        Action::ShelfClass(class) => state.shelf.as_ref().is_some_and(|shelf| shelf.class != *class),
        Action::GotoSetting(key) => state.tab != Tab::Settings || state.selected_setting != *key,
        Action::GotoSave => {
            state.tab != Tab::Saves
                || state.snapshot.as_ref().is_some_and(|s| Some(&s.save) != state.selected_save.as_ref())
        }
        Action::GotoMod(id) => state.tab != Tab::Mods || state.selected_mod.as_ref() != Some(id),
        Action::Slide(up) => return Some(step(*up)),
        _ => false,
    };
    moved.then_some(Cue::Move)
}

pub(super) fn write_cue(state: &State, action: &Action) -> Option<Cue> {
    let (action, values) = match action {
        Action::OnWallpaper(action) => (action.as_ref(), &state.wp),
        _ => (action, &state.values),
    };
    match action {
        Action::Drag(..) => None,
        Action::Toggle(key) => {
            let on = values.get(key).and_then(Option::as_ref).and_then(toml::Value::as_bool).unwrap_or(false);
            Some(if on { Cue::ToggleOff } else { Cue::ToggleOn })
        }
        Action::Override(_, on) => Some(if *on { Cue::ToggleOn } else { Cue::ToggleOff }),
        Action::Step(_, delta) => Some(step(*delta > 0.0)),
        Action::ListDelete(..) => Some(Cue::Delete),
        _ => Some(Cue::Apply),
    }
}

fn step(up: bool) -> Cue {
    if up { Cue::StepUp } else { Cue::StepDown }
}
