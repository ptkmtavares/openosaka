//! The saves list and its selected save.
use std::time::SystemTime;

use crate::{
    host::{SaveCondition, SaveRow},
    model::{Action, SaveSort, Tab},
    tokens,
    view::{
        Ctx, icons, layout, shapes,
        style::{Style, Tone},
        widgets::{
            self, ButtonKind, accessories,
            cards::{self, StickerClass},
            controls,
        },
    },
};
use egui::{Align2, Id, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

/// Draws the saves list and the selected save inside the spread.
pub(crate) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, spread: Rect) {
    let viewport_width = layout::viewport_width(spread);
    let spread = layout::snap(ui, spread.shrink(layout::SPREAD_PAD));
    let split = spread.right() - layout::other_detail(viewport_width).min(spread.width());
    let left = Rect::from_min_max(spread.min, pos2(split, spread.bottom()));
    let right = Rect::from_min_max(pos2(split, spread.top()), spread.max);
    layout::paint_right_page(ui.painter(), right, ctx.style.palette);
    ctx.nav.detail_from(right.left() + layout::COLUMN_RULE);
    list(ui, ctx, left);
    detail(ui, ctx, right);
}

/// Narrowest the search field is squeezed to. Source: the menu design.
const SEARCH_MIN_WIDTH: f32 = 90.0;

fn list(ui: &mut Ui, ctx: &mut Ctx<'_>, rect: Rect) {
    let toolbar_h = layout::TOOLBAR_H;
    let top_bar = Rect::from_min_size(rect.min, vec2(rect.width(), toolbar_h));
    let bottom_bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - toolbar_h), rect.max);
    let mut top = ui.new_child(UiBuilder::new().max_rect(layout::toolbar_controls(top_bar, true)));
    let mut query = ctx.state.saves_search.clone();
    top.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let choices = [SaveSort::Recent, SaveSort::Name, SaveSort::Money];
        let selected = choices.iter().position(|sort| *sort == ctx.state.save_sort).unwrap_or(0);
        let items = [("Recent", None), ("Name", None), ("Money", None)];
        if let Some(index) = controls::segmented(ui, ctx.style, &items, selected) {
            ctx.push(Action::SaveSort(choices[index]));
        }
        ui.add_space(6.0);
        let search_width = ui.available_width().max(SEARCH_MIN_WIDTH);
        let response = ui
            .allocate_ui_with_layout(vec2(search_width, 24.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(search_width);
                ui.push_id("saves-search", |ui| widgets::field(ui, ctx.style, &mut query, "Find a save", true, false))
                    .inner
            })
            .inner;
        if ctx.focus_search {
            response.request_focus();
        }
        super::nav::search_down(ui, &response);
        if response.changed() {
            ctx.act(&response, Action::Search(Tab::Saves, query.clone()));
        }
    });
    layout::toolbar_rule(ui.painter(), top_bar, true, ctx.style.palette.line);
    let mut footer = ui.new_child(
        UiBuilder::new()
            .max_rect(layout::toolbar_controls(bottom_bar, false))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    layout::toolbar_rule(ui.painter(), bottom_bar, false, ctx.style.palette.line);
    footer.horizontal_centered(|ui| {
        let r = widgets::button(ui, ctx.style, "     New save…", ButtonKind::Raised, true, false);
        icons::paint_icon(
            ui.painter(),
            Rect::from_center_size(pos2(r.rect.left() + 17.0, r.rect.center().y), vec2(12.0, 12.0)),
            icons::PLUS,
            ctx.style.palette.ink,
            1.0,
        );
        ctx.on_click(&r, || Action::NewSave);
        let r = widgets::button(ui, ctx.style, "Import…", ButtonKind::Quiet, true, false);
        ctx.on_click(&r, || Action::ImportSave);
    });
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(pos2(rect.left(), top_bar.bottom()), pos2(rect.right(), bottom_bar.top()))),
    );
    let Some(rows) = ctx.state.saves.as_ref() else {
        layout::empty_list_section(&mut body, ctx.style, None, "Loading saves...");
        return;
    };
    let playing = ctx.state.snapshot.as_ref().map(|s| &s.save);
    let query = ctx.state.saves_search.trim().to_lowercase();
    let mut ordered: Vec<&SaveRow> =
        rows.iter().filter(|r| Some(&r.name) != playing && r.name.as_str().to_lowercase().contains(&query)).collect();
    match ctx.state.save_sort {
        SaveSort::Recent => {
            ordered.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.as_str().cmp(b.name.as_str())))
        }
        SaveSort::Name => ordered.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str())),
        SaveSort::Money => {
            ordered.sort_by(|a, b| balance(b).cmp(&balance(a)).then_with(|| a.name.as_str().cmp(b.name.as_str())))
        }
    }
    let first = rows.iter().find(|r| Some(&r.name) == playing);
    let mut visible = Vec::with_capacity(ordered.len() + usize::from(first.is_some()));
    visible.extend(first);
    visible.extend(ordered.iter().copied());
    let other_heading = format!("Other saves · {}", ordered.len());
    egui::ScrollArea::vertical().id_salt("saves-list").show(&mut body, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let this_game = Some("money and items belong to the save");
        let mut headers: Vec<SectionAnchor<'_>> = Vec::with_capacity(2);
        headers.push((section(ui, ctx.style, "This game", this_game, None), "This game".to_owned(), this_game));
        if let Some(row) = first {
            card(ui, ctx, row);
        } else {
            layout::empty_list_section(ui, ctx.style, None, "This save is not in the list.");
        }
        headers.push((section(ui, ctx.style, &other_heading, None, None), other_heading.clone(), None));
        if ordered.is_empty() {
            let text =
                if query.is_empty() { "No other saves".to_owned() } else { format!("No save matches \"{query}\"") };
            layout::empty_list_section(ui, ctx.style, Some(&text), "A new save starts from the original's first day.");
        }
        for row in ordered {
            card(ui, ctx, row);
        }
        sticky_section(ui, ctx.style, &headers, None);
    });
}

/// Height of a save card pill: 16 pixels. Source: the menu design.
const PILL_HEIGHT: f32 = 16.0;

/// The small drawing at the start of a pill.
#[derive(Clone, Copy)]
enum PillIcon {
    /// The star mark of the save that plays.
    Star,
    /// The restart arrow of the save that plays at the next start.
    Restart,
    /// The box of a save holding items from mods that are not applied.
    Box,
}

/// One pill beside a save's name.
struct PillSpec {
    /// Words of the pill; empty for an icon-only pill.
    text: &'static str,
    /// Background; transparent for the dashed pill.
    fill: egui::Color32,
    /// Colour of the words, the icon and the dashed rim.
    ink: egui::Color32,
    /// Drawing before the words.
    icon: Option<PillIcon>,
    /// A dashed rim instead of a fill.
    dashed: bool,
}

impl PillSpec {
    /// A pill with words only.
    fn plain(text: &'static str, fill: egui::Color32, ink: egui::Color32) -> Self {
        Self { text, fill, ink, icon: None, dashed: false }
    }
}

/// Narrowest a save name is squeezed to before its pills are clipped instead.
const NAME_MIN_WIDTH: f32 = 48.0;

/// A pill's words laid out, and the width the pill takes: 6 px of padding on each side, the 9 px icon and a 3 px gap
/// before the words.
fn pill_layout(ui: &Ui, style: &Style, pill: &PillSpec) -> (std::sync::Arc<egui::Galley>, f32, f32, f32) {
    let icon_width = if pill.icon.is_some() { 9.0 } else { 0.0 };
    let gap = if pill.icon.is_some() && !pill.text.is_empty() { 3.0 } else { 0.0 };
    let galley = style.galley(ui, pill.text, &tokens::PILL_TEXT, pill.ink, f32::INFINITY);
    let text_width = if pill.text.is_empty() { 0.0 } else { galley.size().x };
    (galley, icon_width, gap, 12.0 + icon_width + gap + text_width)
}

/// Width of `pill` as [`paint_pill`] draws it.
fn pill_width(ui: &Ui, style: &Style, pill: &PillSpec) -> f32 {
    pill_layout(ui, style, pill).3
}

/// Paints `pill` with its top left corner at `origin`; returns its width.
fn paint_pill(ui: &Ui, painter: &egui::Painter, style: &Style, origin: egui::Pos2, pill: &PillSpec) -> f32 {
    let (galley, icon_width, gap, width) = pill_layout(ui, style, pill);
    let rect = Rect::from_min_size(origin, vec2(width, PILL_HEIGHT));
    painter.rect_filled(rect, PILL_HEIGHT / 2.0, pill.fill);
    if pill.dashed {
        shapes::dashed_rim(painter, rect, PILL_HEIGHT / 2.0, Stroke::new(tokens::STROKE_THIN, pill.ink));
    }
    let mark = Rect::from_center_size(pos2(rect.left() + 6.0 + icon_width / 2.0, rect.center().y), vec2(9.0, 9.0));
    match pill.icon {
        Some(PillIcon::Star) => shapes::mark_star(painter, mark.center(), pill.ink),
        Some(PillIcon::Restart) => icons::paint_icon(painter, mark, icons::RESTART, pill.ink, 1.0),
        Some(PillIcon::Box) => icons::paint_icon(painter, mark, icons::BOX, pill.ink, 1.0),
        None => {}
    }
    if !pill.text.is_empty() {
        painter.galley(
            pos2(rect.left() + 6.0 + icon_width + gap, rect.center().y - galley.size().y / 2.0),
            galley,
            pill.ink,
        );
    }
    rect.width()
}

/// Padding above and below a save card's content. Source: the menu design.
const SAVE_CARD_PAD: f32 = 6.0;
/// Side of a save card's thumb.
const SAVE_THUMB: f32 = 38.0;
/// Gap between the two rows of a save card. Source: the menu design.
const SAVE_ROW_GAP: f32 = 1.0;
/// Centre of a save card's money, from the card's top: the padding and half the thumb.
const SAVE_CARD_CENTRE: f32 = SAVE_CARD_PAD + SAVE_THUMB / 2.0;

/// Gap on each side of the stamp in the second line of a save card.
const STAMP_GAP: f32 = 3.0;

fn balance(row: &SaveRow) -> u32 {
    match row.condition {
        SaveCondition::Ready { balance, .. } => balance,
        _ => 0,
    }
}

fn card(ui: &mut Ui, ctx: &mut Ctx<'_>, row: &SaveRow) {
    let selected = ctx.state.selected_save.as_ref() == Some(&row.name);
    let playing = ctx.state.snapshot.as_ref().is_some_and(|s| s.save == row.name);
    let next = !playing
        && ctx.state.values.get("game.save").and_then(|v| v.as_ref()).and_then(|v| v.as_str())
            == Some(row.name.as_str());
    let p = ctx.style.palette;
    let mut pills: Vec<PillSpec> = Vec::with_capacity(3);
    if playing {
        pills.push(PillSpec {
            text: "Playing",
            fill: p.action,
            ink: tokens::fixed::PAPER,
            icon: Some(PillIcon::Star),
            dashed: false,
        });
    }
    if next {
        pills.push(PillSpec {
            text: "Plays next",
            fill: egui::Color32::TRANSPARENT,
            ink: p.oak,
            icon: Some(PillIcon::Restart),
            dashed: true,
        });
    }
    match row.condition {
        SaveCondition::NeedsRecovery => pills.push(PillSpec::plain("Backup only", p.warn_bg, p.warn)),
        SaveCondition::Damaged(_) | SaveCondition::Unreadable(_) => {
            pills.push(PillSpec::plain("Damaged", p.danger_bg, p.danger))
        }
        SaveCondition::NewerVersion(_) => pills.push(PillSpec::plain("Newer version", p.info_bg, p.info)),
        SaveCondition::Ready { .. } if row.in_use => pills.push(PillSpec::plain("In use", p.warn_bg, p.warn)),
        SaveCondition::Ready { .. } => {}
    }
    let holds_mod_items = ctx.state.owned.get(&row.name).is_some_and(|owned| !owned.kept.is_empty());
    if holds_mod_items {
        pills.push(PillSpec { text: "", fill: p.subtle, ink: p.ink2, icon: Some(PillIcon::Box), dashed: false });
    }
    // The second line, and what follows the stamp in it when the game was finished.
    let (money, meta, after_stamp) = match row.condition {
        SaveCondition::Ready { balance, owned, items, cleared } => {
            let current = playing.then_some(ctx.state.playing.as_ref()).flatten();
            let count = current.map_or(owned, |p| p.owned.items.len());
            let money = yen(current.map_or(balance, |p| p.balance));
            let saved = ago(row.modified);
            if current.map_or(cleared, |p| p.cleared) {
                (money, format!("{count} items ·"), Some(format!("saved {saved}")))
            } else {
                let completion = current.map_or_else(|| percent(count, items), |p| format!("{:.2}%", p.completion));
                (money, format!("{count} items · {completion} · saved {saved}"), None)
            }
        }
        _ => ("no balance".to_owned(), format!("saved {}", ago(row.modified)), None),
    };
    let r = ui
        .push_id(("save", row.name.as_str()), |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), tokens::SAVE_ROW), Sense::click());
            let p = ctx.style.palette;
            if selected || r.hovered() {
                ui.painter().rect_filled(rect, 0.0, if selected { p.sel } else { p.hover });
            }
            if selected {
                ui.painter().rect_filled(
                    Rect::from_min_max(rect.min + vec2(0.0, 6.0), pos2(rect.left() + 3.0, rect.bottom() - 6.0)),
                    2.0,
                    p.crimson,
                );
            }
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.right_bottom()),
                0.0,
                p.line.gamma_multiply(tokens::ROW_RULE),
            );
            let thumb = Rect::from_min_size(rect.min + vec2(8.0, 6.0), vec2(38.0, 38.0));
            shapes::fill(ui.painter(), thumb, 9.0, p.card2);
            ui.painter().rect_stroke(thumb, 9.0, Stroke::new(2.0, p.line), StrokeKind::Inside);
            let first = ctx.state.save_items.get(&row.name).and_then(|keys| keys.first()).and_then(|key| {
                let item = ctx.state.snapshot.as_ref()?.catalogue.iter().find(|item| item.key == *key)?;
                Some((item.key.clone(), class(item.class)))
            });
            if let Some((key, class)) = first {
                let art = ctx.art(&key, class);
                cards::sticker(ui.painter(), ctx.style, thumb.shrink(3.0), art, 0.0, false, false);
            } else {
                shapes::star(ui.painter(), thumb.center(), 10.0, 0.0, p.ink3, Stroke::new(1.5, p.rim));
            }
            let money_ink = if matches!(row.condition, SaveCondition::Ready { .. }) { p.money } else { p.ink3 };
            let money_style =
                if matches!(row.condition, SaveCondition::Ready { .. }) { &tokens::SAVE_MONEY } else { &tokens::COUNT };
            let money_g = ctx.style.galley(ui, &money, money_style, money_ink, f32::INFINITY);
            ui.painter().galley(
                pos2(rect.right() - 10.0 - money_g.size().x, rect.top() + SAVE_CARD_CENTRE - money_g.size().y / 2.0),
                money_g.clone(),
                money_ink,
            );
            let left = rect.left() + 55.0;
            let right = (rect.right() - 16.0 - money_g.size().x).max(left);
            let clip = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
            let painter = ui.painter().with_clip_rect(clip);
            let pills_width: f32 = pills.iter().map(|pill| pill_width(ui, ctx.style, pill) + 5.0).sum();
            let name_room = (clip.width() - pills_width).max(NAME_MIN_WIDTH.min(clip.width()));
            let name = ctx.style.ellipsis(ui, row.name.as_str(), &tokens::SAVE_NAME, p.ink, name_room);
            let end = left + name.size().x;
            let g = ctx.style.ellipsis(ui, &meta, &tokens::SAVE_META, p.ink3, clip.width());
            let after_stamp = after_stamp.as_ref().map(|text| {
                let room = clip.width() - g.size().x - 2.0 * STAMP_GAP - shapes::STAMP;
                (text, ctx.style.ellipsis(ui, &format!("· {text}"), &tokens::SAVE_META, p.ink3, room.max(0.0)))
            });
            // The card is a grid of two rows beside the 38 px thumb: the rows share what the thumb needs beyond their
            // lines, and each line sits in the middle of its row.
            let name_line = name.size().y.max(PILL_HEIGHT);
            let spare = ((SAVE_THUMB - SAVE_ROW_GAP - name_line - g.size().y) / 2.0).max(0.0);
            let name_centre = SAVE_CARD_PAD + (name_line + spare) / 2.0;
            let meta_centre = SAVE_CARD_PAD + name_line + spare + SAVE_ROW_GAP + (g.size().y + spare) / 2.0;
            let cut = name.elided || g.elided || after_stamp.as_ref().is_some_and(|(_, g)| g.elided);
            painter.galley(pos2(left, rect.top() + name_centre - name.size().y / 2.0), name, p.ink);
            let mut x = end + 5.0;
            for pill in &pills {
                x += paint_pill(ui, &painter, ctx.style, pos2(x, rect.top() + name_centre - PILL_HEIGHT / 2.0), pill)
                    + 5.0;
            }
            let mut x = left + g.size().x + STAMP_GAP;
            painter.galley(pos2(left, rect.top() + meta_centre - g.size().y / 2.0), g, p.ink3);
            if let Some((_, g)) = &after_stamp {
                shapes::stamp(&painter, pos2(x + shapes::STAMP / 2.0, rect.top() + meta_centre), p.rose);
                x += shapes::STAMP + STAMP_GAP;
                painter.galley(pos2(x, rect.top() + meta_centre - g.size().y / 2.0), g.clone(), p.ink3);
            }
            r.widget_info(|| WidgetInfo::selected(Role::ListItem, true, selected, row.name.as_str()));
            widgets::full_on_hover(r, cut, || match &after_stamp {
                Some((after, _)) => format!("{}\n{meta} {after}", row.name),
                None => format!("{}\n{meta}", row.name),
            })
        })
        .inner;
    ctx.anchor(&r);
    if r.clicked() {
        ctx.act(&r, Action::SelectSave(row.name.clone()));
    }
    if r.double_clicked()
        && !playing
        && matches!(row.condition, SaveCondition::Ready { .. } | SaveCondition::NeedsRecovery)
    {
        ctx.act(&r, Action::PlaySave(row.name.clone()));
    }
    if selected && ctx.reveal {
        widgets::reveal(ui, r.rect);
    }
    ctx.nav_row(ui, &r, selected, Action::SelectSave(row.name.clone()));
}

fn detail(ui: &mut Ui, ctx: &mut Ctx<'_>, rect: Rect) {
    let Some(row) = ctx.state.saves.as_ref().and_then(|rows| {
        rows.iter()
            .find(|r| Some(&r.name) == ctx.state.selected_save.as_ref())
            .or_else(|| rows.iter().find(|r| ctx.state.snapshot.as_ref().is_some_and(|s| s.save == r.name)))
    }) else {
        return;
    };
    let playing = ctx.state.snapshot.as_ref().is_some_and(|s| s.save == row.name);
    let next =
        ctx.state.values.get("game.save").and_then(|v| v.as_ref()).and_then(|v| v.as_str()) == Some(row.name.as_str());
    let initialize =
        ctx.state.values.get("game.initialize").and_then(|v| v.as_ref()).and_then(|v| v.as_bool()).unwrap_or(false);
    let subject = Id::unique("save-detail-subject");
    let changed = layout::subject_changed(ui, subject, Id::unique(row.name.as_str()));
    if changed && !ctx.style.reduced_motion {
        ctx.tweens.start(subject, tokens::FADE_IN, ctx.now);
    }
    let fade = ctx.tweens.value(subject, ctx.now);
    layout::detail_page(ui, rect, 0.0, ("save-detail", row.name.as_str()), |ui| {
        if let Some(fade) = fade {
            ui.multiply_opacity(fade);
        }
        cards::detail_title(
            ui,
            ctx.style,
            row.name.as_str(),
            if playing { "The save that plays · セーブ" } else { "Save · セーブ" },
        );
        match &row.condition {
            SaveCondition::NeedsRecovery => {
                accessories::note(
                    ui,
                    ctx.style,
                    "Its save file is missing, but its backup is there.",
                    Tone::Warn,
                    None,
                );
            }
            SaveCondition::Damaged(reason) | SaveCondition::Unreadable(reason) => {
                accessories::note(
                    ui,
                    ctx.style,
                    &format!(
                        "The save file does not read: {reason}. {}",
                        if row.backup { "Its backup may still be fine." } else { "It has no backup." }
                    ),
                    Tone::Danger,
                    None,
                );
            }
            SaveCondition::NewerVersion(version) => {
                accessories::note(
                    ui,
                    ctx.style,
                    &format!("A newer OpenOsaka wrote it (save version {version}). Update OpenOsaka to play it."),
                    Tone::Info,
                    None,
                );
            }
            SaveCondition::Ready { .. } => {}
        }
        if playing && initialize {
            let (_, link) =
                accessories::note(ui, ctx.style, "Starts over at the next start.", Tone::Warn, Some("Undo"));
            if let Some(r) = link {
                ctx.on_click(&r, || Action::UndoStartOver);
            }
        }
        if !playing && next {
            let (_, link) =
                accessories::note(ui, ctx.style, "Plays from the next start.", Tone::Info, Some("Restart now"));
            if let Some(r) = link {
                ctx.on_click(&r, || Action::Restart);
            }
        }
        let state = ctx.state;
        let owned =
            state.owned.get(&row.name).or_else(|| playing.then(|| state.playing.as_ref().map(|p| &p.owned)).flatten());
        if let Some(owned) = owned {
            let catalogue = state.snapshot.as_ref().map(|s| s.catalogue.as_slice()).unwrap_or_default();
            let row_id = Id::unique(("save-stickers", row.name.as_str()));
            let hot = ui.ctx().data(|d| d.get_temp::<bool>(row_id)).unwrap_or(false);
            let hover = cards::sticker_hover(ctx.tweens, row_id, hot, false, ctx.style.reduced_motion, ctx.now);
            // As many as one row holds, the counter included when some do not fit.
            let shown = accessories::visible_stickers(owned.items.len(), ui.available_width());
            let ordered = state.save_items.get(&row.name).map_or(owned.items.as_slice(), Vec::as_slice);
            let stickers: Vec<_> = ordered
                .iter()
                .filter_map(|key| catalogue.iter().find(|item| item.key == *key))
                .take(shown)
                .map(|item| (ctx.art(&item.key, class(item.class)), hover))
                .collect();
            if !owned.items.is_empty() {
                let label = format!("See all {} items", owned.items.len());
                let r = accessories::sticker_row_all(
                    ui,
                    ctx.style,
                    &stickers,
                    owned.items.len().saturating_sub(stickers.len()),
                    &label,
                    Some(&label),
                );
                ctx.anchor(&r);
                let now_hot = r.hovered() || r.has_focus();
                if now_hot != hot {
                    ui.ctx().data_mut(|d| d.insert_temp(row_id, now_hot));
                    cards::sticker_hover(ctx.tweens, row_id, now_hot, true, ctx.style.reduced_motion, ctx.now);
                }
                ctx.on_click(&r, || Action::ShelfOpen(row.name.clone()));
            }
        }
        if let SaveCondition::Ready { balance, owned, items, cleared } = row.condition {
            let current = playing.then_some(ctx.state.playing.as_ref()).flatten();
            let prize =
                current.map_or(cleared, |p| p.cleared).then(|| ctx.art(NEW_TELEVISION, StickerClass::NewTelevision));
            stats(
                ui,
                ctx.style,
                current.map_or(balance, |p| p.balance),
                current.map_or(owned, |p| p.owned.items.len()),
                items,
                current.map(|p| p.completion),
                prize,
            );
        }
        if let Some(owned) = owned
            && !owned.kept.is_empty()
        {
            let text = format!(
                "{} items from mods that are not applied are kept in this save. They come back with their mods.",
                owned.kept.len()
            );
            let (_, link) = accessories::note(ui, ctx.style, &text, Tone::Info, Some("Mods"));
            if let Some(r) = link {
                ctx.on_click(&r, || Action::Tab(Tab::Mods));
            }
        }
        if owned.is_none()
            && let SaveCondition::Ready { owned: count, .. } = row.condition
            && count > 0
        {
            let label = format!("See all {count} items");
            let link = ui
                .with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    controls::link(ui, ctx.style, &label, ctx.style.palette.info)
                })
                .inner;
            ctx.anchor(&link);
            ctx.on_click(&link, || Action::ShelfOpen(row.name.clone()));
            ui.add_space(STAT_MARGIN);
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                if !playing
                    && !next
                    && matches!(row.condition, SaveCondition::Ready { .. } | SaveCondition::NeedsRecovery)
                {
                    let label = if matches!(row.condition, SaveCondition::NeedsRecovery) {
                        "Play and restore its backup"
                    } else {
                        "Play this save"
                    };
                    let r = widgets::button(ui, ctx.style, label, ButtonKind::Primary, true, false);
                    ctx.anchor(&r);
                    ctx.on_click(&r, || Action::PlaySave(row.name.clone()));
                }
                if !playing && next {
                    let label = format!(
                        "Keep playing {}",
                        ctx.state.snapshot.as_ref().map_or("this game", |s| s.save.as_str())
                    );
                    let r = widgets::button(ui, ctx.style, &label, ButtonKind::Default, true, false);
                    ctx.anchor(&r);
                    ctx.on_click(&r, || Action::UnplaySave);
                }
                if playing && !initialize && matches!(row.condition, SaveCondition::Ready { .. }) {
                    let r = widgets::button(ui, ctx.style, "Start over…", ButtonKind::Default, true, false);
                    ctx.anchor(&r);
                    ctx.on_click(&r, || Action::StartOver);
                }
                let ready = matches!(row.condition, SaveCondition::Ready { .. });
                for (label, action, why) in [
                    (
                        "Copy…",
                        Action::CopySave(row.name.clone()),
                        "A save that does not read cannot be copied. Restore its backup first.",
                    ),
                    (
                        "Export…",
                        Action::ExportSave(row.name.clone()),
                        "A save that does not read cannot be exported. Restore its backup first.",
                    ),
                ] {
                    let r = refusable_button(ui, ctx.style, label, ButtonKind::Default, ready);
                    ctx.anchor(&r);
                    ctx.on_click(&r, || if ready { action } else { Action::Why(why.into()) });
                }
                let r = widgets::button(ui, ctx.style, "Rename…", ButtonKind::Default, true, false);
                ctx.on_click(&r, || Action::RenameSave(row.name.clone()));
                let r = refusable_button(ui, ctx.style, "Delete…", ButtonKind::Danger, !playing);
                ctx.anchor(&r);
                ctx.on_click(&r, || {
                    if playing {
                        Action::Why("The save that plays cannot be deleted. Play another save first.".into())
                    } else {
                        Action::DeleteSave(row.name.clone())
                    }
                });
            });
        });
        cards::section_heading(ui, ctx.style, "Details");
        ui.spacing_mut().interact_size.y = 0.0;
        egui::Grid::new(("save-details", row.name.as_str())).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            for (key, value) in [
                ("Last saved", ago(row.modified)),
                ("Backup", if row.backup { "Kept" } else { "None yet" }.to_owned()),
                ("Folder", format!("saves/{}", row.name)),
            ] {
                ui.label(ctx.style.rich(key, &tokens::FACT_LINE, ctx.style.palette.ink2));
                ui.label(ctx.style.rich(
                    &value,
                    if key == "Folder" { &tokens::FACT_CODE } else { &tokens::FACT_LINE },
                    ctx.style.palette.ink,
                ));
                ui.end_row();
            }
        });
    });
}

/// Formats a yen amount with thousands separators.
pub(super) fn yen(value: u32) -> String {
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3 + 3);
    result.push('¥');
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(ch);
    }
    result
}

/// A button that stays clickable when it is refused: it looks switched off and the click explains why.
fn refusable_button(ui: &mut Ui, style: &Style, label: &str, kind: ButtonKind, allowed: bool) -> Response {
    let response = widgets::button(ui, style, label, if allowed { kind } else { ButtonKind::Quiet }, allowed, false);
    if allowed {
        response
    } else {
        super::cursor::refused(ui.interact(response.rect, response.id.with("refused"), Sense::click()))
    }
}

/// Padding above the line of a section heading. Source: the menu design.
const SECTION_PAD_TOP: f32 = 6.0;
/// Padding below the line of a section heading.
const SECTION_PAD_BOTTOM: f32 = 3.0;
/// Paints one compact section heading: its title in capitals and, when it fits, a note on the right.
/// The heading is as tall as its tallest line plus the padding and the rule under it. In a list that fills a rounded
/// page, `page` is that page: the heading is cut to its rounded corners where it reaches them.
pub(super) fn section(ui: &mut Ui, style: &Style, title: &str, aside: Option<&str>, page: Option<Rect>) -> Rect {
    let width = ui.available_width();
    let g = style.galley(ui, title, &tokens::MICRO, style.palette.ink3, width);
    let title_width = g.size().x;
    let aside = aside
        .map(|text| style.galley(ui, text, &tokens::CAPTION, style.palette.ink3, f32::INFINITY))
        .filter(|aside| title_width + aside.size().x + 30.0 <= width);
    // The title and the note stand on one baseline whatever their sizes, as in a group header.
    let title_base = widgets::baseline(&g);
    let aside_base = aside.as_ref().map(|aside| widgets::baseline(aside));
    let above = aside_base.map_or(title_base, |base| base.max(title_base));
    let below = aside
        .as_ref()
        .zip(aside_base)
        .map_or(g.size().y - title_base, |(aside, base)| (g.size().y - title_base).max(aside.size().y - base));
    let height = SECTION_PAD_TOP + above + below + SECTION_PAD_BOTTOM + tokens::STROKE_THIN;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let rule = Rect::from_min_max(pos2(rect.left(), rect.bottom() - tokens::STROKE_THIN), rect.right_bottom());
    for (band, colour) in [(rect, style.palette.card), (rule, style.palette.line)] {
        match page {
            Some(page) => shapes::fill_within(ui.painter(), band, page, tokens::RADIUS_CARD, colour),
            None => {
                ui.painter().rect_filled(band, 0.0, colour);
            }
        }
    }
    let line = rect.top() + SECTION_PAD_TOP + above;
    ui.painter().galley(pos2(rect.left() + 10.0, line - title_base), g, style.palette.ink3);
    if let (Some(aside), Some(base)) = (aside, aside_base) {
        ui.painter().galley(pos2(rect.right() - 10.0 - aside.size().x, line - base), aside, style.palette.ink3);
    }
    rect
}

/// A section heading's place in a list: where it is, its title and its note.
pub(super) type SectionAnchor<'a> = (Rect, String, Option<&'a str>);
/// The header of the section in view stays at the top of the list, and the next
/// one pushes it up as it arrives. It keeps the left edge and the width it has in the list: a vertical scroll area clips
/// only from top to bottom, so the clip rectangle can be wider than the list.
pub(super) fn sticky_section(ui: &mut Ui, style: &Style, headers: &[SectionAnchor<'_>], page: Option<Rect>) {
    let clip = ui.clip_rect();
    let Some(current) = headers.iter().rposition(|(rect, ..)| rect.top() < clip.top() - 0.5) else { return };
    let (place, title, note) = &headers[current];
    let height = place.height();
    let pushed = headers.get(current + 1).map_or(0.0, |(next, ..)| (next.top() - clip.top() - height).min(0.0));
    let at = Rect::from_min_size(pos2(place.left(), super::layout::list_top(ui) + pushed), place.size());
    let mut over = ui.new_child(UiBuilder::new().id_salt("sticky-section").max_rect(at));
    over.set_clip_rect(clip);
    section(&mut over, style, title, *note, page);
}

/// Height of the Money and Completion cards: padding 7, label, number and bar. Source: the menu design.
const STAT_HEIGHT: f32 = 62.0;
/// Space below the cards and below the sticker row. Source: the menu design.
const STAT_MARGIN: f32 = 10.0;

/// The key of the item that is Osaka's new television, whose picture a mod may bring. Source: receiver `ending`.
const NEW_TELEVISION: &str = "ending";
/// Largest side of the television stuck on the Completion card.
const PRIZE_SIDE: f32 = 48.0;
/// How far the television hangs over the right and the top edge of the Completion card.
const PRIZE_OVERHANG: egui::Vec2 = vec2(7.0, 13.0);
/// Turn of the television, in degrees.
const PRIZE_DEGREES: f32 = 8.0;

/// The Money and Completion cards. `prize` is stuck on the corner of Completion.
fn stats(
    ui: &mut Ui,
    style: &Style,
    balance: u32,
    owned: usize,
    total: usize,
    completion: Option<f32>,
    prize: Option<cards::StickerArt>,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, STAT_HEIGHT), Sense::hover());
    let gap = 8.0;
    let half = (width - gap) * 0.5;
    for (i, (label, value)) in [
        ("Money", yen(balance)),
        ("Completion", completion.map_or_else(|| percent(owned, total), |v| format!("{v:.2}%"))),
    ]
    .into_iter()
    .enumerate()
    {
        let card = Rect::from_min_size(rect.min + vec2(i as f32 * (half + gap), 0.0), vec2(half, rect.height()));
        shapes::fill(ui.painter(), card, 10.0, style.palette.card);
        ui.painter().rect_stroke(card, 10.0, Stroke::new(2.0, style.palette.line), StrokeKind::Inside);
        let heading = style.galley(ui, label, &tokens::MICRO, style.palette.ink3, card.width() - 16.0);
        ui.painter().galley(card.min + vec2(9.0, 7.0), heading, style.palette.ink3);
        let number = ui.painter().text(
            card.min + vec2(9.0, 22.0),
            Align2::LEFT_TOP,
            value,
            style.font(&tokens::NUMBER),
            if i == 0 { style.palette.money } else { style.palette.ink },
        );
        if i == 1 {
            let fraction = completion.map_or(if total == 0 { 0.0 } else { owned as f32 / total as f32 }, |v| v / 100.0);
            let bar = Rect::from_min_max(
                pos2(card.left() + 9.0, card.bottom() - 14.0),
                pos2(card.right() - 9.0, card.bottom() - 6.0),
            );
            controls::progress_bar(&mut ui.new_child(UiBuilder::new().max_rect(bar)), style, fraction);
            if let Some(art) = prize {
                // On a narrow card with large text the television shrinks rather than cover the number.
                let right = card.right() + PRIZE_OVERHANG.x;
                let side = PRIZE_SIDE.min(right - number.right());
                let place =
                    Rect::from_min_size(pos2(right - side, card.top() - PRIZE_OVERHANG.y), egui::Vec2::splat(side));
                cards::stuck_sticker(ui.painter(), style, place, art, PRIZE_DEGREES);
            }
        }
    }
    ui.add_space(STAT_MARGIN);
}

/// Maps a catalogue class to its sticker artwork.
pub(super) fn class(class: crate::host::ItemClass) -> StickerClass {
    match class {
        crate::host::ItemClass::Clothes => StickerClass::Clothes,
        crate::host::ItemClass::Accessory => StickerClass::Accessory,
        crate::host::ItemClass::Room => StickerClass::Room,
    }
}
/// `owned` of `total` as a percentage with two decimals, or two dashes when nothing is for sale.
fn percent(owned: usize, total: usize) -> String {
    if total == 0 { "--".into() } else { format!("{:.2}%", owned as f64 * 100.0 / total as f64) }
}

/// How long ago a save was written, in the design's words.
fn ago(time: Option<SystemTime>) -> String {
    time.and_then(|t| SystemTime::now().duration_since(t).ok()).map_or_else(|| "unknown".into(), elapsed_words)
}

/// Rounds `elapsed` to the nearest minute, hour or day: "just now", "5 min ago", "3 h ago", "yesterday", "6 days ago".
fn elapsed_words(elapsed: std::time::Duration) -> String {
    let minutes = (elapsed.as_secs() + 30) / 60;
    if minutes < 1 {
        "just now".into()
    } else if minutes < 60 {
        format!("{minutes} min ago")
    } else {
        let hours = (minutes + 30) / 60;
        if hours < 24 {
            format!("{hours} h ago")
        } else {
            let days = (hours + 12) / 24;
            if days == 1 { "yesterday".into() } else { format!("{days} days ago") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        host::{Build, CatalogueItem, ItemClass, Owned, Platform, Playing, Snapshot},
        model::{Shelf, ShelfClass, ShelfSource, State},
        motion::Tweens,
        view::{self, style::Style},
    };
    use openosaka_config::{SaveName, Settings};
    use std::{collections::HashMap, time::Duration, time::Instant};

    fn name(text: &str) -> SaveName {
        SaveName::new(text).expect("valid save name")
    }

    fn row(text: &str, condition: SaveCondition, backup: bool) -> SaveRow {
        SaveRow { name: name(text), condition, backup, in_use: false, modified: None }
    }

    /// The playing save `default` with one item, a ready save `other` with two items and one kept from a mod, a save
    /// that needs recovery, a damaged one and one a newer game wrote.
    fn fixture() -> State {
        let mut state = State::new();
        let catalogue = vec![
            CatalogueItem { label: None, key: "clothUniform".into(), class: ItemClass::Clothes, price: 100 },
            CatalogueItem { label: None, key: "hatRed".into(), class: ItemClass::Accessory, price: 200 },
        ];
        let owned = Owned { items: vec!["clothUniform".into()], kept: Vec::new() };
        state.open(Snapshot {
            wallpaper: openosaka_config::Settings::default(),
            wallpaper_own: Vec::new(),
            ops: Vec::new(),
            mods_at_start: None,
            settings: Settings::default(),
            running: Settings::default(),
            forced: Vec::new(),
            platform: Platform::X11,
            build: Build { sound: true, mods: true, wallpaper: true },
            save: name("default"),
            playing: Some(Playing {
                balance: 1234567,
                completion: 50.0,
                cleared: false,
                day_seconds: 0.0,
                owned: owned.clone(),
            }),
            catalogue,
        });
        state.saves = Some(vec![
            row("default", SaveCondition::Ready { balance: 100, owned: 1, items: 2, cleared: false }, true),
            row("other", SaveCondition::Ready { balance: 900, owned: 1, items: 2, cleared: false }, true),
            row("recover", SaveCondition::NeedsRecovery, true),
            row("broken", SaveCondition::Damaged("bad file".into()), false),
            row("newer", SaveCondition::NewerVersion(9), false),
        ]);
        state.owned.insert(name("default"), owned);
        state.owned.insert(
            name("other"),
            Owned { items: vec!["hatRed".into(), "clothUniform".into()], kept: vec!["modHat".into()] },
        );
        state.events.clear();
        state
    }

    /// Runs the page (or the shelf) for one frame with `events` and returns what it asked for and where its
    /// controls are.
    fn frame(
        egui: &egui::Context,
        state: &State,
        shelf: bool,
        size: egui::Vec2,
        text: f32,
        palette: &'static tokens::Palette,
        events: Vec<egui::Event>,
    ) -> (Vec<Action>, HashMap<Id, Rect>) {
        let (actions, anchors, _) = draw(egui, state, shelf, size, text, palette, events);
        (actions, anchors)
    }

    /// Every line of text a page drew and where.
    type Lines = Vec<(String, Rect)>;

    /// As [`frame`], with every line of text the page drew and where.
    fn draw(
        egui: &egui::Context,
        state: &State,
        shelf: bool,
        size: egui::Vec2,
        text: f32,
        palette: &'static tokens::Palette,
        events: Vec<egui::Event>,
    ) -> (Vec<Action>, HashMap<Id, Rect>, Lines) {
        let mut tweens = Tweens::default();
        let mut actions = Vec::new();
        let mut anchors = HashMap::new();
        let mut source = None;
        let now = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = egui.run_ui(input, |ui| {
            let style = Style { palette, text, reduced_motion: true, now };
            let mut ctx = view::Ctx {
                state,
                style: &style,
                tweens: &mut tweens,
                out: &mut actions,
                anchors: &mut anchors,
                src: &mut source,
                reveal: false,
                to_group: None,
                focus_search: false,
                now,
                wallpaper: false,
                nav: Default::default(),
                stickers: &Default::default(),
                wanted: Vec::new(),
                gpus: false,
                screens: false,
                sound_devices: false,
            };
            let spread = Rect::from_min_size(pos2(10.0, 10.0), vec2(size.x - 20.0, size.y - 130.0));
            if shelf {
                view::shelf::show(ui, &mut ctx, spread);
            } else {
                show(ui, &mut ctx, spread);
            }
        });
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
        let lines = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        (actions, anchors, lines)
    }

    /// The lines with a percent that the page draws while `selected` is open, of a cleared save with 1 of 3 items and
    /// one that is not cleared with all of them.
    fn check_percents(selected: &str, expected: &[&str]) {
        let mut state = fixture();
        state.saves = Some(vec![
            row("done", SaveCondition::Ready { balance: 0, owned: 1, items: 3, cleared: true }, true),
            row("full", SaveCondition::Ready { balance: 0, owned: 3, items: 3, cleared: false }, true),
        ]);
        state.selected_save = Some(name(selected));
        for text in [0.55, 1.3] {
            let egui = egui::Context::default();
            egui.set_fonts(crate::fonts::definitions());
            let (_, _, lines) = draw(&egui, &state, false, vec2(1280.0, 480.0), text, &tokens::LIGHT, Vec::new());
            let percents: Vec<&str> =
                lines.iter().map(|(line, _)| line.as_str()).filter(|line| line.contains('%')).collect();
            assert_eq!(percents, expected, "{selected} open, text {text}");
        }
    }

    #[test]
    fn the_list_hides_the_percent_of_a_cleared_save_and_its_page_shows_it() {
        check_percents("done", &["3 items · 100.00% · saved unknown", "33.33%"]);
        check_percents("full", &["3 items · 100.00% · saved unknown", "100.00%"]);
    }

    /// Where the page draws `line` for the last time: the heading that stays at the top is drawn over the list.
    fn place_of(lines: &Lines, line: &str) -> Rect {
        lines.iter().rfind(|(text, _)| text == line).unwrap_or_else(|| panic!("`{line}` is drawn")).1
    }

    #[test]
    fn a_heading_that_stays_at_the_top_keeps_its_place_across_the_list() {
        let mut state = fixture();
        let more = (0..12).map(|i| row(&format!("save-{i}"), SaveCondition::NeedsRecovery, true));
        state.saves.as_mut().expect("the fixture has saves").extend(more);
        // Scales that leave the top of the list between two of the steps egui rounds to.
        for scale in [1.0, 1.1, 1.3, 1.7, 2.1, 2.7] {
            let egui = egui::Context::default();
            egui.set_fonts(crate::fonts::definitions());
            egui.set_zoom_factor(scale);
            let size = vec2(1280.0, 480.0);
            let run = |events| draw(&egui, &state, false, size, 1.0, &tokens::LIGHT, events).2;
            let headings = ["THIS GAME", "money and items belong to the save"];
            let before = run(Vec::new());
            let over_list = egui::Event::PointerMoved(pos2(100.0, 200.0));
            let down = egui::Event::MouseWheel {
                source: egui::MouseWheelSource::Wheel,
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            };
            run(vec![over_list, down]);
            let mut after = Vec::new();
            for _ in 0..30 {
                after = run(Vec::new());
            }
            assert!(
                place_of(&after, "OTHER SAVES · 16").top() < place_of(&before, "OTHER SAVES · 16").top() - 20.0,
                "the list scrolled"
            );
            for heading in headings {
                let (before, after) = (place_of(&before, heading), place_of(&after, heading));
                assert!(
                    before.min.distance(after.min) < 1e-3,
                    "scale {scale}: `{heading}` moved from {before} to {after}, which can be another physical pixel"
                );
            }
        }
    }

    fn click_events(at: egui::Pos2) -> Vec<Vec<egui::Event>> {
        [true, false]
            .into_iter()
            .map(|pressed| {
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            })
            .collect()
    }

    /// Draws `state` once, clicks the control `pick` chooses among the anchors, and returns the actions the click made.
    fn click(state: &State, shelf: bool, pick: impl Fn(&HashMap<Id, Rect>) -> Option<Rect>) -> Vec<Action> {
        let egui = egui::Context::default();
        egui.set_fonts(crate::fonts::definitions());
        let size = vec2(640.0, 480.0);
        let (_, anchors) = frame(&egui, state, shelf, size, 1.0, &tokens::LIGHT, Vec::new());
        let target = pick(&anchors).expect("the control to click is drawn");
        let mut all = Vec::new();
        for events in click_events(target.center()) {
            all.extend(frame(&egui, state, shelf, size, 1.0, &tokens::LIGHT, events).0);
        }
        all
    }

    /// The last button of the detail page: the lowest, then the rightmost.
    fn last_button(anchors: &HashMap<Id, Rect>) -> Option<Rect> {
        anchors
            .values()
            .filter(|r| r.left() > 300.0 && (r.height() - tokens::BUTTON_H).abs() < 0.1)
            .max_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())))
            .copied()
    }

    #[test]
    fn saves_and_shelf_draw_at_every_size_and_theme() {
        for size in [vec2(640.0, 480.0), vec2(1920.0, 1080.0)] {
            for text in [0.55, 0.85, 1.3] {
                for palette in [&tokens::LIGHT, &tokens::DARK] {
                    for shelf in [false, true] {
                        for selected in ["default", "other", "recover", "broken", "newer", "done"] {
                            let mut state = fixture();
                            let done = SaveCondition::Ready { balance: 0, owned: 2, items: 2, cleared: true };
                            state.saves.as_mut().expect("the fixture has saves").push(row("done", done, true));
                            state.selected_save = Some(name(selected));
                            if shelf {
                                state.shelf =
                                    Some(Shelf { source: ShelfSource::Save(name("other")), class: ShelfClass::All });
                            }
                            let egui = egui::Context::default();
                            egui.set_fonts(crate::fonts::definitions());
                            let (actions, _) = frame(&egui, &state, shelf, size, text, palette, Vec::new());
                            assert!(actions.is_empty(), "untouched {selected} page asked for {actions:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clicking_a_card_selects_its_save() {
        let mut state = fixture();
        state.selected_save = Some(name("default"));
        let actions = click(&state, false, |anchors| {
            let mut cards: Vec<Rect> =
                anchors.values().filter(|r| (r.height() - tokens::SAVE_ROW).abs() < 0.1).copied().collect();
            cards.sort_by(|a, b| a.top().total_cmp(&b.top()));
            cards.get(1).copied()
        });
        assert!(actions.iter().any(|a| matches!(a, Action::SelectSave(_))), "{actions:?}");
    }

    #[test]
    fn the_refused_delete_of_the_playing_save_explains_itself() {
        let state = fixture();
        let actions = click(&state, false, last_button);
        assert!(
            actions.iter().any(|a| matches!(a, Action::Why(text) if text.contains("cannot be deleted"))),
            "{actions:?}"
        );
    }

    #[test]
    fn delete_of_another_save_asks_for_confirmation() {
        let mut state = fixture();
        state.selected_save = Some(name("other"));
        let actions = click(&state, false, last_button);
        assert!(actions.iter().any(|a| matches!(a, Action::DeleteSave(n) if n.as_str() == "other")), "{actions:?}");
    }

    #[test]
    fn see_all_opens_the_shelf_of_the_selected_save() {
        let mut state = fixture();
        state.selected_save = Some(name("other"));
        let actions =
            click(&state, false, |anchors| anchors.values().find(|r| r.left() > 300.0 && r.height() > 40.0).copied());
        assert!(actions.iter().any(|a| matches!(a, Action::ShelfOpen(n) if n.as_str() == "other")), "{actions:?}");
    }

    /// The first button of the detail page: the highest, then the leftmost.
    fn first_button(anchors: &HashMap<Id, Rect>) -> Option<Rect> {
        anchors
            .values()
            .filter(|r| r.left() > 300.0 && (r.height() - tokens::BUTTON_H).abs() < 0.1)
            .min_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())))
            .copied()
    }

    fn check_first_button(selected: &str, next: Option<&str>, expected: fn(&Action) -> bool) {
        let mut state = fixture();
        state.selected_save = Some(name(selected));
        if let Some(next) = next {
            state.values.insert("game.save", Some(toml::Value::String(next.to_owned())));
        }
        let actions = click(&state, false, first_button);
        assert!(actions.iter().any(expected), "{selected} (next {next:?}): {actions:?}");
    }

    #[test]
    fn the_first_button_depends_on_the_save_and_on_what_plays_next() {
        check_first_button("other", None, |a| matches!(a, Action::PlaySave(n) if n.as_str() == "other"));
        check_first_button("recover", None, |a| matches!(a, Action::PlaySave(n) if n.as_str() == "recover"));
        check_first_button("other", Some("other"), |a| matches!(a, Action::UnplaySave));
        check_first_button("default", None, |a| matches!(a, Action::StartOver));
    }

    #[test]
    fn done_closes_the_shelf() {
        let mut state = fixture();
        state.shelf = Some(Shelf { source: ShelfSource::Save(name("other")), class: ShelfClass::All });
        let actions =
            click(&state, true, |anchors| anchors.values().max_by(|a, b| a.right().total_cmp(&b.right())).copied());
        assert!(actions.iter().any(|a| matches!(a, Action::ShelfClose)), "{actions:?}");
    }

    fn check_yen(value: u32, expected: &str) {
        assert_eq!(yen(value), expected, "yen({value})");
    }

    #[test]
    fn yen_groups_thousands() {
        for (value, expected) in [
            (0, "¥0"),
            (999, "¥999"),
            (1000, "¥1,000"),
            (4590, "¥4,590"),
            (123_456, "¥123,456"),
            (1_234_567, "¥1,234,567"),
        ] {
            check_yen(value, expected);
        }
    }

    fn check_ago(seconds: u64, expected: &str) {
        assert_eq!(elapsed_words(Duration::from_secs(seconds)), expected, "{seconds} s");
    }

    #[test]
    fn ago_rounds_to_the_nearest_unit() {
        for (seconds, expected) in [
            (10, "just now"),
            (90, "2 min ago"),
            (59 * 60, "59 min ago"),
            (5 * 3600, "5 h ago"),
            (26 * 3600, "yesterday"),
            (6 * 86_400, "6 days ago"),
        ] {
            check_ago(seconds, expected);
        }
    }

    #[test]
    fn percent_has_two_decimals() {
        assert_eq!(percent(23, 78), "29.49%");
        assert_eq!(percent(0, 0), "--");
    }
}
