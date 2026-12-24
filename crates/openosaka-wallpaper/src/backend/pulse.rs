//! Whether another program plays sound, asked of the PulseAudio server (PipeWire serves the same protocol): a playback
//! stream of another process that is neither corked nor muted. A thread sleeps on a subscription to stream changes and
//! asks for the list on a second connection when one comes.

use std::{
    io::{BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    thread::{self, JoinHandle},
};

use pulseaudio::protocol::{
    self, AuthParams, AuthReply, Command, Prop, Props, ProtocolError, SetClientNameReply, SinkInputInfo,
    SinkInputInfoList, SubscriptionEventFacility, SubscriptionMask,
};

/// The name the server shows for the watching connections.
const CLIENT_NAME: &std::ffi::CStr = c"openosaka-wallpaper";

/// The `media.role` of the short sounds of the desktop itself, which are nobody playing anything.
const EVENT_ROLE: &[u8] = b"event";

/// One connection to the server, after the handshake.
struct Connection {
    socket: BufReader<UnixStream>,
    version: u16,
    sequence: u32,
}

impl Connection {
    fn open() -> Result<Self, String> {
        let path = pulseaudio::socket_path_from_env().ok_or("no PulseAudio server socket")?;
        let socket =
            UnixStream::connect(&path).map_err(|error| format!("connecting to {}: {error}", path.display()))?;
        let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
        let mut connection = Self { socket: BufReader::new(socket), version: protocol::MAX_VERSION, sequence: 0 };
        let failed = |error: ProtocolError| format!("PulseAudio handshake: {error}");
        let auth = AuthParams { version: protocol::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie };
        connection.send(&Command::Auth(auth)).map_err(failed)?;
        let (_, reply) =
            protocol::read_reply_message::<AuthReply>(&mut connection.socket, connection.version).map_err(failed)?;
        connection.version = protocol::MAX_VERSION.min(reply.version);
        let mut props = Props::new();
        props.set(Prop::ApplicationName, CLIENT_NAME);
        connection.send(&Command::SetClientName(props)).map_err(failed)?;
        protocol::read_reply_message::<SetClientNameReply>(&mut connection.socket, connection.version)
            .map_err(failed)?;
        Ok(connection)
    }

    fn send(&mut self, command: &Command) -> Result<(), ProtocolError> {
        protocol::write_command_message(self.socket.get_mut(), self.sequence, command, self.version)?;
        self.sequence = self.sequence.wrapping_add(1);
        self.socket.get_mut().flush().map_err(ProtocolError::Io)
    }

    /// Asks to be told about playback streams from now on.
    fn subscribe(&mut self) -> Result<(), ProtocolError> {
        self.send(&Command::Subscribe(SubscriptionMask::SINK_INPUT))?;
        protocol::read_ack_message(&mut self.socket).map(drop)
    }

    /// Waits for the next change of a playback stream.
    fn changed(&mut self) -> Result<(), ProtocolError> {
        loop {
            if let (_, Command::SubscribeEvent(event)) = protocol::read_command_message(&mut self.socket, self.version)?
                && event.event_facility == SubscriptionEventFacility::SinkInput
            {
                return Ok(());
            }
        }
    }

    /// Whether a stream of a process other than `own` plays.
    fn others_play(&mut self, own: u32) -> Result<bool, ProtocolError> {
        self.send(&Command::GetSinkInputInfoList)?;
        let (_, streams) = protocol::read_reply_message::<SinkInputInfoList>(&mut self.socket, self.version)?;
        Ok(streams.iter().any(|stream| plays(stream, own)))
    }
}

/// Whether `stream` is a process other than `own` playing something.
fn plays(stream: &SinkInputInfo, own: u32) -> bool {
    !stream.corked
        && !stream.muted
        && text(&stream.props, Prop::MediaRole) != Some(EVENT_ROLE)
        && text(&stream.props, Prop::ApplicationProcessId) != Some(own.to_string().as_bytes())
}

/// A property without its terminating NUL.
fn text(props: &Props, prop: Prop) -> Option<&[u8]> {
    props.get(prop).map(|value| value.strip_suffix(&[0]).unwrap_or(value))
}

/// Watches for other programs' sound until dropped.
pub(crate) struct AudioWatch {
    /// The subscribed socket, to end the thread's wait.
    events: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl AudioWatch {
    /// Calls `report` from its own thread with whether another program plays, now and on each change. `None`, after a
    /// warning, without a sound server.
    pub(crate) fn start(report: impl Fn(bool) + Send + 'static) -> Option<Self> {
        match Self::try_start(report) {
            Ok(watch) => Some(watch),
            Err(error) => {
                openosaka_runtime::warning!("startup", "wallpaper.on_audio has no effect: {error}");
                None
            }
        }
    }

    fn try_start(report: impl Fn(bool) + Send + 'static) -> Result<Self, String> {
        let failed = |error: ProtocolError| format!("listening to PulseAudio: {error}");
        let mut changes = Connection::open()?;
        changes.subscribe().map_err(failed)?;
        let mut asks = Connection::open()?;
        let events =
            changes.socket.get_ref().try_clone().map_err(|error| format!("listening to PulseAudio: {error}"))?;
        let thread = thread::Builder::new()
            .name("openosaka-sound".to_owned())
            .spawn(move || {
                let own = std::process::id();
                let mut playing = false;
                while let Ok(now) = asks.others_play(own) {
                    if now != playing {
                        playing = now;
                        report(now);
                    }
                    if changes.changed().is_err() {
                        break;
                    }
                }
                // A server that went away plays nothing.
                if playing {
                    report(false);
                }
            })
            .map_err(|error| format!("starting the sound thread: {error}"))?;
        Ok(Self { events, thread: Some(thread) })
    }
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        // The read the thread sleeps in ends; a failure to shut down would leave nothing to join.
        if self.events.shutdown(Shutdown::Both).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn stream(pid: u32, role: Option<&str>) -> SinkInputInfo {
        let mut stream = SinkInputInfo::default();
        let value = |text: &str| CString::new(text).unwrap();
        stream.props.set(Prop::ApplicationProcessId, value(&pid.to_string()));
        if let Some(role) = role {
            stream.props.set(Prop::MediaRole, value(role));
        }
        stream
    }

    #[test]
    fn only_an_audible_stream_of_another_program_counts() {
        assert!(plays(&stream(7, None), 1));
        assert!(plays(&stream(7, Some("music")), 1));
        assert!(!plays(&stream(1, None), 1), "the game's own stream");
        assert!(!plays(&stream(7, Some("event")), 1), "a desktop sound");
        assert!(!plays(&SinkInputInfo { corked: true, ..stream(7, None) }, 1), "paused");
        assert!(!plays(&SinkInputInfo { muted: true, ..stream(7, None) }, 1));
    }
}
