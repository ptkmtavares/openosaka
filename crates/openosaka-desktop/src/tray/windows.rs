use std::sync::Arc;

use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

use super::{Dispatch, Entry, Frontend};

pub(super) struct NativeTray {
    _icon: TrayIcon,
    _dispatch: Arc<Dispatch>,
}

impl NativeTray {
    pub(super) fn new(
        frontend: Frontend,
        available: super::Available,
        dispatch: Dispatch,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (pixels, width, height) = crate::icon_pixels()?;
        let menu = Menu::new();
        for &(label, entry) in frontend.entries() {
            menu.append(&MenuItem::with_id(entry.id(), label, available.allows(entry), None))?;
        }
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_rgba(pixels, width, height)?)
            .with_tooltip(frontend.title())
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .build()?;
        let dispatch = Arc::new(dispatch);
        let callback = Arc::downgrade(&dispatch);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(dispatch) = callback.upgrade()
                && let Some((_, entry)) = frontend.entries().iter().find(|(_, entry)| event.id().as_ref() == entry.id())
            {
                dispatch(*entry);
            }
        }));
        Ok(Self { _icon: icon, _dispatch: dispatch })
    }
}

impl Entry {
    const fn id(self) -> &'static str {
        match self {
            Self::Show => "openosaka-show",
            Self::Switch => "openosaka-switch",
            Self::Settings => "openosaka-settings",
            Self::Quit => "openosaka-quit",
        }
    }
}
