//! What the menu is told about the saves, the mods, the presets and the catalogue, read from the same places the
//! `openosaka save`, `mod` and `config preset` commands read. The window answers the menu's questions with these, and
//! `debug capture --menu` fills the menu the same way.

use std::collections::BTreeMap;
use std::path::Path;

use openosaka_config::{Settings, presets};
use openosaka_content::ContentStore;
#[cfg(feature = "debug")]
use openosaka_menu::host::{Build, Platform, Playing, Snapshot};
use openosaka_menu::host::{CatalogueItem, ItemClass, Owned, PresetRow, Reply, SaveCondition, SaveRow};
use openosaka_runtime::saves::{Condition, OwnedItems, SaveInfo, Saves};
use openosaka_sim::Tables;
use openosaka_sim::items::ItemKind;

/// The pictures of the items `keys`: the one `content` (the base and the mods applied) holds as `ui/sticker_<key>`, else,
/// when `shipped`, the one OpenOsaka ships. An item with no picture, or one that does not decode, is left out and the menu
/// keeps its class sticker. The menu asks as items scroll into view, so the caller passes the content it has open.
pub(crate) fn stickers_reply(content: &ContentStore, keys: &[String], shipped: bool) -> Reply {
    use openosaka_menu::host::{STICKER_IMAGE_PREFIX, StickerImage};

    let of_content = |key: &str| {
        let name = format!("{STICKER_IMAGE_PREFIX}{key}");
        content.origin(&name)?;
        match content.load_ui_image(&name) {
            Ok(texture) => {
                let rgba = texture.mips.into_iter().next()?;
                Some(StickerImage {
                    key: key.to_owned(),
                    size: [texture.width as usize, texture.height as usize],
                    rgba,
                })
            }
            Err(error) => {
                openosaka_runtime::warning!("window", "the picture `{name}` does not read: {error}");
                None
            }
        }
    };
    let of_openosaka = |key: &str| {
        crate::stickers::shipped(key).unwrap_or_else(|error| {
            openosaka_runtime::warning!("window", "the shipped picture of `{key}` does not read: {error}");
            None
        })
    };
    Reply::Stickers(
        keys.iter()
            .filter_map(|key| of_content(key).or_else(|| shipped.then(|| of_openosaka(key)).flatten()))
            .collect(),
    )
}

/// Every save of `saves`, as the menu shows it. A directory that cannot be read gives an empty list and the reason.
pub(crate) fn saves_replies(saves: &Saves<'_>) -> Vec<Reply> {
    match saves.list() {
        Ok(infos) => vec![Reply::Saves(infos.into_iter().map(save_row).collect())],
        Err(error) => vec![Reply::Notice(format!("The saves could not be listed: {error}")), Reply::Saves(Vec::new())],
    }
}

fn save_row(info: SaveInfo) -> SaveRow {
    let condition = match info.condition {
        Condition::Ready(progress) => SaveCondition::Ready {
            balance: progress.balance,
            owned: progress.priced_owned,
            items: progress.priced,
            cleared: progress.cleared,
        },
        Condition::NeedsRecovery => SaveCondition::NeedsRecovery,
        Condition::Damaged(reason) => SaveCondition::Damaged(reason),
        Condition::NewerVersion(version) => SaveCondition::NewerVersion(version),
        Condition::Unreadable(reason) => SaveCondition::Unreadable(reason),
    };
    SaveRow { name: info.name, condition, backup: info.backup, in_use: info.in_use, modified: info.modified }
}

/// What a save read from disk holds, in the menu's terms.
/// The items of a save as the menu names them.
pub(crate) fn owned(items: OwnedItems) -> Owned {
    Owned { items: items.items, kept: items.kept }
}

/// The items a save `name` holds, or why they cannot be read.
pub(crate) fn owned_reply(saves: &Saves<'_>, name: openosaka_config::SaveName) -> Reply {
    let result = saves.owned_items(&name).map(owned).map_err(|error| error.to_string());
    Reply::Owned(name, result)
}

/// Every item the game sells, with its class and price.
pub(crate) fn catalogue(tables: &Tables<'_>) -> Vec<CatalogueItem> {
    tables
        .receivers()
        .iter()
        .filter(|&&(key, kind, price)| tables.is_collectible(key, price) && kind != ItemKind::Ending)
        .map(|&(key, kind, price)| CatalogueItem {
            key: key.to_owned(),
            label: tables.label(key).map(str::to_owned),
            class: match kind {
                ItemKind::Clothing => ItemClass::Clothes,
                ItemKind::Accessory => ItemClass::Accessory,
                ItemKind::RoomItem | ItemKind::Ending => ItemClass::Room,
            },
            price,
        })
        .collect()
}

/// The presets of `dir` and the built-in ones, with the shared settings each sets. A directory that cannot be read gives
/// no presets and the reason.
pub(crate) fn presets_replies(dir: &Path) -> Vec<Reply> {
    let (names, notice) = match presets::list(dir) {
        Ok(listing) => (listing.names, None),
        Err(error) => (Vec::new(), Some(Reply::Notice(format!("The presets could not be listed: {error}")))),
    };
    let rows = names
        .into_iter()
        .filter_map(|name| {
            let preset = presets::load(&name, dir).ok()?;
            let values = preset
                .entries()
                .filter(|(address, _)| address.mode.is_none())
                .map(|(address, value)| {
                    (address.key.name, value.as_str().map_or_else(|| value.to_string(), str::to_owned))
                })
                .collect();
            Some(PresetRow { built_in: presets::is_built_in(&name), name, values })
        })
        .collect();
    notice.into_iter().chain([Reply::Presets(rows)]).collect()
}

/// The installed mods in load order with what they provide and where they meet.
#[cfg(feature = "mods")]
pub(crate) fn mods_replies(content: &Path, mods: &Path, chosen: &BTreeMap<String, String>) -> Vec<Reply> {
    use openosaka_import::modpack::{self, ModState};
    use openosaka_menu::host::{
        ModConflict, ModOption, ModRow, ModStatus, ModsView, Provided, Requirement, RuleChange, RuleOperation,
    };
    use openosaka_rules::stage::Operation;

    let row = |listed: modpack::ListedMod| ModRow {
        options: listed
            .options
            .into_iter()
            .map(|option| {
                let chosen = option.index_of(chosen.get(&option.name).map(String::as_str));
                ModOption { name: option.name, label: option.label, words: option.words, chosen }
            })
            .collect(),
        id: listed.id,
        name: listed.name,
        version: listed.version,
        description: listed.description,
        warnings: listed.warnings,
        position: listed.position,
        state: match listed.state {
            ModState::Ok => ModStatus::Ok,
            ModState::Stale => ModStatus::Stale,
            ModState::Disabled => ModStatus::Disabled,
            ModState::Ignored(reason) => ModStatus::Ignored(reason),
        },
        provides: listed
            .resources
            .into_iter()
            .map(|resource| Provided { path: resource.logical, replaces_base: resource.replaces_base })
            .collect(),
        rule_changes: listed
            .rule_changes
            .into_iter()
            .map(|touch| RuleChange {
                operation: match touch.operation {
                    Operation::Add => RuleOperation::Add,
                    Operation::Modify => RuleOperation::Modify,
                    Operation::Remove => RuleOperation::Remove,
                },
                kind: touch.kind,
                name: touch.name,
                // The loader names a mod's rule file `<mod>/<name>.luau`; the mod lists it as `rules/<name>.luau`.
                file: format!("rules/{}", touch.file.rsplit('/').next().unwrap_or(&touch.file)),
            })
            .collect(),
        requires: listed
            .requires
            .into_iter()
            .map(|requirement| Requirement { id: requirement.id, version: requirement.version })
            .collect(),
    };
    match modpack::list(content, mods) {
        Ok(report) => vec![Reply::Mods(Some(ModsView {
            mods: report.mods.into_iter().map(row).collect(),
            conflicts: report
                .conflicts
                .into_iter()
                .map(|conflict| ModConflict { resource: conflict.resource, mods: conflict.mods })
                .collect(),
        }))],
        Err(error) => {
            openosaka_runtime::warning!("window", "the mod list could not be read: {error}");
            // The tab waits for a list: an empty one ends the wait, and the notice says why it is empty.
            vec![
                Reply::Notice(format!("The mod list could not be read: {error}")),
                Reply::Mods(Some(ModsView { mods: Vec::new(), conflicts: Vec::new() })),
            ]
        }
    }
}

/// A build without mods has none to list.
#[cfg(not(feature = "mods"))]
pub(crate) fn mods_replies(_content: &Path, _mods: &Path, _chosen: &BTreeMap<String, String>) -> Vec<Reply> {
    vec![Reply::Mods(None)]
}

/// What the debug tools open the menu on: `settings` as they are, nothing forced, and a save that plays with this
/// balance and completion at this time of the day, owning the priced ones among `items` and cleared when `ending` is one
/// of them.
#[cfg(feature = "debug")]
pub(crate) fn debug_snapshot<'a>(
    settings: &Settings,
    tables: &Tables<'_>,
    balance: u32,
    completion: f32,
    day_seconds: f32,
    items: impl Iterator<Item = &'a str>,
) -> Snapshot {
    let catalogue = catalogue(tables);
    let (wallpaper, wallpaper_own) = wallpaper_view(settings);
    let mut cleared = false;
    let owned = Owned {
        items: items
            .inspect(|&key| cleared |= key == "ending")
            .filter(|key| catalogue.iter().any(|item| item.key == *key))
            .map(str::to_owned)
            .collect(),
        kept: Vec::new(),
    };
    Snapshot {
        settings: settings.clone(),
        running: settings.clone(),
        forced: Vec::new(),
        platform: Platform::X11,
        build: Build {
            sound: cfg!(feature = "audio"),
            mods: cfg!(feature = "mods"),
            wallpaper: cfg!(feature = "wallpaper"),
        },
        save: settings.game.save.clone(),
        playing: Some(Playing { balance, completion, cleared, day_seconds, owned }),
        catalogue,
        ops: Vec::new(),
        mods_at_start: None,
        wallpaper,
        wallpaper_own,
    }
}

/// The settings as the wallpaper reads them, and the shared settings the file gives it a value of its own for
/// (`[wallpaper.audio]` and the like). Without a readable file the wallpaper has none.
pub(crate) fn wallpaper_view(settings: &Settings) -> (Settings, Vec<String>) {
    let read = || {
        let path = settings.source.as_deref()?;
        let text = std::fs::read_to_string(path).ok()?;
        let view = openosaka_config::parse(&text, path.parent()?, Some(openosaka_config::Mode::Wallpaper)).ok()?;
        let own = openosaka_config::defined_keys(&text)
            .ok()?
            .into_iter()
            .filter_map(|name| name.strip_prefix("wallpaper.").map(str::to_owned))
            .collect();
        Some((view, own))
    };
    read().unwrap_or_else(|| (Settings::default(), Vec::new()))
}

/// The sound output devices of this machine, each name once. Without sound support there are none to choose from.
pub(crate) fn sound_devices_reply() -> Reply {
    #[cfg(feature = "audio")]
    let devices = openosaka_runtime::output_devices()
        .into_iter()
        .map(|device| openosaka_menu::host::SoundDevice { name: device.name, default: device.default })
        .collect();
    #[cfg(not(feature = "audio"))]
    let devices = Vec::new();
    Reply::SoundDevices(devices)
}

/// The graphics cards the game can draw with: each name once, in the order the automatic plan lists them. It
/// creates a graphics instance for each backend, which takes a moment.
pub(crate) fn gpus_reply(backend: openosaka_config::Backend) -> Reply {
    use openosaka_menu::host::{GpuCard, GpuKind};
    use openosaka_render::AdapterKind;

    let mut cards: Vec<GpuCard> = Vec::new();
    for adapter in openosaka_render::adapters(backend) {
        // A backend may list the same card again under a longer name (`NVIDIA ...` and `NVIDIA .../PCIe/SSE2`).
        if cards.iter().any(|card| adapter.name.starts_with(&card.name)) {
            continue;
        }
        let kind = match adapter.kind {
            AdapterKind::Discrete => GpuKind::Discrete,
            AdapterKind::Integrated => GpuKind::Integrated,
            AdapterKind::Software => GpuKind::Software,
            AdapterKind::Other => GpuKind::Other,
        };
        cards.push(GpuCard { name: adapter.name, kind });
    }
    Reply::Gpus(cards)
}
