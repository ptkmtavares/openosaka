use ksni::{
    Icon, MenuItem, ToolTip,
    blocking::{Handle, TrayMethods},
    menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu},
};

use super::{Available, Dispatch, Frontend, Pick, Slot, SpeedMenu};
use crate::speed_label;

pub(super) struct NativeTray(Handle<Model>);

impl NativeTray {
    pub(super) fn new(
        frontend: Frontend,
        available: Available,
        speed: Option<SpeedMenu>,
        dispatch: Dispatch,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (mut argb, width, height) = crate::icon_pixels()?;
        for pixel in argb.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        let icon = Icon { width: i32::try_from(width)?, height: i32::try_from(height)?, data: argb };
        let speed = speed.map(|menu| Speeds { options: menu.options(), current: menu.current });
        Ok(Self(Model { frontend, icon, available, speed, paused: false, dispatch }.spawn()?))
    }

    /// Marks `milli` in the Speed submenu; the menu is read again by the shell.
    pub(super) fn set_speed(&self, milli: u32) {
        self.0.update(|model| {
            if let Some(speeds) = model.speed.as_mut() {
                speeds.current = milli;
            }
        });
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        self.0.shutdown().wait();
    }
}

/// The speeds offered and the one marked.
struct Speeds {
    options: Vec<u32>,
    current: u32,
}

struct Model {
    frontend: Frontend,
    icon: Icon,
    available: Available,
    speed: Option<Speeds>,
    /// Whether Pause Wallpaper is checked.
    paused: bool,
    dispatch: Dispatch,
}

impl Model {
    fn speed_menu(speeds: &Speeds) -> MenuItem<Self> {
        let options = speeds.options.clone();
        let selected = options.iter().position(|&milli| milli == speeds.current).unwrap_or(options.len());
        let labels =
            options.iter().map(|&milli| RadioItem { label: speed_label(milli), ..Default::default() }).collect();
        SubMenu {
            label: "Speed".into(),
            submenu: vec![
                RadioGroup {
                    selected,
                    select: Box::new(move |model: &mut Self, index| {
                        let Some(&milli) = options.get(index) else { return };
                        if let Some(speeds) = model.speed.as_mut() {
                            speeds.current = milli;
                        }
                        (model.dispatch)(Pick::Speed(milli));
                    }),
                    options: labels,
                }
                .into(),
            ],
            ..Default::default()
        }
        .into()
    }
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
            .slots()
            .iter()
            .filter_map(|&slot| match slot {
                Slot::Speed => self.speed.as_ref().map(Self::speed_menu),
                Slot::Pause(label) => Some(
                    CheckmarkItem {
                        label: label.into(),
                        checked: self.paused,
                        activate: Box::new(|model: &mut Self| {
                            model.paused = !model.paused;
                            (model.dispatch)(Pick::Pause(model.paused));
                        }),
                        ..Default::default()
                    }
                    .into(),
                ),
                Slot::Entry(label, entry) => Some(
                    StandardItem {
                        label: label.into(),
                        enabled: self.available.allows(entry),
                        activate: Box::new(move |model: &mut Self| (model.dispatch)(Pick::Entry(entry))),
                        ..Default::default()
                    }
                    .into(),
                ),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_menu_marks_only_the_offered_current_speed() {
        for (current, expected) in [(500, Some("x0.5")), (1000, Some("x1")), (1500, None)] {
            let speeds = Speeds { options: vec![500, 1000], current };
            let MenuItem::SubMenu(menu) = Model::speed_menu(&speeds) else { panic!("speed submenu") };
            let Some(MenuItem::RadioGroup(group)) = menu.submenu.first() else { panic!("speed choices") };
            let selected = group.options.get(group.selected).map(|option| option.label.as_str());
            assert_eq!(selected, expected, "speed {current}");
        }
    }
}
