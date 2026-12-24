//! Whether another program plays sound, asked of the PulseAudio server (PipeWire serves the same protocol): a playback
//! stream of another process that is neither corked nor muted. A thread sleeps on a subscription to stream changes and
//! asks for the list on a second connection when one comes. It connects again when the server goes away.

use std::{
    io::{BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

use pulseaudio::protocol::{
    self, AuthParams, AuthReply, Command, Prop, Props, ProtocolError, SetClientNameReply, SinkInputInfo,
    SinkInputInfoList, SubscriptionEventFacility, SubscriptionMask,
};

/// The name the server shows for the watching connections.
const CLIENT_NAME: &std::ffi::CStr = c"openosaka-wallpaper";

/// The `media.role` of the short sounds of the desktop itself, which are nobody playing anything.
const EVENT_ROLE: &[u8] = b"event";

/// The longest one answer of the server is waited for, so a server that hangs is given up on.
const ANSWER: Duration = Duration::from_secs(5);

/// The wait before connecting again, doubled after each failure up to [`RETRY_LAST`].
const RETRY_FIRST: Duration = Duration::from_secs(1);

/// The longest wait between two attempts to connect.
const RETRY_LAST: Duration = Duration::from_secs(30);

/// What the watcher shares with its thread to end it, whatever it waits for.
struct Link {
    /// The sockets the thread may be waiting on; `None` once the watch ended.
    sockets: Mutex<Option<Vec<UnixStream>>>,
}

impl Link {
    fn sockets(&self) -> MutexGuard<'_, Option<Vec<UnixStream>>> {
        self.sockets.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a handle of `socket` for [`Link::end`]; refused once the watch ended.
    fn hold(&self, socket: &UnixStream) -> Result<(), String> {
        let socket = socket.try_clone().map_err(|error| format!("listening to PulseAudio: {error}"))?;
        self.sockets().as_mut().ok_or("the watch ended")?.push(socket);
        Ok(())
    }

    /// Lets go of the sockets of a failed stay with the server.
    fn forget(&self) {
        if let Some(sockets) = self.sockets().as_mut() {
            sockets.clear();
        }
    }

    fn ended(&self) -> bool {
        self.sockets().is_none()
    }

    /// Ends the watch: a read in progress returns.
    fn end(&self) {
        for socket in self.sockets().take().into_iter().flatten() {
            // A socket the server already closed has nothing left to wake.
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

/// One connection to the server, after the handshake.
struct Connection {
    socket: BufReader<UnixStream>,
    version: u16,
    sequence: u32,
}

impl Connection {
    fn open(path: &Path, link: &Link) -> Result<Self, String> {
        let socket = UnixStream::connect(path).map_err(|error| format!("connecting to {}: {error}", path.display()))?;
        link.hold(&socket)?;
        socket
            .set_read_timeout(Some(ANSWER))
            .and_then(|()| socket.set_write_timeout(Some(ANSWER)))
            .map_err(|error| format!("listening to PulseAudio: {error}"))?;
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

/// How often the thread tries the server again, and whether it already said why it has to.
struct Retry {
    wait: Duration,
    warned: bool,
}

impl Default for Retry {
    fn default() -> Self {
        Self { wait: RETRY_FIRST, warned: false }
    }
}

/// One stay with the server: reports each change of `playing` until a connection fails.
fn listen(
    path: &Path,
    link: &Link,
    playing: &mut bool,
    retry: &mut Retry,
    report: &impl Fn(bool),
) -> Result<std::convert::Infallible, String> {
    let failed = |error: ProtocolError| format!("listening to PulseAudio: {error}");
    let mut changes = Connection::open(path, link)?;
    changes.subscribe().map_err(failed)?;
    // The next change may be hours away.
    changes.socket.get_ref().set_read_timeout(None).map_err(|error| format!("listening to PulseAudio: {error}"))?;
    let mut asks = Connection::open(path, link)?;
    *retry = Retry::default();
    let own = std::process::id();
    loop {
        let now = asks.others_play(own).map_err(failed)?;
        if now != *playing {
            *playing = now;
            report(now);
        }
        changes.changed().map_err(failed)?;
    }
}

/// The sound thread: stays with the server `locate` names until the watch ends.
fn watch(locate: impl Fn() -> Option<PathBuf>, link: &Link, report: impl Fn(bool)) {
    let mut playing = false;
    let mut retry = Retry::default();
    while !link.ended() {
        let stayed = match locate() {
            Some(path) => listen(&path, link, &mut playing, &mut retry, &report),
            None => Err("no PulseAudio server socket".to_owned()),
        };
        let Err(error) = stayed;
        if link.ended() {
            break;
        }
        link.forget();
        // A server that went away plays nothing.
        if std::mem::take(&mut playing) {
            report(false);
        }
        if !std::mem::replace(&mut retry.warned, true) {
            openosaka_runtime::warning!(
                "startup",
                "wallpaper.on_audio has no effect until the sound server answers: {error}"
            );
        }
        thread::park_timeout(retry.wait);
        retry.wait = (retry.wait * 2).min(RETRY_LAST);
    }
}

/// Watches for other programs' sound until dropped.
pub(crate) struct AudioWatch {
    link: Arc<Link>,
    thread: Option<JoinHandle<()>>,
}

impl AudioWatch {
    /// Calls `report` from its own thread with whether another program plays, on each change. `None`, after a warning,
    /// when the thread cannot start.
    pub(crate) fn start(report: impl Fn(bool) + Send + 'static) -> Option<Self> {
        Self::start_at(pulseaudio::socket_path_from_env, report)
    }

    fn start_at(
        locate: impl Fn() -> Option<PathBuf> + Send + 'static,
        report: impl Fn(bool) + Send + 'static,
    ) -> Option<Self> {
        let link = Arc::new(Link { sockets: Mutex::new(Some(Vec::new())) });
        let shared = Arc::clone(&link);
        let thread =
            thread::Builder::new().name("openosaka-sound".to_owned()).spawn(move || watch(locate, &shared, report));
        match thread {
            Ok(thread) => Some(Self { link, thread: Some(thread) }),
            Err(error) => {
                openosaka_runtime::warning!("startup", "wallpaper.on_audio has no effect: {error}");
                None
            }
        }
    }

    /// The events socket answers nothing while nothing plays, so an idle watch already costs nothing.
    pub(crate) fn set_idle(&self, _idle: bool) {}
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        self.link.end();
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CString, os::unix::net::UnixListener, time::Instant};

    /// The longest the tests wait for the watcher to do something it does at once or within [`RETRY_FIRST`].
    const PATIENCE: Duration = Duration::from_secs(10);

    fn server(name: &str) -> (openosaka_testkit::Scratch, UnixListener, PathBuf) {
        let scratch = openosaka_testkit::Scratch::new(name);
        std::fs::create_dir_all(scratch.dir()).unwrap();
        let path = scratch.dir().join("native");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        (scratch, listener, path)
    }

    fn accept(listener: &UnixListener) -> UnixStream {
        let started = Instant::now();
        loop {
            match listener.accept() {
                Ok((socket, _)) => return socket,
                Err(error) => assert!(started.elapsed() < PATIENCE, "no connection: {error}"),
            }
            thread::yield_now();
        }
    }

    #[test]
    fn a_server_that_never_answers_does_not_hold_the_watch_open() {
        let (_scratch, listener, path) = server("sound-hung");
        let watch = AudioWatch::start_at(move || Some(path.clone()), |_| {}).unwrap();
        let _silent = accept(&listener);
        let started = Instant::now();
        drop(watch);
        assert!(started.elapsed() < ANSWER, "{:?}", started.elapsed());
    }

    #[test]
    fn a_server_that_goes_away_is_connected_to_again() {
        let (_scratch, listener, path) = server("sound-gone");
        let watch = AudioWatch::start_at(move || Some(path.clone()), |_| {}).unwrap();
        drop(accept(&listener));
        drop(accept(&listener));
        drop(watch);
    }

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
