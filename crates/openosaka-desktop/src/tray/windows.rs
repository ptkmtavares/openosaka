use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, Submenu},
};

use super::{Dispatch, Entry, Frontend, Pick, Slot, SpeedMenu};
use crate::speed_label;

pub(super) struct NativeTray {
    _icon: TrayIcon,
    _dispatch: Arc<Dispatch>,
    /// The Speed submenu's items with their speeds. They live on the event loop thread, like the icon.
    speeds: Vec<(u32, CheckMenuItem)>,
}

/// The menu id of Pause Wallpaper.
const PAUSE_ID: &str = "openosaka-pause";

/// The menu id of the Speed item for `milli`.
fn speed_id(milli: u32) -> String {
    format!("openosaka-speed-{milli}")
}

impl NativeTray {
    pub(super) fn new(
        frontend: Frontend,
        available: super::Available,
        speed: Option<SpeedMenu>,
        dispatch: Dispatch,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (pixels, width, height) = crate::icon_pixels()?;
        let menu = Menu::new();
        let mut speeds = Vec::new();
        for &slot in frontend.slots() {
            match slot {
                Slot::Entry(label, entry) => {
                    menu.append(&MenuItem::with_id(entry.id(), label, available.allows(entry), None))?;
                }
                Slot::Pause(label) => menu.append(&CheckMenuItem::with_id(PAUSE_ID, label, true, false, None))?,
                Slot::Speed => {
                    let Some(speed) = &speed else { continue };
                    let submenu = Submenu::new("Speed", true);
                    for milli in speed.options() {
                        let item = CheckMenuItem::with_id(
                            speed_id(milli),
                            speed_label(milli),
                            true,
                            milli == speed.current,
                            None,
                        );
                        submenu.append(&item)?;
                        speeds.push((milli, item));
                    }
                    menu.append(&submenu)?;
                }
            }
        }
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_rgba(pixels, width, height)?)
            .with_tooltip(frontend.title())
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .build()?;
        let dispatch = Arc::new(dispatch);
        let callback = Arc::downgrade(&dispatch);
        let offered: Vec<u32> = speeds.iter().map(|&(milli, _)| milli).collect();
        // The menu flips the item's mark on each click; this follows it.
        let paused = AtomicBool::new(false);
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let Some(dispatch) = callback.upgrade() else { return };
            let id = event.id().as_ref();
            if id == PAUSE_ID {
                dispatch(Pick::Pause(!paused.fetch_xor(true, Ordering::Relaxed)));
            } else if let Some(&milli) = offered.iter().find(|&&milli| id == speed_id(milli)) {
                dispatch(Pick::Speed(milli));
            } else if let Some(entry) = frontend.slots().iter().find_map(|slot| match slot {
                Slot::Entry(_, entry) if id == entry.id() => Some(*entry),
                _ => None,
            }) {
                dispatch(Pick::Entry(entry));
            }
        })));
        Ok(Self { _icon: icon, _dispatch: dispatch, speeds })
    }

    /// Checks the item of `milli` and clears the others: the menu marks one speed, and a click toggles its item.
    pub(super) fn set_speed(&self, milli: u32) {
        for (speed, item) in &self.speeds {
            item.set_checked(*speed == milli);
        }
    }
}

impl Entry {
    /// The menu id of an entry.
    const fn id(self) -> &'static str {
        match self {
            Self::Show => "openosaka-show",
            Self::Switch => "openosaka-switch",
            Self::Settings => "openosaka-settings",
            Self::OpenSaves => "openosaka-open-saves",
            Self::OpenReports => "openosaka-open-reports",
            Self::OpenMods => "openosaka-open-mods",
            Self::Quit => "openosaka-quit",
        }
    }
}
