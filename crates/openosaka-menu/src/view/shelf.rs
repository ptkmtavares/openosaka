//! The item shelf: what a save owns, or what a mod adds.
use crate::{
    catalog,
    host::{CatalogueItem, ItemClass},
    model::{Action, ShelfClass, ShelfSource, State, mod_applied, mod_items},
    tokens,
    view::{
        Ctx, layout, saves,
        style::Tone,
        widgets::{
            self, ButtonKind, accessories,
            cards::{self, ShelfTile, StickerClass},
            controls,
        },
    },
};
use egui::{Id, Rect, Ui, UiBuilder, emath::TSTransform, pos2, vec2};
use openosaka_config::SaveName;

/// Padding above the header's row. Source: the menu design.
const HEADER_PAD_TOP: f32 = 8.0;
/// Padding below the header's row.
const HEADER_PAD_BOTTOM: f32 = 7.0;
/// Padding at the header's sides.
const HEADER_PAD_X: f32 = 10.0;
/// Gap between the header's parts.
const HEADER_GAP: f32 = 8.0;
/// Narrowest the title block gets plus the star and its gap. Source: the menu design.
const SHELF_TITLE_MIN_WIDTH: f32 = 120.0 + 38.0;

/// Draws the open item shelf over the whole spread.
pub(crate) fn show(ui: &mut Ui, ctx: &mut Ctx<'_>, spread: Rect) {
    let Some(shelf) = &ctx.state.shelf else {
        return;
    };
    let id = Id::unique(("shelf-enter", source_id(&shelf.source)));
    let frame = ui.ctx().cumulative_frame_nr();
    let previous = ui.ctx().data_mut(|d| d.get_temp::<u64>(id));
    ui.ctx().data_mut(|d| d.insert_temp(id, frame));
    if previous.is_none_or(|last| frame.saturating_sub(last) > 1) && !ctx.style.reduced_motion {
        ctx.tweens.start(id, tokens::SHELF_IN, ctx.now);
    }
    let progress = ctx.tweens.value(id, ctx.now);
    let scale = progress.map_or(1.0, |t| tokens::SHELF_IN_FROM_SCALE + (1.0 - tokens::SHELF_IN_FROM_SCALE) * t);
    let transform = TSTransform::new(spread.center().to_vec2() * (1.0 - scale), scale);
    ui.with_visual_transform(transform, |ui| draw(ui, ctx, spread, progress.map(|t| t.clamp(0.0, 1.0))));
}

/// Draws the shelf at `opacity` (none: fully opaque).
fn draw(ui: &mut Ui, ctx: &mut Ctx<'_>, spread: Rect, opacity: Option<f32>) {
    let Some(shelf) = &ctx.state.shelf else {
        return;
    };
    let mut layer = ui.new_child(UiBuilder::new().max_rect(spread));
    if let Some(fade) = opacity {
        layer.multiply_opacity(fade);
    }
    layer.painter().rect_filled(spread, tokens::RADIUS_CARD, ctx.style.palette.card2);
    let catalogue = ctx.state.snapshot.as_ref().map(|s| s.catalogue.as_slice()).unwrap_or_default();
    let listed = Listed::of(ctx.state, &shelf.source, catalogue);
    let count = listed.items.len() + listed.kept.len();
    let in_class = |class| listed.items.iter().filter(|item| item.class == class).count();
    let classes = [
        ("All", ShelfClass::All, count),
        ("Clothes", ShelfClass::Clothes, in_class(ItemClass::Clothes)),
        ("Accessories", ShelfClass::Accessories, in_class(ItemClass::Accessory)),
        ("Room", ShelfClass::Room, in_class(ItemClass::Room)),
    ];
    let available: Vec<_> = classes.into_iter().filter(|(_, class, n)| *class == ShelfClass::All || *n > 0).collect();
    // Inside the outline, as the other pages stop, so the scroll bar is not half under it.
    let page = layout::snap(ui, spread.shrink(layout::SPREAD_PAD));
    // The header: padding 8 10 7, the star and title on the left taking what is left (at least 120), the filters and
    // the button on the right 8 apart, a 2 px rule under it all.
    let row = cards::shelf_title_height(ctx.style).max(24.0);
    let header_height = HEADER_PAD_TOP + row + HEADER_PAD_BOTTOM + tokens::STROKE_CONTROL;
    let mut header = layer.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                page.min + vec2(HEADER_PAD_X, HEADER_PAD_TOP),
                pos2(page.right() - HEADER_PAD_X, page.top() + HEADER_PAD_TOP + row),
            ))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    header.spacing_mut().item_spacing.x = HEADER_GAP;
    let done = widgets::button(&mut header, ctx.style, "Done", ButtonKind::Raised, true, false);
    ctx.anchor(&done);
    ctx.on_click(&done, || Action::ShelfClose);
    let items: Vec<(&str, Option<u32>)> =
        available.iter().map(|(label, _, n)| (*label, Some(u32::try_from(*n).unwrap_or(u32::MAX)))).collect();
    let selected = available.iter().position(|(_, class, _)| shelf.class == *class).unwrap_or(0);
    if let Some(index) = controls::segmented(&mut header, ctx.style, &items, selected) {
        ctx.push(Action::ShelfClass(available[index].1));
    }
    header.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(SHELF_TITLE_MIN_WIDTH);
        cards::shelf_title(ui, ctx.style, &listed.title, &listed.caption);
    });
    layer.painter().rect_filled(
        Rect::from_min_max(
            pos2(page.left(), page.top() + header_height - tokens::STROKE_CONTROL),
            pos2(page.right(), page.top() + header_height),
        ),
        0.0,
        ctx.style.palette.line,
    );
    let body_rect = Rect::from_min_max(pos2(page.left(), page.top() + header_height), page.max);
    let mut body = layer.new_child(UiBuilder::new().max_rect(body_rect));
    // A scroll area only clips along its own axis, so the sticky heading would otherwise spread over the whole window.
    body.set_clip_rect(body_rect.intersect(layer.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt(("shelf", source_id(&shelf.source), shelf_class_id(shelf.class)))
        .auto_shrink([false, false])
        .scroll_bar_rect(layout::scroll_bar_rect(body_rect))
        .show(&mut body, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut headings: Vec<saves::SectionAnchor<'_>> = Vec::new();
            if !listed.loaded {
                accessories::note(ui, ctx.style, "Loading items...", Tone::Info, None);
                return;
            }
            for (label, class, filter) in [
                ("Clothes", ItemClass::Clothes, ShelfClass::Clothes),
                ("Accessories", ItemClass::Accessory, ShelfClass::Accessories),
                ("Room", ItemClass::Room, ShelfClass::Room),
            ] {
                if shelf.class != ShelfClass::All && shelf.class != filter {
                    continue;
                }
                let items: Vec<_> = listed.items.iter().filter(|item| item.class == class).collect();
                if items.is_empty() {
                    continue;
                }
                let title = format!("{label} · {}", items.len());
                headings.push((saves::section(ui, ctx.style, &title, None, Some(spread)), title, None));
                tiles(
                    ui,
                    ctx,
                    items
                        .iter()
                        .map(|item| (item.key, item.label, saves::class(item.class), item.price, listed.dormant)),
                );
            }
            if shelf.class == ShelfClass::All && !listed.kept.is_empty() {
                let title = format!("From mods · {}", listed.kept.len());
                let note = Some("kept in the save");
                headings.push((saves::section(ui, ctx.style, &title, note, Some(spread)), title, note));
                tiles(ui, ctx, listed.kept.iter().map(|key| (key.as_str(), None, StickerClass::Room, None, true)));
            }
            saves::sticky_section(ui, ctx.style, &headings, Some(spread));
            if count == 0 {
                ui.add_space(26.0);
                ui.vertical_centered(|ui| {
                    ui.label(ctx.style.rich("No items in this save yet.", &tokens::LABEL, ctx.style.palette.ink2));
                });
            }
        });
}

/// The save or mod the shelf shows, for the ids of its animation and scroll position.
fn source_id(source: &ShelfSource) -> &str {
    match source {
        ShelfSource::Save(name) => name.as_str(),
        ShelfSource::Mod(id) => id,
    }
}

fn shelf_class_id(class: ShelfClass) -> &'static str {
    match class {
        ShelfClass::All => "all",
        ShelfClass::Clothes => "clothes",
        ShelfClass::Accessories => "accessories",
        ShelfClass::Room => "room",
    }
}

/// One item of the shelf.
struct Item<'a> {
    key: &'a str,
    label: Option<&'a str>,
    class: ItemClass,
    price: Option<u32>,
}

/// What the open shelf holds.
struct Listed<'a> {
    title: String,
    caption: String,
    items: Vec<Item<'a>>,
    /// Items a save keeps from mods that are not applied, by key only.
    kept: &'a [String],
    /// Whether the items are those of a mod the running game does not have, drawn as waiting for it.
    dormant: bool,
    /// Whether the items are known yet.
    loaded: bool,
}

impl<'a> Listed<'a> {
    fn of(state: &'a State, source: &'a ShelfSource, catalogue: &'a [CatalogueItem]) -> Self {
        match source {
            ShelfSource::Save(save) => Self::of_save(state, save, catalogue),
            ShelfSource::Mod(id) => Self::of_mod(state, id, catalogue),
        }
    }

    fn of_save(state: &'a State, save: &'a SaveName, catalogue: &'a [CatalogueItem]) -> Self {
        let playing = state.snapshot.as_ref().is_some_and(|s| s.save == *save);
        let owned =
            state.owned.get(save).or_else(|| playing.then(|| state.playing.as_ref().map(|p| &p.owned)).flatten());
        let items: Vec<_> = catalogue
            .iter()
            .filter(|item| owned.is_some_and(|o| o.items.contains(&item.key)))
            .map(|item| Item {
                key: &item.key,
                label: item.label.as_deref(),
                class: item.class,
                price: Some(item.price),
            })
            .collect();
        let spent: u32 = items.iter().filter_map(|item| item.price).sum();
        let count = owned.map_or(0, |o| o.items.len());
        Self {
            title: format!("{save}'s items"),
            caption: format!("{count} of {} · {} at catalogue prices", catalogue.len(), saves::yen(spent)),
            items,
            kept: owned.map_or(&[], |o| &o.kept),
            dormant: false,
            loaded: owned.is_some(),
        }
    }

    fn of_mod(state: &'a State, id: &str, catalogue: &'a [CatalogueItem]) -> Self {
        let row = state.mods.as_ref().and_then(|view| view.mods.iter().find(|row| row.id == id));
        let found: Vec<_> = row.map(mod_items).unwrap_or_default();
        let items: Vec<_> = found
            .into_iter()
            .map(|(key, class)| {
                let sold = catalogue.iter().find(|item| item.key == key);
                Item {
                    key,
                    label: sold.and_then(|item| item.label.as_deref()),
                    class,
                    price: sold.map(|item| item.price),
                }
            })
            .collect();
        let dormant = !state.mods_running.as_ref().is_some_and(|view| {
            view.mods.iter().find(|row| row.id == id).is_some_and(|row| mod_applied(&view.mods, row, &[]))
        });
        let name = row.and_then(|row| row.name.as_deref()).unwrap_or(id);
        Self {
            title: format!("{name}'s items"),
            caption: format!("{} items this mod adds", items.len()),
            items,
            kept: &[],
            dormant,
            loaded: true,
        }
    }
}

/// One tile to draw: the item's key, the name its rules give it, its class, its price (none for an item kept from a mod)
/// and whether it waits.
type TileItem<'a> = (&'a str, Option<&'a str>, StickerClass, Option<u32>, bool);

/// Padding around a tile grid: 8 above, 10 below and at the sides. Source: the menu design.
const GRID_PAD: egui::Vec2 = vec2(10.0, 8.0);
/// Space between two tiles. Source: the menu design.
const GRID_GAP: f32 = 4.0;
/// Narrowest a tile is. Source: the menu design.
const TILE_MIN_WIDTH: f32 = 84.0;

/// Draws `items` as a grid of equal tiles, as many columns as fit, the tiles stretched to fill the row.
fn tiles<'a>(ui: &mut Ui, ctx: &mut Ctx<'_>, items: impl Iterator<Item = TileItem<'a>>) {
    let available = (ui.available_width() - 2.0 * GRID_PAD.x).max(TILE_MIN_WIDTH);
    let columns = (((available + GRID_GAP) / (TILE_MIN_WIDTH + GRID_GAP)) as usize).max(1);
    let width = (available - (columns - 1) as f32 * GRID_GAP) / columns as f32;
    let origin = ui.cursor().min + vec2(GRID_PAD.x, GRID_PAD.y);
    let mut tile_height = 0.0;
    let mut count = 0;
    for (index, (key, label, class, price, dormant)) in items.enumerate() {
        count = index + 1;
        let name = label.map_or_else(|| catalog::item_name(key), str::to_owned);
        let price = match price {
            Some(price) => saves::yen(price),
            None if dormant => "waits for its mod".to_owned(),
            None => "not in the shop".to_owned(),
        };
        let id = Id::unique(("shelf-hover", key));
        let active = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let hover = cards::sticker_hover(ctx.tweens, id, active, false, ctx.style.reduced_motion, ctx.now);
        let (row, column) = (index / columns, index % columns);
        let corner = origin + vec2(column as f32 * (width + GRID_GAP), row as f32 * (tile_height + GRID_GAP));
        // Only a tile in view asks for its picture: a full shelf is several times what the window shows.
        let in_view = ui.is_rect_visible(Rect::from_min_size(corner, vec2(width, tile_height.max(TILE_MIN_WIDTH))));
        let art = if dormant || !in_view { class.into() } else { ctx.art(key, class) };
        let mut cell = ui
            .new_child(UiBuilder::new().id_salt(key).max_rect(Rect::from_min_size(corner, vec2(width, f32::INFINITY))));
        let r = cards::shelf_tile(
            &mut cell,
            ctx.style,
            &ShelfTile { name: &name, price: &price, art, dormant, hover, reverse: index % 2 == 1 },
        );
        tile_height = r.rect.height();
        let now_active = r.hovered() || r.has_focus();
        if now_active != active {
            ui.ctx().data_mut(|d| d.insert_temp(id, now_active));
            cards::sticker_hover(ctx.tweens, id, now_active, true, ctx.style.reduced_motion, ctx.now);
        }
    }
    let rows = count.div_ceil(columns);
    let grid_height = if rows == 0 { 0.0 } else { rows as f32 * tile_height + (rows - 1) as f32 * GRID_GAP };
    ui.allocate_space(vec2(ui.available_width(), GRID_PAD.y + grid_height + GRID_PAD.x));
}
