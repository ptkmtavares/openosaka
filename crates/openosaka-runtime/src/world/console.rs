//! Where a world writes its console lines: the library never prints, the frontend that owns stdout does.

use std::fmt;

/// The receiver of a world's console lines (`window ...`, `profile: ...`, the headless digests, the update rate).
/// [`Console::silent`] drops them: a [`super::session::Session`] must not write to stdout, which may carry a protocol.
/// A frontend passes [`Console::to`] with the function that prints one line; the lines reach it in the order, and at
/// the moments, the world produces them, so the terminal shows the same text as when the world printed them itself.
/// Warnings and errors are not console lines: they go to stderr.
#[derive(Clone, Copy, Default)]
pub struct Console<'a>(Option<&'a (dyn Fn(fmt::Arguments<'_>) + Sync)>);

impl<'a> Console<'a> {
    /// Drops every line.
    pub const fn silent() -> Self {
        Self(None)
    }

    /// Hands every line, without its line break, to `sink`.
    pub const fn to(sink: &'a (dyn Fn(fmt::Arguments<'_>) + Sync)) -> Self {
        Self(Some(sink))
    }

    /// Whether the lines are dropped, so a message the player needs must go to stderr.
    pub(super) const fn is_silent(self) -> bool {
        self.0.is_none()
    }

    /// Writes one line.
    pub(super) fn say(self, line: fmt::Arguments<'_>) {
        if let Some(sink) = self.0 {
            sink(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;
    use std::sync::Mutex;

    use super::Console;

    #[test]
    fn lines_reach_the_sink_in_order_and_a_silent_console_drops_them() {
        let seen = Mutex::new(Vec::<String>::new());
        let sink = |line: fmt::Arguments<'_>| seen.lock().expect("lines").push(line.to_string());
        let console = Console::to(&sink);
        console.say(format_args!("window {}x{}", 800, 600));
        console.say(format_args!("pacing modern"));
        Console::silent().say(format_args!("dropped"));
        assert_eq!(*seen.lock().expect("lines"), ["window 800x600", "pacing modern"]);
    }
}
