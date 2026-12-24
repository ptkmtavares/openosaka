//! User idleness from the X server's MIT-SCREEN-SAVER extension, the clock `xprintidle` and screen lockers read.

use std::time::Duration;

use x11rb::{connection::Connection, protocol::screensaver, rust_connection::RustConnection};

/// MIT-SCREEN-SAVER protocol version asked for: 1.1 is the only version the extension has.
const SCREEN_SAVER_VERSION: (u8, u8) = (1, 1);

/// A connection to the X server that answers how long ago the user last touched the keyboard or the pointer.
pub(super) struct Idle {
    connection: RustConnection,
    root: u32,
}

impl Idle {
    /// Connects to `$DISPLAY` and checks that the server has the extension.
    pub(super) fn connect() -> Result<Self, String> {
        let (connection, screen) =
            RustConnection::connect(None).map_err(|error| format!("connecting to the X server: {error}"))?;
        let root = connection
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or_else(|| "the X server reports no screen".to_owned())?;
        screensaver::query_version(&connection, SCREEN_SAVER_VERSION.0, SCREEN_SAVER_VERSION.1)
            .map_err(|error| format!("asking for the MIT-SCREEN-SAVER extension: {error}"))?
            .reply()
            .map_err(|error| format!("the MIT-SCREEN-SAVER extension is not usable: {error}"))?;
        Ok(Self { connection, root })
    }

    /// Time since the last user input.
    pub(super) fn since_input(&self) -> Result<Duration, String> {
        let info = screensaver::query_info(&self.connection, self.root)
            .map_err(|error| format!("asking the X server for the idle time: {error}"))?
            .reply()
            .map_err(|error| format!("reading the idle time: {error}"))?;
        Ok(Duration::from_millis(u64::from(info.ms_since_user_input)))
    }
}
