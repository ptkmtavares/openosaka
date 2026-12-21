//! The Settings tab: the rail, the list of settings or presets, and the page of the selected one.
//!
//! The pages never change the state: they push [`Action`]s through [`Ctx`]. This file lays out the three columns and
//! owns what they share (the keyboard, the fade of the detail page, the knob of a switch); the columns are children.

use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};

use crate::{
    catalog::{Entry, Env},
    model::{self, SettingsView},
    tokens,
    view::{Ctx, layout, widgets},
};

mod controls;
mod detail;
mod format;
mod list;
mod paint;
mod presets;
mod rail;
mod wallpaper;

/// Identifies the option stamp named by a model event.
pub(crate) fn stamp_id(stamp: &str) -> Id {
    Id::unique(("settings-stamp", stamp))
}

/// Draws the settings spread and reports interactions through `ctx`.
pub(crate) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, spread: Rect) {
    let detail_width = layout::settings_detail(layout::viewport_width(spread));
    let spread = spread.shrink(layout::SPREAD_PAD);
    let rail_width = layout::rail(ctx.style.text);
    let rail = Rect::from_min_size(spread.min, vec2(rail_width, spread.height()));
    let detail = Rect::from_min_max(pos2(spread.right() - detail_width, spread.top()), spread.max);
    let list = Rect::from_min_max(pos2(rail.right(), spread.top()), pos2(detail.left(), spread.bottom()));
    let p = ctx.style.palette;
    layout::paint_right_page(ui.painter(), detail, p);
    let rail_rule = Rect::from_min_max(pos2(rail.right() - layout::COLUMN_RULE, rail.top()), rail.right_bottom());
    ui.painter().rect_filled(rail_rule, 0.0, p.line);
    let presets_view = ctx.state.view == SettingsView::Presets && ctx.state.settings_search.trim().is_empty();
    let rail_body =
        Rect::from_min_max(rail.min + vec2(6.0, 0.0), pos2(rail.right() - layout::COLUMN_RULE - 6.0, rail.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(rail_body), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(rail));
        rail::rail_page(ui, ctx);
    });
    ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("settings-list"), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(list));
        if presets_view {
            presets::list(ui, ctx);
        } else {
            list::list_page(ui, ctx);
        }
    });
    let subject = if presets_view {
        format!("preset:{}", ctx.state.selected_preset)
    } else {
        format!("setting:{}", ctx.state.selected_setting)
    };
    let subject_key = subject.clone();
    let subject_id = Id::unique("settings-detail-subject");
    let changed = ui.ctx().data_mut(|data| {
        let changed = data.get_temp::<String>(subject_id).as_deref() != Some(subject.as_str());
        if changed {
            data.insert_temp(subject_id, subject.clone());
        }
        changed
    });
    let fade_id = Id::unique("settings-detail-fade");
    if changed && !ctx.style.reduced_motion {
        ctx.tweens.start(fade_id, tokens::FADE_IN, ctx.now);
    }
    let progress = ctx.tweens.value(fade_id, ctx.now);
    let lift = progress.map_or(0.0, |t| tokens::FADE_IN_FROM_Y * (1.0 - t));
    ctx.nav.detail_from(detail.left() + layout::COLUMN_RULE);
    layout::detail_page(ui, detail, lift, &subject_key, |ui| {
        ui.multiply_opacity(progress.unwrap_or(1.0));
        if presets_view {
            presets::detail(ui, ctx);
        } else {
            detail::detail(ui, ctx);
        }
    });
}

/// Why `entry` cannot be used in this environment, when it cannot.
fn unavailable(ctx: &Ctx<'_>, entry: &Entry) -> Option<&'static str> {
    ctx.state.snapshot.as_ref().and_then(|s| model::availability(entry, &Env { platform: s.platform, build: s.build }))
}

/// The value of `name` as the text the registry accepts.
fn value_text(ctx: &Ctx<'_>, name: &str) -> String {
    ctx.value(name).map_or_else(String::new, |v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
}

/// The eased knob position of the switch of `name`, starting its tween when `on` changed since the last frame.
fn switch_position(ui: &Ui, ctx: &mut Ctx<'_>, name: &str, on: bool) -> f32 {
    let id = Id::unique(("settings-switch-knob", name, ctx.wallpaper));
    let changed = ui.ctx().data_mut(|data| {
        let previous = data.get_temp::<bool>(id);
        data.insert_temp(id, on);
        previous.is_some_and(|old| old != on)
    });
    widgets::switch_knob(ctx.tweens, id, on, changed, ctx.style.reduced_motion, ctx.now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog, model::Action};
    use crate::{
        host::{Build, Platform, Snapshot},
        model::State,
        motion::Tweens,
        view::style::Style,
    };
    use std::{collections::HashMap, time::Instant};

    fn open_state() -> State {
        let settings = openosaka_config::Settings::default();
        let mut state = State::new();
        state.open(Snapshot {
            wallpaper: openosaka_config::Settings::default(),
            wallpaper_own: Vec::new(),
            ops: Vec::new(),
            mods_at_start: None,
            settings: settings.clone(),
            running: settings,
            forced: Vec::new(),
            platform: Platform::X11,
            build: Build { sound: true, mods: true, wallpaper: true },
            save: Default::default(),
            playing: None,
            catalogue: Vec::new(),
        });
        state
    }

    /// Runs one frame of the page on `egui` and returns the actions the player would have made (the scroll spy's
    /// report of the group at the top is not one) and the shapes it drew.
    fn run(
        egui: &egui::Context,
        state: &State,
        size: egui::Vec2,
        palette: &'static crate::tokens::Palette,
        text: f32,
        events: Vec<egui::Event>,
    ) -> (Vec<Action>, Vec<egui::epaint::ClippedShape>) {
        let (mut actions, shapes) = run_raw(egui, state, size, palette, text, events, None);
        actions.retain(|action| !matches!(action, Action::ScrollSpy(_)));
        (actions, shapes)
    }

    /// One frame of the page with every action it reported, the scroll spy's too, as when the model asks the list to
    /// scroll to `to_group`.
    fn run_raw(
        egui: &egui::Context,
        state: &State,
        size: egui::Vec2,
        palette: &'static crate::tokens::Palette,
        text: f32,
        events: Vec<egui::Event>,
        to_group: Option<crate::catalog::Group>,
    ) -> (Vec<Action>, Vec<egui::epaint::ClippedShape>) {
        let now = Instant::now();
        let style = Style { palette, text, reduced_motion: true, now };
        let mut tweens = Tweens::default();
        let mut actions = Vec::new();
        let mut anchors = HashMap::new();
        let mut src = None;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = egui.run_ui(input, |ui| {
            let mut ctx = Ctx {
                state,
                style: &style,
                tweens: &mut tweens,
                out: &mut actions,
                anchors: &mut anchors,
                src: &mut src,
                now,
                wallpaper: false,
                nav: Default::default(),
                stickers: &Default::default(),
                wanted: Vec::new(),
                gpus: false,
                screens: false,
                sound_devices: false,
                reveal: false,
                to_group,
                focus_search: false,
            };
            show(ui, &mut ctx, Rect::from_min_size(pos2(10.0, 10.0), vec2(620.0, 350.0)));
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
        (actions, output.shapes)
    }

    fn new_context() -> egui::Context {
        let egui = egui::Context::default();
        egui.set_fonts(crate::fonts::definitions());
        egui
    }

    fn frame(state: &State, size: egui::Vec2, palette: &'static crate::tokens::Palette, text: f32) -> Vec<Action> {
        run(&new_context(), state, size, palette, text, Vec::new()).0
    }

    /// The centre of a text shape that reads exactly `label`.
    fn text_in(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.0),
            egui::epaint::Shape::Vec(items) => items.iter().find_map(|s| text_in(s, label)),
            _ => None,
        }
    }

    /// The centre of the last text shape that reads exactly `label`: the detail page paints after the list.
    fn text_centre(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Pos2> {
        shapes.iter().rev().find_map(|clipped| text_in(&clipped.shape, label))
    }

    /// The centre of the first text shape that reads exactly `label` inside `area`.
    fn text_centre_in(shapes: &[egui::epaint::ClippedShape], label: &str, area: Rect) -> Option<egui::Pos2> {
        shapes
            .iter()
            .filter(|clipped| clipped.clip_rect.intersects(area))
            .find_map(|clipped| text_in(&clipped.shape, label).filter(|at| area.contains(*at)))
    }

    /// Clicks the text `label` of the page showing `state` with the primary button and returns the actions.
    fn click(state: &State, label: &str) -> Vec<Action> {
        let egui = new_context();
        let size = vec2(640.0, 480.0);
        run(&egui, state, size, &tokens::LIGHT, 1.0, Vec::new());
        let (_, shapes) = run(&egui, state, size, &tokens::LIGHT, 1.0, Vec::new());
        let at = text_centre(&shapes, label).unwrap_or_else(|| panic!("no text `{label}` on the page"));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&egui, state, size, &tokens::LIGHT, 1.0, vec![egui::Event::PointerMoved(at)]);
        run(&egui, state, size, &tokens::LIGHT, 1.0, vec![button(true)]);
        run(&egui, state, size, &tokens::LIGHT, 1.0, vec![button(false)]).0
    }

    #[test]
    fn settings_draws_without_actions_at_supported_scales() {
        for palette in [&tokens::LIGHT, &tokens::DARK] {
            for text in [0.55, 0.85, 1.3] {
                for size in [vec2(640.0, 480.0), vec2(1920.0, 1080.0)] {
                    let actions = frame(&open_state(), size, palette, text);
                    assert!(actions.is_empty(), "untouched settings page emitted {actions:?}");
                }
            }
        }
    }

    #[test]
    fn every_setting_draws_its_detail_page() {
        for entry in catalog::entries() {
            let mut state = open_state();
            state.selected_setting = entry.key;
            state.view = SettingsView::All;
            let actions = frame(&state, vec2(640.0, 480.0), &tokens::LIGHT, 1.0);
            assert!(actions.is_empty(), "{} emitted {actions:?}", entry.key);
        }
    }

    /// Opens the detail page of `key` and clicks `label`, expecting exactly `expected`.
    fn check_click(key: &'static str, change: Option<toml::Value>, label: &str, expected: &str) {
        let mut state = open_state();
        state.selected_setting = key;
        state.view = SettingsView::All;
        if let Some(value) = change {
            state.values.insert(key, Some(value));
        }
        let actions = click(&state, label);
        assert_eq!(format!("{actions:?}"), expected, "clicking `{label}` on {key}");
    }

    #[test]
    fn clicking_a_control_asks_for_the_change() {
        check_click("display.resolution", None, "Small", "[Set(\"display.resolution\", \"small\")]");
        check_click("audio.volume", None, "+", "[Step(\"audio.volume\", 5.0)]");
        check_click("audio.volume", None, "−", "[Step(\"audio.volume\", -5.0)]");
        check_click("game.speed", None, "+", "[Set(\"game.speed\", \"1.5\")]");
        check_click("audio.volume", Some(toml::Value::Integer(70)), "Reset", "[Reset(\"audio.volume\")]");
        check_click(
            "controls.menu_key",
            Some(toml::Value::String("F10".into())),
            "F10",
            "[Capture(\"controls.menu_key\")]",
        );
        check_click("graphics.anisotropy", None, "Turn on Mipmaps", "[Fix(\"graphics.mipmaps\")]");
    }

    /// The frames of a jump to the Controls group, and a press at `label` on the second of them, while the list
    /// eases towards it: whether the scroll spy took the highlight from the group the player chose.
    fn spy_reports_during_a_jump(label: &str, area: Rect) -> bool {
        let egui = new_context();
        let mut state = open_state();
        state.view = SettingsView::All;
        let size = vec2(1280.0, 720.0);
        let run =
            |events: Vec<egui::Event>, to_group| run_raw(&egui, &state, size, &tokens::LIGHT, 1.0, events, to_group);
        run(Vec::new(), None);
        let (_, shapes) = run(Vec::new(), None);
        let at = text_centre_in(&shapes, label, area).unwrap_or_else(|| panic!("no text `{label}` on the page"));
        run(vec![egui::Event::PointerMoved(at)], Some(crate::catalog::Group::Controls));
        let press = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        let mut reported = run(vec![press], None).0;
        for _ in 0..30 {
            reported.extend(run(Vec::new(), None).0);
        }
        reported.iter().any(|action| matches!(action, Action::ScrollSpy(_)))
    }

    /// Pressing another group while the list eases to the first one is the player choosing, not touching the list: the
    /// header passing the top must not take the highlight, or the group list flickers through the groups on the way.
    #[test]
    fn a_press_on_the_group_list_does_not_hand_the_highlight_to_the_scroll_spy() {
        // The columns of the page at 620 by 350 points: the rail, then the list.
        let rail = Rect::from_min_max(pos2(0.0, 0.0), pos2(124.0, 360.0));
        let list = Rect::from_min_max(pos2(124.0, 78.0), pos2(360.0, 358.0));
        assert!(!spy_reports_during_a_jump("Basics", rail), "a press on the rail released the scroll spy");
        assert!(spy_reports_during_a_jump("Window", list), "a press on the list must release the scroll spy");
    }

    /// A presets view with a built-in preset and one of the player's, the second one selected.
    fn presets_state() -> State {
        let mut state = open_state();
        state.view = SettingsView::Presets;
        state.selected_preset = "quiet".into();
        state.presets = Some(vec![
            crate::host::PresetRow {
                name: "original".into(),
                built_in: true,
                values: vec![("graphics.anisotropy", "4".into())],
            },
            crate::host::PresetRow {
                name: "quiet".into(),
                built_in: false,
                values: vec![("graphics.anisotropy", "2".into())],
            },
        ]);
        state
    }

    #[test]
    fn presets_view_draws_and_asks_to_apply_or_delete() {
        let state = presets_state();
        for (palette, text) in [(&tokens::LIGHT, 1.0), (&tokens::DARK, 1.3)] {
            let actions = frame(&state, vec2(640.0, 480.0), palette, text);
            assert!(actions.is_empty(), "untouched presets view emitted {actions:?}");
        }
        assert_eq!(format!("{:?}", click(&state, "Apply quiet")), "[PresetApply(\"quiet\")]");
        assert_eq!(format!("{:?}", click(&state, "Delete…")), "[PresetDelete(\"quiet\")]");
        assert_eq!(format!("{:?}", click(&state, "Original")), "[SelectPreset(\"original\")]");
    }
}
