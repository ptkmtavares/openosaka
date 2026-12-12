//! Process diagnostics shared by the app and the wallpaper. Only the binaries install a subscriber.
//!
//! Frontends and libraries emit `tracing` events on the targets `openosaka::PART`. A line of text for the player is a
//! [`warning!`]; the game's own facts are events with a stable `event` name and plain fields. The terminal shows both on
//! stderr ([`terminal`]); the opt-in capture records the events of [`capture`] as JSON lines, with their `detail` text
//! redacted ([`redact`]).

mod capture;
mod redact;
mod terminal;

use std::{fmt, io, io::Write as _};

pub use capture::{CaptureInfo, discard_capture, list_captures, read_capture, start_capture};
pub use redact::remember_root;
#[doc(hidden)]
pub use tracing as __tracing;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::{
    Layer,
    filter::{Targets, filter_fn},
    layer::SubscriberExt as _,
    util::SubscriberInitExt as _,
};

/// Emits a line of text for the player, `warning: TEXT` on stderr, and records it, redacted, in the capture. `PART` is
/// the part of the game (`startup`, `graphics`, `audio`, `saves`, `import`, `mods`, `replay`, `config`, `window` or
/// `tools`) and the text is a format string: `openosaka_runtime::warning!("mods", "{id} is ignored: {reason}")`. A
/// process that installed no subscriber, such as a test that calls the library, still gets the line on stderr.
#[macro_export]
macro_rules! warning {
    ($part:literal, $($text:tt)+) => {{
        const _: () = ::std::assert!($crate::diagnostics::is_part($part), "unknown diagnostic part");
        if $crate::diagnostics::__subscribed() {
            $crate::diagnostics::__tracing::warn!(
                target: concat!("openosaka::", $part),
                event = concat!($part, ".warning"),
                detail = %format_args!($($text)+)
            )
        } else {
            $crate::diagnostics::__unsubscribed(format_args!($($text)+))
        }
    }};
}

/// The parts of the game that diagnostics name as `openosaka::PART`. Only their events reach the capture.
pub const PARTS: [&str; 10] =
    ["startup", "graphics", "audio", "saves", "import", "mods", "replay", "config", "window", "tools"];

/// Whether `name` is one of the [`PARTS`]; [`warning!`] checks its part at compile time.
#[doc(hidden)]
pub const fn is_part(name: &str) -> bool {
    let name = name.as_bytes();
    let mut part = 0;
    while part < PARTS.len() {
        let candidate = PARTS[part].as_bytes();
        if candidate.len() == name.len() {
            let mut at = 0;
            while at < name.len() && candidate[at] == name[at] {
                at += 1;
            }
            if at == name.len() {
                return true;
            }
        }
        part += 1;
    }
    false
}

/// Warnings and errors from the game, and the lines that say how a run started or that a setting changed, reach the
/// terminal by default. A part that is not listed here follows `openosaka`; everything else follows the global level.
const DEFAULTS: [(&str, LevelFilter); 5] = [
    ("openosaka", LevelFilter::WARN),
    ("openosaka::startup", LevelFilter::INFO),
    ("openosaka::audio", LevelFilter::INFO),
    ("openosaka::saves", LevelFilter::INFO),
    ("openosaka::config", LevelFilter::INFO),
];

fn default_filter() -> Targets {
    Targets::new().with_default(LevelFilter::ERROR).with_targets(DEFAULTS)
}

/// The directives of `OPENOSAKA_LOG` over the defaults. A bare level replaces every default. A directive replaces the
/// defaults of its own part and of the parts below it, so `openosaka=trace` also raises `openosaka::startup`.
fn filter_with(directives: Targets) -> Targets {
    if directives.default_level().is_some() {
        return directives;
    }
    let replaced = |default: &str| {
        directives.iter().any(|(target, _)| {
            default == target || default.strip_prefix(target).is_some_and(|rest| rest.starts_with("::"))
        })
    };
    let kept = DEFAULTS.into_iter().filter(|(target, _)| !replaced(target));
    Targets::new().with_default(LevelFilter::ERROR).with_targets(kept).with_targets(directives.iter())
}

/// Installs stderr diagnostics for one process. `OPENOSAKA_LOG` selects levels by target, for example
/// `openosaka::graphics=debug`; a target left out keeps its default.
pub fn install() {
    let configured = std::env::var_os("OPENOSAKA_LOG").filter(|value| !value.is_empty());
    let filter = match configured.as_deref().map(|value| value.to_str().and_then(|text| text.parse::<Targets>().ok())) {
        Some(Some(directives)) => filter_with(directives),
        Some(None) => {
            warn(format_args!("invalid OPENOSAKA_LOG; use a level or comma-separated target=level directives"));
            default_filter()
        }
        None => default_filter(),
    };
    let terminal =
        tracing_subscriber::fmt::layer().event_format(terminal::Terminal).with_writer(io::stderr).with_filter(filter);
    // Captured events are DEBUG at most: the hint keeps TRACE call sites of dependencies disabled.
    let capture = capture::CaptureLayer.with_filter(filter_fn(capture::wants).with_max_level_hint(LevelFilter::DEBUG));
    if tracing_subscriber::registry().with(terminal).with(capture).try_init().is_err() {
        warn(format_args!("cannot install diagnostic logging"));
    }
}

/// Applies the settings to the diagnostics: the content and mods folders become `<content>` and `<mods>` in captured
/// texts, and the capture opens when `debug.capture_log` asks for it. When it does not, the records that waited for
/// this answer are dropped.
pub fn configure(settings: &openosaka_config::Settings) {
    remember_root(&settings.content_path(), "<content>");
    remember_root(&settings.mods_dir(), "<mods>");
    if let Some(dir) = settings.config_dir() {
        remember_root(&dir, "<config>");
    }
    if settings.debug.capture_log {
        start_capture();
    } else {
        discard_capture();
    }
}

/// A warning of the diagnostics themselves, written before or without a subscriber.
fn warn(message: fmt::Arguments<'_>) {
    drop(writeln!(io::stderr().lock(), "warning: {message}"));
}

/// Whether the current thread has a subscriber; [`warning!`] prints to stderr itself when it has none.
#[doc(hidden)]
pub fn __subscribed() -> bool {
    tracing::dispatcher::get_default(|dispatch| !dispatch.is::<tracing::subscriber::NoSubscriber>())
}

/// [`warning!`] without a subscriber: the line on stderr, without failing when stderr cannot be written.
#[doc(hidden)]
pub fn __unsubscribed(message: fmt::Arguments<'_>) {
    warn(message);
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;

    #[test]
    fn a_directive_for_one_part_keeps_the_defaults_of_the_others_and_a_bare_level_replaces_them() {
        let one = filter_with("openosaka::graphics=debug".parse().unwrap());
        assert!(one.would_enable("openosaka::graphics", &Level::DEBUG));
        assert!(
            one.would_enable("openosaka::mods", &Level::WARN) && !one.would_enable("openosaka::mods", &Level::INFO)
        );
        assert!(one.would_enable("openosaka::startup", &Level::INFO), "how a run started shows by default");
        assert!(one.would_enable("wgpu_core", &Level::ERROR) && !one.would_enable("wgpu_core", &Level::WARN));
        let off = filter_with("off".parse().unwrap());
        assert!(!off.would_enable("openosaka::mods", &Level::ERROR));
        let raised = filter_with("openosaka=trace".parse().unwrap());
        assert!(raised.would_enable("openosaka::startup", &Level::TRACE), "a parent directive covers its parts");
        assert!(!filter_with("openosaka=off".parse().unwrap()).would_enable("openosaka::startup", &Level::INFO));
    }
}
