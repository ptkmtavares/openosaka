//! The text of a diagnostic on stderr.
//!
//! An event with a `detail` field is a line of text for the player and prints as `LEVEL: DETAIL`, the shape of the
//! `warning: ...` lines. Any other event prints as `LEVEL: [part] message key=value ...`.

use std::fmt::{self, Write as _};

use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{
    fmt::{FmtContext, FormatEvent, FormatFields, format::Writer},
    registry::LookupSpan,
};

/// The fields of an event as the terminal shows them.
#[derive(Default)]
pub(super) struct Shown {
    /// The event's `message`.
    pub(super) message: Option<String>,
    /// The `detail` text of a line for the player.
    pub(super) detail: Option<String>,
    /// The remaining fields in call order, without the stable `event` name.
    pub(super) fields: Vec<(&'static str, String)>,
}

impl Visit for Shown {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let text = format!("{value:?}");
        match field.name() {
            "message" => self.message = Some(text),
            "detail" => self.detail = Some(text),
            "event" => {}
            name => self.fields.push((name, text)),
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "message" => self.message = Some(value.to_owned()),
            "detail" => self.detail = Some(value.to_owned()),
            "event" => {}
            name => self.fields.push((name, value.to_owned())),
        }
    }
}

/// The word that starts a line: `warning` and `error` match the project's messages.
pub(super) fn level_word(level: &Level) -> &'static str {
    match *level {
        Level::ERROR => "error",
        Level::WARN => "warning",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "trace",
    }
}

/// Formats events for stderr.
pub(super) struct Terminal;

impl<S, N> FormatEvent<S, N> for Terminal
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _: &FmtContext<'_, S, N>, mut out: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let metadata = event.metadata();
        let mut shown = Shown::default();
        event.record(&mut shown);
        let level = level_word(metadata.level());
        if let Some(detail) = shown.detail {
            return writeln!(out, "{level}: {detail}");
        }
        let target = metadata.target();
        write!(out, "{level}: [{}]", target.strip_prefix("openosaka::").unwrap_or(target))?;
        if let Some(message) = &shown.message {
            write!(out, " {message}")?;
        }
        let mut fields = String::new();
        for (name, value) in &shown.fields {
            write!(fields, " {name}={value}")?;
        }
        writeln!(out, "{fields}")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    /// Collects what the terminal layer writes.
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_text_for_the_player_keeps_the_shape_of_the_old_warning_lines_and_a_fact_shows_its_part() {
        let written = Arc::new(Mutex::new(Vec::new()));
        let handle = Arc::clone(&written);
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().event_format(Terminal).with_writer(move || Sink(handle.clone())));
        tracing::subscriber::with_default(subscriber, || {
            // The fields `warning!` emits.
            tracing::warn!(target: "openosaka::mods", event = "mods.warning", detail = %format_args!("mod `{}` ignored", "a"));
            tracing::info!(target: "openosaka::startup", event = "startup.world_ready", width = 800, headless = false, "World ready");
            tracing::error!(target: "wgpu_core", "device lost");
        });
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        assert_eq!(
            text,
            "warning: mod `a` ignored\ninfo: [startup] World ready width=800 headless=false\nerror: [wgpu_core] device lost\n"
        );
    }
}
