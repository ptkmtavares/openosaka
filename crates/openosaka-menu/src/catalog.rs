//! Labels and descriptions for the settings registry.

use crate::host::{Build, Platform};

/// A settings group in the order shown in the rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// Window placement and startup.
    Window,
    /// The room picture.
    Picture,
    /// The in-game interface.
    Interface,
    /// Rendering options.
    Graphics,
    /// Animation and frame pacing.
    Motion,
    /// Simulation and saves.
    Game,
    /// Sound playback.
    Sound,
    /// Bindings and pointer controls.
    Controls,
    /// Wallpaper options.
    Wallpaper,
    /// Paths, diagnostics and other settings.
    Advanced,
}

impl Group {
    /// The English group title.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Picture => "Picture",
            Self::Interface => "Interface",
            Self::Graphics => "Graphics",
            Self::Motion => "Motion",
            Self::Game => "Game",
            Self::Sound => "Sound",
            Self::Controls => "Controls",
            Self::Wallpaper => "Wallpaper",
            Self::Advanced => "Advanced",
        }
    }
    /// The Japanese group title.
    pub(crate) fn japanese(self) -> &'static str {
        match self {
            Self::Window => "窓",
            Self::Picture => "画面",
            Self::Interface => "表示",
            Self::Graphics => "描画",
            Self::Motion => "動き",
            Self::Game => "ゲーム",
            Self::Sound => "音",
            Self::Controls => "操作",
            Self::Wallpaper => "壁紙",
            Self::Advanced => "詳細",
        }
    }
}

/// One labelled choice accepted by the registry.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Opt {
    /// The text accepted by the registry.
    pub(crate) value: &'static str,
    /// The label shown to the player.
    pub(crate) label: &'static str,
    /// Additional detail beside the option.
    pub(crate) detail: Option<&'static str>,
}

/// A dependency on another setting.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Need {
    /// The setting that controls availability.
    pub(crate) key: &'static str,
    /// Explanation shown when the dependency is not met.
    pub(crate) message: &'static str,
    /// A suggested value, when a switch can resolve the dependency.
    pub(crate) fix: Option<&'static str>,
}

/// The environment used to explain unavailable settings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Env {
    /// Window system.
    pub(crate) platform: Platform,
    /// Features present in this build.
    pub(crate) build: Build,
}

/// Presentation data for exactly one registry key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    /// Registry key.
    pub(crate) key: &'static str,
    /// Group in the settings rail.
    pub(crate) group: Group,
    /// The heading it is listed under inside its group's page; `None` where the group needs no heading.
    pub(crate) section: Option<&'static str>,
    /// Player-facing label.
    pub(crate) label: &'static str,
    /// Player-facing explanation.
    pub(crate) about: &'static str,
    /// Labels for registry choice values.
    pub(crate) options: &'static [Opt],
    /// Included in the Basics view.
    pub(crate) basics: bool,
    /// Dependency on a different setting, if any.
    pub(crate) needs: Option<Need>,
    /// Unavailability reason for this environment.
    pub(crate) avail: Option<fn(&Env) -> Option<&'static str>>,
    /// Confirmation shown before changing a potentially disruptive setting.
    pub(crate) confirm: Option<&'static str>,
}

fn placement(env: &Env) -> Option<&'static str> {
    (env.platform == Platform::Wayland).then_some("Wayland does not let a window do this.")
}
fn sound(env: &Env) -> Option<&'static str> {
    (!env.build.sound).then_some("This build has no sound.")
}

mod advanced;
mod controls;
mod game;
mod graphics;
mod interface;
mod motion;
mod picture;
mod sound;
mod wallpaper;
mod window;

/// Every entry in rail order.
pub(crate) fn entries() -> impl Iterator<Item = &'static Entry> {
    [
        window::ENTRIES,
        picture::ENTRIES,
        interface::ENTRIES,
        graphics::ENTRIES,
        motion::ENTRIES,
        game::ENTRIES,
        sound::ENTRIES,
        controls::ENTRIES,
        wallpaper::ENTRIES,
        advanced::ENTRIES,
    ]
    .into_iter()
    .flatten()
}

/// The name of `entry` where no heading is around it: a label that only finishes its heading says the whole of it.
pub(crate) fn standalone_label(entry: &'static Entry) -> &'static str {
    match entry.key {
        "wallpaper.on_focused" => "Another app is focused",
        "wallpaper.on_maximized" => "Another app is maximized",
        "wallpaper.on_fullscreen" => "Another app is full screen",
        "wallpaper.on_audio" => "Another app plays audio",
        _ => entry.label,
    }
}

/// Looks up presentation data by registry key.
pub(crate) fn entry(key: &str) -> Option<&'static Entry> {
    entries().find(|entry| entry.key == key)
}

/// Splits a game item key into its display name.
pub(crate) fn item_name(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut prev_lower = false;
    let mut iter = key.chars().peekable();
    while let Some(c) = iter.next() {
        if prev_lower && (c.is_ascii_uppercase() || c.is_ascii_digit()) {
            out.push(' ');
            if c.is_ascii_uppercase() && iter.peek().is_some_and(char::is_ascii_lowercase) {
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(c);
            }
        } else if out.is_empty() {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
        prev_lower = c.is_ascii_lowercase();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_config::keys::{Control, key, keys};

    #[test]
    fn catalogue_covers_the_registry_once() {
        for setting in keys() {
            assert_eq!(entries().filter(|entry| entry.key == setting.name).count(), 1, "{}", setting.name);
        }
        for entry in entries() {
            assert!(key(entry.key).is_some(), "{}", entry.key);
        }
    }

    #[test]
    fn each_section_of_a_group_is_listed_in_one_run() {
        let mut seen = Vec::new();
        let mut last = None;
        for entry in entries() {
            let here = (entry.group, entry.section);
            if last != Some(here) {
                assert!(!seen.contains(&here), "{}: {here:?} is split", entry.key);
                seen.push(here);
                last = Some(here);
            }
        }
    }

    #[test]
    fn choices_have_labels() {
        for setting in keys() {
            if let Control::Choice(choices) = setting.control() {
                let entry = entry(setting.name).expect("setting is in catalogue");
                for choice in choices {
                    assert!(entry.options.iter().any(|option| option.value == *choice), "{}: {}", setting.name, choice);
                }
            }
        }
    }

    #[test]
    fn item_names_split_game_keys() {
        assert_eq!(item_name("clothCheerLeader"), "Cloth cheer leader");
        assert_eq!(item_name("nekoMimi"), "Neko mimi");
    }
}
