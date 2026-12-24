//! Setting values, presets and settings actions.

use super::{Action, Event, SettingsView, State, Tone};
use crate::catalog::{Entry, Env, entries};
use crate::host::{Cue, PresetRow, PresetsRequest, Request};
use openosaka_config::is_machine_key;
use openosaka_config::keys::{Control, Key, key};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The registry default of `key`, parsed once for the whole run: the registry builds its default by parsing TOML on
/// every call, and the pages ask for it for each row on each frame. `None` when the key is unset by default.
pub(crate) fn default_of(key: &Key) -> Option<&'static toml::Value> {
    static DEFAULTS: OnceLock<HashMap<&'static str, toml::Value>> = OnceLock::new();
    DEFAULTS
        .get_or_init(|| {
            openosaka_config::keys::keys().filter_map(|key| Some((key.name, key.default_value()?))).collect()
        })
        .get(key.name)
}

/// Explains why an entry is unavailable in an environment.
pub(crate) fn availability(entry: &Entry, env: &Env) -> Option<&'static str> {
    entry.avail.and_then(|f| f(env))
}
/// Explains a dependency that is not satisfied.
pub(crate) fn needs<'a>(state: &State, entry: &'a Entry) -> Option<&'a crate::catalog::Need> {
    entry.needs.as_ref().filter(|need| {
        let value = state.values.get(need.key).and_then(Option::as_ref);
        match need.key {
            "graphics.render_scale" => value.and_then(toml::Value::as_float).is_none_or(|v| v >= 1.0),
            "game.pacing" => value.and_then(toml::Value::as_str) == Some("original"),
            _ => value.and_then(toml::Value::as_bool) != Some(true),
        }
    })
}
/// Whether a value differs from its registry default.
pub(crate) fn is_changed(state: &State, entry: &Entry) -> bool {
    key(entry.key).is_some_and(|k| state.values.get(k.name).and_then(Option::as_ref) != default_of(k))
}
/// Whether a non-live setting differs from the value at startup.
pub(crate) fn pending_setting(state: &State, entry: &Entry) -> bool {
    key(entry.key).is_some_and(|k| k.live().is_none() && state.values.get(k.name) != state.running.get(k.name))
}
/// A short list-row representation of a value.
pub(crate) fn summary(key: &Key, value: Option<&toml::Value>) -> String {
    let Some(value) = value else {
        return "Default".to_owned();
    };
    match (key.control(), value) {
        (Control::Path, toml::Value::String(path)) => path
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .map_or_else(|| "Default".to_owned(), |name| format!("…/{name}")),
        (Control::FloatList, toml::Value::Array(items)) => format!("{} steps", items.len()),
        (_, toml::Value::String(s)) if s.is_empty() => "Default".to_owned(),
        (Control::Binding, toml::Value::String(text)) => binding_label(text),
        (_, toml::Value::String(text)) if key.name == "wallpaper.output" && text != "all" => {
            openosaka_config::output_names(text).join(", ")
        }
        (_, toml::Value::String(s)) => crate::catalog::entry(key.name)
            .and_then(|e| e.options.iter().find(|o| o.value == s))
            .map_or_else(|| picture_name(key, s), |o| o.label.to_owned()),
        (_, toml::Value::Boolean(on)) => (if *on { "On" } else { "Off" }).to_owned(),
        (_, v) => v.to_string(),
    }
}

/// The `wallpaper.output` text after the player toggles the screen `name`: the screens it lists in the order of
/// `known`, `all` when none or every known one is left.
pub(crate) fn screen_value(current: &str, name: &str, known: &[crate::host::Screen]) -> String {
    let listed: Vec<String> = if current == "all" { Vec::new() } else { openosaka_config::output_names(current) };
    let mut chosen: Vec<&str> = listed.iter().map(String::as_str).filter(|listed| *listed != name).collect();
    if !listed.iter().any(|listed| listed == name) {
        chosen.push(name);
    }
    // The screens that are here keep the order they are listed in, those that are not here follow.
    chosen.sort_by_key(|chosen| known.iter().position(|screen| screen.name == *chosen).unwrap_or(known.len()));
    let every = !known.is_empty() && known.iter().all(|screen| chosen.contains(&screen.name.as_str()));
    if chosen.is_empty() || every { "all".to_owned() } else { openosaka_config::output_spec(&chosen) }
}

/// The file name of a startup picture: its path is long, and the name says which it is.
fn picture_name(key: &Key, value: &str) -> String {
    if key.name == "window.splash" {
        value.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(value).to_owned()
    } else {
        value.to_owned()
    }
}

/// A binding as a person reads it: `mouse:right` is "Right button", `wheel` is "Wheel", `ctrl+F9` is "Ctrl+F9".
pub(crate) fn binding_label(text: &str) -> String {
    let (modifiers, key) = text.rsplit_once('+').map_or(("", text), |(modifiers, key)| (modifiers, key));
    let key = match key.to_ascii_lowercase().as_str() {
        "mouse:left" => "Left button".to_owned(),
        "mouse:right" => "Right button".to_owned(),
        "mouse:middle" => "Middle button".to_owned(),
        "wheel" => "Wheel".to_owned(),
        "off" => "Off".to_owned(),
        _ => key.to_owned(),
    };
    modifiers
        .split('+')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut letters = part.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .chain(std::iter::once(key))
        .collect::<Vec<_>>()
        .join("+")
}
/// Entries matching the search and current settings filter.
pub(crate) fn visible_settings(state: &State) -> Vec<&'static Entry> {
    let query = state.settings_search.trim().to_lowercase();
    entries()
        .filter(|entry| {
            if !query.is_empty() {
                entry.label.to_lowercase().contains(&query)
                    || entry.key.contains(&query)
                    || entry.about.to_lowercase().contains(&query)
                    || entry.options.iter().any(|o| o.label.to_lowercase().contains(&query))
            } else {
                match state.view {
                    SettingsView::Basics => entry.basics,
                    SettingsView::Changed => is_changed(state, entry),
                    SettingsView::Group(group) => entry.group == group,
                    SettingsView::Presets => false,
                    SettingsView::All => true,
                }
            }
        })
        .collect()
}
/// What applying `preset` whole would change, against the values shown: every setting that is not the machine's at
/// the preset's value or else its default, and the machine's settings the preset names. `None` unsets a setting.
fn target_differences<'a>(
    state: &'a State,
    preset: &'a PresetRow,
) -> impl Iterator<Item = (&'static str, Option<toml::Value>)> + 'a {
    let differs = |name: &str, target: Option<&toml::Value>| state.values.get(name).map(Option::as_ref) != Some(target);
    let shared = openosaka_config::keys::keys().filter(|key| !is_machine_key(key.name)).filter_map(move |key| {
        let named =
            preset.values.iter().find(|(name, _)| *name == key.name).and_then(|(_, text)| key.parse_cli(text).ok());
        differs(key.name, named.as_ref().or_else(|| default_of(key)))
            .then(|| (key.name, named.or_else(|| default_of(key).cloned())))
    });
    shared
        .chain(named_values(preset).filter(move |(name, value)| is_machine_key(name) && differs(name, value.as_ref())))
}
/// The settings `preset` names with the values it gives them, without those it gives an unusable value.
fn named_values(preset: &PresetRow) -> impl Iterator<Item = (&'static str, Option<toml::Value>)> + '_ {
    preset.values.iter().filter_map(|(name, text)| {
        let key = key(name)?;
        Some((key.name, Some(key.parse_cli(text).ok()?)))
    })
}
/// Differences the preset would write. The default preset writes every setting back; another one, what it names.
pub(crate) fn preset_changes(state: &State, preset: &PresetRow) -> Vec<(&'static str, Option<toml::Value>)> {
    if preset.name == "default" {
        target_differences(state, preset).collect()
    } else {
        named_values(preset).filter(|(name, value)| state.values.get(name) != Some(value)).collect()
    }
}
/// The closest preset and its count of differences.
pub(crate) fn nearest_preset<'a>(state: &State, presets: &'a [PresetRow]) -> Option<(&'a PresetRow, usize)> {
    presets.iter().map(|preset| (preset, target_differences(state, preset).count())).min_by_key(|(_, count)| *count)
}
fn cli(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}
/// What a write of `pairs` has to write with it: the clipped window and borderless full screen exclude each other, and a
/// start with both set is refused, so choosing one turns the other off.
fn excluded_by(state: &State, pairs: &[(&'static str, Option<String>)]) -> Option<(&'static str, Option<String>)> {
    let now = |name| state.values.get(name).and_then(Option::as_ref);
    let writes = |name| pairs.iter().any(|(written, _)| *written == name);
    pairs.iter().find_map(|(name, value)| match (*name, value.as_deref()) {
        ("window.clip", Some("true"))
            if !writes("window.fullscreen")
                && now("window.fullscreen").and_then(toml::Value::as_str) == Some("borderless") =>
        {
            Some(("window.fullscreen", Some("windowed".to_owned())))
        }
        ("window.fullscreen", Some("borderless"))
            if !writes("window.clip") && now("window.clip").and_then(toml::Value::as_bool) == Some(true) =>
        {
            Some(("window.clip", Some("false".to_owned())))
        }
        _ => None,
    })
}
fn write(state: &mut State, mut pairs: Vec<(&'static str, Option<String>)>, out: &mut Vec<Request>) {
    pairs.extend(excluded_by(state, &pairs));
    let mut before = Vec::new();
    let mut parsed = Vec::new();
    for (name, value) in &pairs {
        let Some(k) = key(name) else {
            return;
        };
        let v = match value {
            Some(text) => match k.parse_cli(text) {
                Ok(value) => Some(value),
                Err(error) => {
                    state.toast(error.to_string(), Tone::Danger);
                    return;
                }
            },
            None => default_of(k).cloned(),
        };
        before.push((k.name, state.values.get(k.name).cloned().flatten()));
        parsed.push((k.name, v));
    }
    if parsed.iter().all(|(name, value)| state.values.get(name) == Some(value)) {
        return;
    }
    for (name, value) in parsed {
        state.events.push(Event::Stamp(name, value.as_ref().map_or_else(|| "default".to_owned(), cli)));
        state.values.insert(name, value);
        state.drafts.remove(name);
        if let Some(k) = key(name) {
            if k.live().is_some() {
                state.events.push(Event::Applied(name));
            } else {
                state.events.push(Event::Queued { from: None });
            }
        }
    }
    state.writes.push_back(before);
    out.push(Request::Write(pairs));
}
/// Whether the wallpaper can have a value of its own for `name`: a setting both frontends share, with a control the
/// menu can show twice. Source: the menu design (choice, binding and range controls), and the name choices (the graphics
/// card, the sound device) that are text in the settings file.
pub(crate) fn wallpaper_overridable(name: &str) -> bool {
    key(name).is_some_and(|k| {
        k.scope == openosaka_config::Scope::Shared
            && matches!(
                k.control(),
                Control::Bool
                    | Control::Choice(_)
                    | Control::Scale { .. }
                    | Control::SignedScale { .. }
                    | Control::UInt { .. }
                    | Control::Binding
                    | Control::Text
            )
    })
}
/// The wallpaper's own value of `name` as the text the registry accepts.
fn wallpaper_text(value: Option<&toml::Value>) -> Option<String> {
    value.map(cli)
}
/// Takes the wallpaper's own value of `name`, or gives it one that starts at the shared value.
fn override_wallpaper(state: &mut State, name: &'static str, own: bool, out: &mut Vec<Request>) {
    if !wallpaper_overridable(name) || state.wp.contains_key(name) == own {
        return;
    }
    let before = state.wp.get(name).cloned();
    if own {
        let shared = state.values.get(name).cloned().flatten();
        let Some(text) = wallpaper_text(shared.as_ref()) else { return };
        state.wp.insert(name, shared);
        out.push(Request::WriteWallpaper(vec![(name, Some(text))]));
    } else {
        state.wp.remove(name);
        out.push(Request::WriteWallpaper(vec![(name, None)]));
    }
    state.wp_writes.push_back(vec![(name, before)]);
}
/// The entry whose confirmation a write of `text` to `name` needs: the settings that leave no way back to this menu
/// or stop the game from saving.
fn needs_confirmation(name: &str, text: &str) -> Option<&'static Entry> {
    let disruptive = (name == "window.menu" && text == "original") || (name == "game.persistence" && text == "false");
    disruptive.then(|| crate::catalog::entry(name)).flatten().filter(|entry| entry.confirm.is_some())
}
/// The settings a new preset holds: those that differ from their defaults and belong to a way of playing, not to the
/// machine. The window size is two settings that a preset sets together or not at all.
pub(super) fn preset_keys(state: &State) -> Vec<&'static str> {
    const SIZE: [&str; 2] = ["window.width", "window.height"];
    let mut keys: Vec<&'static str> = entries()
        .filter(|entry| !is_machine_key(entry.key) && is_changed(state, entry))
        .map(|entry| entry.key)
        .collect();
    if keys.iter().any(|key| SIZE.contains(key)) {
        for side in SIZE {
            if !keys.contains(&side) {
                keys.push(side);
            }
        }
    }
    keys
}
/// Applies the preset `name` as one write. A change that needs a confirmation on its own (`window.menu = "original"`)
/// asks first, as it does when it is the only change.
fn apply_preset(state: &mut State, name: &str, confirmed: bool, out: &mut Vec<Request>) {
    let Some(preset) = state.presets.as_ref().and_then(|presets| presets.iter().find(|preset| preset.name == name))
    else {
        return;
    };
    let pairs: Vec<_> =
        preset_changes(state, preset).into_iter().map(|(key, value)| (key, value.as_ref().map(cli))).collect();
    if !confirmed && let Some(entry) = pairs.iter().find_map(|(key, value)| needs_confirmation(key, value.as_deref()?))
    {
        state.dialog = Some(super::dialog::confirm(
            format!("Apply {name}?"),
            entry.confirm.unwrap_or_default().into(),
            Tone::Warn,
            "Apply",
            super::dialog::ButtonKind::Primary,
            Action::PresetApplyConfirmed(name.to_owned()),
        ));
        return;
    }
    let id = state.snapshots.len();
    state.snapshots.push(state.values.clone());
    write(state, pairs, out);
    state.events.push(Event::Toast {
        text: format!("Applied {name}"),
        tone: Tone::Info,
        undo: Some(Box::new(Action::UndoSnapshot(id))),
    });
}
/// Why the binding `binding` cannot go to `name`, when the wheel is involved: only Zoom takes the wheel, and Zoom takes
/// nothing else. Source: the registry rule `ZoomNotWheel` and `WheelNotZoom`.
fn wheel_refusal(name: &str, binding: Option<openosaka_config::Binding>) -> Option<&'static str> {
    let wheel = binding.map(|binding| matches!(binding.trigger, openosaka_config::Trigger::Wheel));
    match (name == "controls.zoom_key", wheel) {
        (true, Some(false)) => Some("Zoom is the wheel: turn the wheel to set it."),
        (false, Some(true)) => Some("Only Zoom can use the wheel."),
        _ => None,
    }
}
fn refuse_binding(state: &mut State, out: &mut Vec<Request>, message: String) {
    state.capture_error = Some(message);
    out.push(Request::Cue(Cue::Error));
}

/// The setting an action edits, when it edits one.
fn edited(action: &Action) -> Option<&'static str> {
    match action {
        Action::Set(name, _)
        | Action::Toggle(name)
        | Action::Step(name, _)
        | Action::Drag(name, _)
        | Action::DragEnd(name)
        | Action::Reset(name)
        | Action::Capture(name) => Some(name),
        _ => None,
    }
}
/// Runs an edit of the wallpaper's own value as the same edit of the shared one, with the shared value set aside: what
/// the edit writes goes to the wallpaper's table and what it changes is the wallpaper's value. The edit never makes
/// the running game or the next start pending, for neither reads it.
fn on_wallpaper(state: &mut State, action: &Action, out: &mut Vec<Request>) {
    let (name, action) = match action {
        Action::Bind(text) => {
            // The capture of a wallpaper binding: no conflict dialog, the wallpaper's table is its own.
            let Some(name) = state.capture.filter(|_| state.capture_wp) else { return };
            match openosaka_config::Binding::parse(text) {
                Ok(binding) => {
                    if let Some(refusal) = wheel_refusal(name, binding) {
                        refuse_binding(state, out, refusal.into());
                        return;
                    }
                }
                Err(error) => {
                    refuse_binding(state, out, error.to_string());
                    return;
                }
            }
            state.capture = None;
            state.capture_wp = false;
            state.capture_error = None;
            (name, Action::Set(name, text.clone()))
        }
        Action::Capture(name) => {
            let was = state.capture == Some(*name) && state.capture_wp;
            super::reduce(state, Action::Capture(name), out);
            state.capture_wp = state.capture.is_some() && !was;
            return;
        }
        Action::Reset(name) => {
            let default = key(name).and_then(default_of).map(cli).unwrap_or_default();
            (*name, Action::Set(name, default))
        }
        other => {
            let Some(name) = edited(other) else {
                super::reduce(state, other.clone(), out);
                return;
            };
            (name, other.clone())
        }
    };
    let Some(own) = state.wp.get(name).cloned() else { return };
    let shared = state.values.insert(name, own);
    let (events, writes, requests) = (state.events.len(), state.writes.len(), out.len());
    super::reduce(state, action, out);
    let edited = state.values.insert(name, shared.flatten()).flatten();
    // The value the edit left is the wallpaper's; nothing else of the edit means anything for the wallpaper.
    state.wp.insert(name, edited);
    state.events.truncate(events);
    let moved: Vec<_> = state.writes.drain(writes..).collect();
    for before in moved {
        state.wp_writes.push_back(before.into_iter().map(|(key, value)| (key, Some(value))).collect());
    }
    for request in &mut out[requests..] {
        if let Request::Write(pairs) = request {
            *request = Request::WriteWallpaper(std::mem::take(pairs));
        }
    }
}
pub(super) fn reduce(state: &mut State, action: &Action, out: &mut Vec<Request>) -> bool {
    match action {
        Action::Set(name, text) if needs_confirmation(name, text).is_some() => {
            if let Some(entry) = needs_confirmation(name, text) {
                state.dialog = Some(super::dialog::confirm(
                    format!("{}?", entry.label),
                    entry.confirm.unwrap_or_default().into(),
                    Tone::Warn,
                    "Change it",
                    super::dialog::ButtonKind::Primary,
                    Action::SetConfirmed(name, text.clone()),
                ));
            }
        }
        Action::Set(name, text) | Action::SetConfirmed(name, text) | Action::TextCommit(name, text) => {
            write(state, vec![(name, Some(text.clone()))], out)
        }
        Action::Drag(name, text) => {
            if let (Some(k), Ok(value)) = (key(name), text.parse::<f64>()) {
                let value = match k.control() {
                    Control::UInt { min, max } => (value.clamp(min as f64, max as f64).round() as u64).to_string(),
                    Control::Scale { min, max } | Control::SignedScale { min, max } => {
                        value.clamp(f64::from(min), f64::from(max)).to_string()
                    }
                    _ => text.clone(),
                };
                write(state, vec![(name, Some(value))], out);
            }
        }
        Action::Reset(name) => write(state, vec![(name, None)], out),
        Action::Override(name, own) => override_wallpaper(state, name, *own, out),
        Action::OnWallpaper(inner) => on_wallpaper(state, inner, out),
        Action::SizeSet(name, value) => {
            if let Some(k) = key(name)
                && let Control::UInt { min, max } = k.control()
            {
                // The registry takes the two sides together: the other one is saved as it shows.
                let other = if *name == "window.width" { "window.height" } else { "window.width" };
                let mut pairs = vec![(*name, Some(value.clamp(&min, &max).to_string()))];
                if let Some(text) = state.values.get(other).and_then(Option::as_ref).map(cli) {
                    pairs.push((other, Some(text)));
                }
                write(state, pairs, out);
            }
        }
        Action::Fix(name) => write(state, vec![(name, Some("true".to_owned()))], out),
        Action::Toggle(name) => {
            let value = state.values.get(name).and_then(Option::as_ref).and_then(toml::Value::as_bool).unwrap_or(false);
            super::reduce(state, Action::Set(name, (!value).to_string()), out);
        }
        Action::Step(name, delta) => {
            let value = state
                .values
                .get(name)
                .and_then(Option::as_ref)
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
                .unwrap_or(0.0);
            if let Some(k) = key(name) {
                let value = value + delta;
                let text = match k.control() {
                    Control::UInt { min, max } => (value.clamp(min as f64, max as f64).round() as u64).to_string(),
                    Control::Scale { min, max } | Control::SignedScale { min, max } => {
                        value.clamp(f64::from(min), f64::from(max)).to_string()
                    }
                    _ => value.to_string(),
                };
                super::reduce(state, Action::Set(name, text), out);
            }
        }
        Action::UndoSetting(name) => {
            let value = state.running.get(name).cloned().flatten().map(|v| cli(&v));
            write(state, vec![(name, value)], out);
        }
        Action::Draft(name, text) => {
            state.drafts.insert(name, text.clone());
        }
        Action::Browse(name) => out.push(Request::PickFolder { key: name }),
        Action::Capture(name) => {
            state.capture_error = None;
            state.capture = if state.capture == Some(name) { None } else { Some(name) }
        }
        Action::CaptureCancel => {
            state.capture = None;
            state.capture_wp = false;
            state.capture_error = None;
        }
        Action::Bind(value) if state.capture_wp => on_wallpaper(state, &Action::Bind(value.clone()), out),
        Action::Bind(value) => {
            if let Some(name) = state.capture {
                let binding = match openosaka_config::Binding::parse(value) {
                    Ok(binding) => binding,
                    Err(error) => {
                        refuse_binding(state, out, error.to_string());
                        return true;
                    }
                };
                if let Some(refusal) = wheel_refusal(name, binding) {
                    refuse_binding(state, out, refusal.into());
                    return true;
                }
                if let Some(binding) = binding {
                    let panel = ["controls.back_key", "controls.peek_key", "controls.search_key"].contains(&name);
                    if panel && !matches!(binding.trigger, openosaka_config::Trigger::Key(_)) {
                        refuse_binding(state, out, "Only a keyboard key can do this.".into());
                        return true;
                    }
                    if (panel || name == "controls.exit_key")
                        && matches!(binding.trigger, openosaka_config::Trigger::Key(key) if openosaka_config::MENU_NAVIGATION_KEYS.contains(&key))
                    {
                        refuse_binding(state, out, format!("{value} moves through this menu, so it cannot do this."));
                        return true;
                    }
                    if let Some(other) = entries().find(|e| {
                        e.key != name
                            && key(e.key).is_some_and(|k| matches!(k.control(), Control::Binding))
                            && !openosaka_config::bindings_may_share(name, e.key)
                            && state
                                .values
                                .get(e.key)
                                .and_then(Option::as_ref)
                                .and_then(toml::Value::as_str)
                                .and_then(|v| openosaka_config::Binding::parse(v).ok())
                                .flatten()
                                == Some(binding)
                    }) {
                        state.capture = None;
                        state.dialog = Some(super::dialog::confirm(
                            format!("{} already does {}", binding_label(value), other.label),
                            "Give it to this action and turn the other off?".into(),
                            Tone::Info,
                            "Swap",
                            super::dialog::ButtonKind::Primary,
                            Action::SwapBinding(name, other.key, value.clone()),
                        ));
                        return true;
                    }
                }
                state.capture = None;
                state.capture_error = None;
                write(state, vec![(name, Some(value.clone()))], out);
            }
        }
        Action::SwapBinding(name, other, value) => {
            write(state, vec![(name, Some(value.clone())), (other, Some("off".to_owned()))], out)
        }
        Action::ListDelete(name, index) => {
            if let Some(Some(toml::Value::Array(values))) = state.values.get(name)
                && values.len() > 1
                && *index < values.len()
            {
                let mut values = values.clone();
                values.remove(*index);
                write(state, vec![(name, Some(cli(&toml::Value::Array(values))))], out);
            }
        }
        Action::ListAdd(name, number) => {
            if let Some(Some(toml::Value::Array(values))) = state.values.get(name) {
                if *number <= 0.0 {
                    state.toast("A speed is a number above 0".into(), Tone::Info);
                    return true;
                }
                let mut values = values.clone();
                if !values.iter().any(|v| v.as_float() == Some(*number)) {
                    values.push(toml::Value::Float(*number));
                }
                values.sort_by(|a, b| a.as_float().unwrap_or(0.0).total_cmp(&b.as_float().unwrap_or(0.0)));
                write(state, vec![(name, Some(cli(&toml::Value::Array(values))))], out);
            }
        }
        Action::PresetApply(name) => apply_preset(state, name, false, out),
        Action::PresetApplyConfirmed(name) => apply_preset(state, name, true, out),
        Action::UndoSnapshot(id) => {
            if let Some(snapshot) = state.snapshots.get(*id) {
                let pairs = snapshot
                    .iter()
                    .filter(|(key, value)| state.values.get(**key) != Some(*value))
                    .map(|(key, value)| (*key, value.as_ref().map(cli)))
                    .collect();
                write(state, pairs, out);
            }
        }
        Action::PresetNew => {
            let changed = !preset_keys(state).is_empty();
            state.dialog = Some(super::Dialog {
                title: "Save these settings as a preset".into(),
                text: "Folders, the seed, the save and the start mode stay out.".into(),
                tone: Tone::Info,
                anchor: None,
                side: None,
                input: Some(super::DialogInput {
                    value: String::new(),
                    touched: false,
                    rule: super::InputRule::Preset,
                }),
                check: None,
                buttons: vec![
                    super::Button {
                        kind: super::dialog::ButtonKind::Normal,
                        label: "Cancel".into(),
                        action: None,
                        disabled: false,
                        needs_valid: false,
                        focus: !changed,
                    },
                    super::Button {
                        kind: super::dialog::ButtonKind::Primary,
                        label: "Save preset".into(),
                        action: Some(Action::PresetSave(String::new())),
                        disabled: !changed,
                        needs_valid: true,
                        focus: changed,
                    },
                ],
            });
        }
        Action::PresetDelete(name) => {
            state.dialog = Some(super::dialog::confirm(
                format!("Delete the preset {name}?"),
                "Settings it already wrote stay as they are.".into(),
                Tone::Danger,
                "Delete",
                super::dialog::ButtonKind::Danger,
                Action::PresetDeleteConfirm(name.clone()),
            ));
        }
        Action::PresetSave(name) => {
            let keys = preset_keys(state);
            out.push(Request::Presets(PresetsRequest::Create { name: name.clone(), keys }));
        }
        Action::PresetDeleteConfirm(name) => out.push(Request::Presets(PresetsRequest::Delete(name.clone()))),
        Action::DragEnd(name) => {
            if let Some(k) = key(name) {
                if k.live().is_some() {
                    state.events.push(Event::Applied(name));
                } else if state.values.get(name) != state.running.get(name) {
                    state.events.push(Event::Queued { from: None });
                }
            }
        }
        _ => return false,
    }
    true
}
