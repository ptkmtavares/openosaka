//! The middle page of the Settings tab: search, the nearest preset, and the rows grouped under sticky headers.

use egui::{Align, Rect, Sense, Ui, UiBuilder, pos2, text::LayoutJob, vec2};
use openosaka_config::keys::{Control, key};

use super::{format::display_value, presets::preset_label, switch_position, unavailable};
use crate::{
    catalog::Group,
    model::{self, Action, SettingsView, Tab},
    tokens::{self, Face, TypeStyle},
    view::{
        Ctx,
        widgets::{self, RowState},
    },
};

/// The preset line's text: 10.5 px bold, and extra bold for the name. Source: the menu design.
const STRIP: TypeStyle = TypeStyle { size: 10.5, face: Face::Bold, line: 1.35, tracking: 0.0, upper: false };
/// The preset's name in the preset line.
const STRIP_NAME: TypeStyle = TypeStyle { size: 10.5, face: Face::ExtraBold, line: 1.35, tracking: 0.0, upper: false };
/// Padding above and below the preset line's text. Source: the menu design.
const STRIP_PAD: f32 = 10.0;
/// Height of the search toolbar before its rule: its padding and the 24 px field. Source: the menu design.
const TOOLBAR_PAD: f32 = 7.0;
/// Width of the rules between toolbar, preset line and list. Source: the menu design.
const RULE: f32 = 2.0;
/// Height of the sticky header. Source: the menu design.
const HEADER_H: f32 = 28.0;

/// A header of the list: what it says and, for a group, which group it names.
struct Header {
    title: &'static str,
    japanese: &'static str,
    note: String,
    group: Option<Group>,
}

/// Draws the search field, the preset line and the list of settings.
pub(super) fn list_page(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ui.add_space(TOOLBAR_PAD);
    let mut search = ctx.state.settings_search.clone();
    let inner = ui.available_rect_before_wrap().shrink2(vec2(tokens::TOOLBAR_PAD, 0.0));
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.push_id("search", |ui| widgets::field(ui, ctx.style, &mut search, "Find a setting", true, false)).inner
        })
        .inner;
    if ctx.focus_search {
        response.request_focus();
    }
    super::super::nav::search_down(ui, &response);
    if response.changed() {
        ctx.act(&response, Action::Search(Tab::Settings, search));
    }
    ui.add_space(6.0);
    rule(ui, ctx);
    preset_strip(ui, ctx);
    let entries = model::visible_settings(ctx.state);
    let scroll_id = match ctx.state.view {
        SettingsView::Basics => "basics",
        SettingsView::Changed => "changed",
        _ => "all",
    };
    let list_area = ui.available_rect_before_wrap();
    egui::ScrollArea::vertical().id_salt(("settings", scroll_id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if entries.is_empty() {
            empty(ui, ctx);
            return;
        }
        let clip = ui.clip_rect();
        let offset = clip.top() - ui.min_rect().top();
        let basics = ctx.state.view == SettingsView::Basics && ctx.state.settings_search.trim().is_empty();
        let mut next_top: Option<f32> = None;
        let mut sticky: Option<Header> = None;
        let mut current: Option<Group> = None;
        let mut section = None;
        for entry in &entries {
            if basics && current.is_none() {
                current = Some(entry.group);
                let header = Header {
                    title: "Basics",
                    japanese: "環境設定",
                    note: "from the original panel".to_owned(),
                    group: None,
                };
                let r = group_header(ui, ctx, header.title, header.japanese, &header.note);
                if r.rect.top() <= clip.top() {
                    sticky = Some(header);
                }
            } else if !basics && current != Some(entry.group) {
                current = Some(entry.group);
                let count = entries.iter().filter(|e| e.group == entry.group).count();
                let header = Header {
                    title: entry.group.label(),
                    japanese: entry.group.japanese(),
                    note: count.to_string(),
                    group: Some(entry.group),
                };
                let r = group_header(ui, ctx, header.title, header.japanese, &header.note);
                if ctx.to_group == Some(entry.group) {
                    ui.scroll_to_rect(r.rect, Some(Align::TOP));
                }
                if r.rect.top() <= clip.top() {
                    sticky = Some(header);
                } else if next_top.is_none() {
                    next_top = Some(r.rect.top());
                }
            }
            let under = Some((entry.group, entry.section));
            if !basics && under != section {
                section = under;
                if let Some(title) = entry.section {
                    widgets::cards::list_heading(ui, ctx.style, title);
                }
            }
            row(ui, ctx, entry);
        }
        let follow = scroll_follows_user(ui, list_area, offset, ctx.to_group.is_some());
        if let Some(header) = sticky {
            if follow
                && let Some(group) = header.group
                && ctx.state.view == SettingsView::All
                && ctx.state.group != Some(group)
            {
                ctx.push(Action::ScrollSpy(group));
            }
            let rect =
                Rect::from_min_size(pos2(clip.left(), crate::view::layout::list_top(ui)), vec2(clip.width(), HEADER_H));
            let mut over = ui.new_child(UiBuilder::new().max_rect(rect));
            let bottom = next_top.map_or(clip.bottom(), |top| top.min(clip.bottom()));
            over.set_clip_rect(Rect::from_min_max(clip.min, pos2(clip.right(), bottom)));
            group_header(&mut over, ctx, header.title, header.japanese, &header.note);
        }
    });
}

/// What the list remembers of its scrolling between frames.
#[derive(Clone, Copy, Default)]
struct ScrollMemory {
    /// Scroll offset of the previous frame.
    offset: f32,
    /// Whether the list is where a jump to a group put it and nobody has touched it since.
    jumped: bool,
}

/// Whether the highlighted group may follow the list: when the list moved and the player has acted on it since a jump
/// to a group. A jump to a group near the end cannot bring its header to the top, and the list eases towards it over
/// several frames; the header on top on the way would otherwise take the highlight from the group the player chose.
/// `area` is where the list sits: a press elsewhere, such as on another group of the list of groups while the list
/// still eases towards the first, is not the player acting on the list.
fn scroll_follows_user(ui: &Ui, area: Rect, offset: f32, jump: bool) -> bool {
    let id = ui.scope_id().with("scroll-memory");
    let mut memory: ScrollMemory = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let moved = (offset - memory.offset).abs() > 0.5;
    memory.offset = offset;
    let touched = ui.input(|input| {
        let pressed = input.pointer.any_pressed().then(|| input.pointer.press_origin()).flatten();
        let wheel = input.events.iter().any(|event| matches!(event, egui::Event::MouseWheel { .. }));
        let key = input.events.iter().any(|event| matches!(event, egui::Event::Key { pressed: true, .. }));
        acts_on_list(area, pressed, input.pointer.hover_pos().filter(|_| wheel), key)
    });
    if jump {
        memory.jumped = true;
    } else if touched {
        memory.jumped = false;
    }
    let follow = moved && !memory.jumped;
    ui.data_mut(|data| data.insert_temp(id, memory));
    follow
}

/// Whether the player acted on the list of `area`: a press that began inside it, the wheel turned over it
/// (`wheeled_at` is the pointer then), or a key.
fn acts_on_list(area: Rect, pressed_at: Option<egui::Pos2>, wheeled_at: Option<egui::Pos2>, key: bool) -> bool {
    key || [pressed_at, wheeled_at].into_iter().flatten().any(|at| area.contains(at))
}

/// A header of the list with its Japanese name and its note at the right edge.
fn group_header(ui: &mut Ui, ctx: &Ctx<'_>, title: &str, japanese: &str, note: &str) -> egui::Response {
    widgets::group_header_with(ui, ctx.style, title, Some(japanese), Some(note))
}

/// A full-width rule in the line colour.
fn rule(ui: &mut Ui, ctx: &Ctx<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), RULE), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, ctx.style.palette.line);
}

/// The nearest preset and the link to the presets view.
fn preset_strip(ui: &mut Ui, ctx: &mut Ctx<'_>) {
    let p = ctx.style.palette;
    let height = STRIP_PAD + STRIP.size * STRIP.line * ctx.style.text;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.subtle);
    if let Some((preset, changes)) = ctx.state.presets.as_ref().and_then(|rows| model::nearest_preset(ctx.state, rows))
    {
        let name = preset_label(preset);
        let mut job = LayoutJob::default();
        if changes == 0 {
            job.append("Matches the preset ", 0.0, ctx.style.format(&STRIP, p.ink2));
            job.append(&name, 0.0, ctx.style.format(&STRIP_NAME, p.ink));
        } else {
            job.append(&name, 0.0, ctx.style.format(&STRIP_NAME, p.ink));
            let noun = if changes == 1 { "change" } else { "changes" };
            job.append(&format!(", with {changes} {noun}"), 0.0, ctx.style.format(&STRIP, p.ink2));
        }
        let link_w = ctx.style.galley(ui, "Presets", &tokens::LINK, p.ink2, f32::INFINITY).size().x;
        job.wrap.max_width = (rect.width() - 9.0 - link_w - 17.0).max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let g = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(pos2(rect.left() + 9.0, rect.center().y - g.size().y / 2.0), g, p.ink2);
    }
    let area = Rect::from_min_max(pos2(rect.center().x, rect.top()), pos2(rect.right() - 9.0, rect.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(area).layout(egui::Layout::right_to_left(Align::Center)), |ui| {
        let r = widgets::controls::link(ui, ctx.style, "Presets", p.ink2);
        ctx.on_click(&r, || Action::View(SettingsView::Presets));
    });
    rule(ui, ctx);
}

/// The empty list: nothing changed, or nothing matches the search.
fn empty(ui: &mut Ui, ctx: &Ctx<'_>) {
    let p = ctx.style.palette;
    let query = ctx.state.settings_search.trim();
    let (head, body) = if ctx.state.view == SettingsView::Changed && query.is_empty() {
        ("Nothing changed".to_owned(), "Every setting is at its default.".to_owned())
    } else {
        (format!("No setting matches \"{query}\""), "Try a shorter word, or a key such as frame.max_fps.".to_owned())
    };
    ui.add_space(26.0);
    for (text, ty, colour) in [(head, &tokens::GROUP, p.ink2), (body, &tokens::LABEL, p.ink3)] {
        let g = ctx.style.galley(ui, &text, ty, colour, ui.available_width() - 32.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 4.0), Sense::hover());
        ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.top()), g, colour);
    }
}

/// One setting's row, with a switch for a boolean.
fn row(ui: &mut Ui, ctx: &mut Ctx<'_>, entry: &'static crate::catalog::Entry) {
    let Some(k) = key(entry.key) else { return };
    let boolean = matches!(k.control(), Control::Bool);
    let value = if boolean {
        String::new()
    } else {
        display_value(k, ctx.state.values.get(entry.key).and_then(Option::as_ref))
    };
    let off = unavailable(ctx, entry).is_some() || model::needs(ctx.state, entry).is_some();
    let locked = ctx.state.snapshot.as_ref().is_some_and(|s| s.forced.iter().any(|forced| forced == entry.key));
    let r = ui
        .push_id(entry.key, |ui| {
            widgets::settings_row(
                ui,
                ctx.style,
                entry.label,
                &value,
                &RowState {
                    selected: ctx.state.selected_setting == entry.key,
                    changed: model::is_changed(ctx.state, entry),
                    off,
                    pending: model::pending_setting(ctx.state, entry),
                    locked,
                    trailing: if boolean { tokens::SWITCH_ROOM } else { 0.0 },
                },
            )
        })
        .inner;
    if boolean {
        let on =
            ctx.state.values.get(entry.key).and_then(Option::as_ref).and_then(toml::Value::as_bool).unwrap_or(false);
        let center_y = if r.rect.height() > tokens::ROW * ctx.style.text + 1.0 {
            r.rect.bottom() - 12.0
        } else {
            r.rect.center().y
        };
        let switch_rect =
            Rect::from_center_size(pos2(r.rect.right() - 23.0, center_y), vec2(tokens::SWITCH_W, tokens::SWITCH_H));
        let knob = switch_position(ui, ctx, entry.key, on);
        // A child, not a scope: a scope would move the list's cursor to the switch's bottom edge.
        let mut at_switch = ui.new_child(UiBuilder::new().max_rect(switch_rect).id_salt(("switch", entry.key)));
        let switch =
            widgets::mini_switch(&mut at_switch, ctx.style, entry.label, on, unavailable(ctx, entry).is_none(), knob);
        if switch.clicked() {
            ctx.act(&switch, Action::Toggle(entry.key));
        } else if r.clicked() {
            ctx.act(&r, Action::SelectSetting(entry.key));
        }
    } else if r.clicked() {
        ctx.act(&r, Action::SelectSetting(entry.key));
    }
    let selected = ctx.state.selected_setting == entry.key;
    ctx.nav_row(ui, &r, selected, Action::SelectSetting(entry.key));
    if selected && ctx.reveal {
        widgets::reveal(ui, r.rect);
    }
}
