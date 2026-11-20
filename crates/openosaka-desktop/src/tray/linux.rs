use ksni::{
    Icon, MenuItem, ToolTip,
    blocking::{Handle, TrayMethods},
    menu::StandardItem,
};

use super::{Dispatch, Entry, Frontend};

pub(super) struct NativeTray(Handle<Model>);

impl NativeTray {
    pub(super) fn new(
        frontend: Frontend,
        settings: bool,
        dispatch: Dispatch,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (mut argb, width, height) = crate::icon_pixels()?;
        for pixel in argb.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        let icon = Icon { width: i32::try_from(width)?, height: i32::try_from(height)?, data: argb };
        Ok(Self(Model { frontend, icon, settings, dispatch }.spawn()?))
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        self.0.shutdown().wait();
    }
}

struct Model {
    frontend: Frontend,
    icon: Icon,
    settings: bool,
    dispatch: Dispatch,
}

impl ksni::Tray for Model {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        match self.frontend {
            Frontend::Game => "openosaka",
            Frontend::Wallpaper => "openosaka-wallpaper",
        }
        .into()
    }

    fn title(&self) -> String {
        self.frontend.title().into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: self.title(), ..Default::default() }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![self.icon.clone()]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        self.frontend
            .entries()
            .iter()
            .map(|&(label, entry)| {
                StandardItem {
                    label: label.into(),
                    enabled: self.settings || !matches!(entry, Entry::Settings),
                    activate: Box::new(move |model: &mut Self| (model.dispatch)(entry)),
                    ..Default::default()
                }
                .into()
            })
            .collect()
    }
}
