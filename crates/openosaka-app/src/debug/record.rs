//! `debug record`: a film of a script, an action or a scenario. Every engine update is one picture (60 a second),
//! drawn offscreen as the window draws it, and the sound is the game's own engine pulled by the same number of samples,
//! so the film is exact however long it takes to make.
//!
//! The pictures go to `ffmpeg` as they are drawn and the sound to a WAV file; a second `ffmpeg` run joins the two.
//! Without `ffmpeg`, or for a folder, the pictures and `sound.wav` are written there. Everything is written beside the
//! target under a temporary name and renamed at the end.

use std::{
    error::Error,
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command as Process, Stdio},
    thread::{self, JoinHandle},
};

use openosaka_config::{DEFAULT_WINDOW_CONFIG, Mode, cli::SettingsArgs};
use openosaka_runtime::session::{Command, SOUNDTRACK_CHANNELS, SOUNDTRACK_RATE, Session, SessionError, Timing};

use super::{
    engine::{self, Setup, StartRequest, capture::Capture},
    live::Live,
    params::CanvasName,
    tools,
    world::{self, MAX_IDLE_UPDATES, STAND_UP},
};
use crate::debug_args::RecordArgs;
use crate::interrupt;

/// Pictures a second: one for each update of the simulation's fixed clock.
const FRAMES_PER_SECOND: u32 = 60;

/// Frames of sound that last as long as one picture.
const SOUND_PER_PICTURE: usize = (SOUNDTRACK_RATE / FRAMES_PER_SECOND) as usize;

/// Updates between two progress lines: five seconds of film.
const PROGRESS_EVERY: u64 = 300;

/// Most bytes of pictures that wait to be compressed together, whatever their size and the number of cores.
const WAITING_BYTES: usize = 1 << 28;

/// Most of `ffmpeg`'s messages that are kept to be shown.
const LOG_LIMIT: u64 = 1 << 16;

/// The video containers `ffmpeg` is asked for, by the extension of `--out`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Container {
    Mp4,
    Mkv,
    Webm,
}

impl Container {
    fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
        }
    }

    /// The encoder arguments of the pictures, BT.709 so that players show the game's colours. On frames of the game,
    /// H.264 `faster` stays within 0.002 SSIM of `medium` for files of the same size in two thirds of the time, and the
    /// VP9 arguments stay within 0.001 SSIM of `good` with `cpu-used` 2 at CRF 30, which makes files a quarter smaller
    /// but takes four times as long.
    fn video_codec(self) -> &'static [&'static str] {
        match self {
            Self::Mp4 | Self::Mkv => &["-c:v", "libx264", "-preset", "faster", "-crf", "18"],
            Self::Webm => &[
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "29",
                "-b:v",
                "0",
                "-row-mt",
                "1",
                "-tile-columns",
                "2",
                "-deadline",
                "realtime",
                "-cpu-used",
                "5",
            ],
        }
    }

    /// The encoder arguments of the sound, and what the container needs.
    fn audio_codec(self) -> &'static [&'static str] {
        match self {
            Self::Mp4 => &["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
            Self::Mkv => &["-c:a", "aac", "-b:a", "192k"],
            Self::Webm => &["-c:a", "libopus", "-b:a", "160k"],
        }
    }
}

/// Where a film goes.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Video(PathBuf, Container),
    Folder(PathBuf),
}

impl Target {
    fn path(&self) -> &Path {
        match self {
            Self::Video(path, _) | Self::Folder(path) => path,
        }
    }
}

/// The name of picture `index`, counted from 1.
fn picture(index: u64) -> String {
    format!("frame-{index:06}.png")
}

const SOUND_FILE: &str = "sound.wav";

/// What `--out` names: a folder (an existing one, a trailing separator or no extension) or a video. `encoder` says
/// whether `ffmpeg` can be run; without it a video becomes the folder of the same name without its extension. Nothing
/// that exists is overwritten.
fn target(out: &Path, encoder: bool) -> Result<Target, String> {
    let text = out.as_os_str().to_string_lossy();
    let folder = out.is_dir() || text.ends_with('/') || text.ends_with(std::path::MAIN_SEPARATOR);
    let container = match out.extension() {
        Some(extension) if !folder => Some(match extension.to_ascii_lowercase().to_str() {
            Some("mp4") => Container::Mp4,
            Some("mkv") => Container::Mkv,
            Some("webm") => Container::Webm,
            _ => {
                return Err(format!("--out {}: unknown film type; use .mp4, .mkv, .webm or a folder", out.display()));
            }
        }),
        _ => None,
    };
    if container.is_some() && exists(out)? {
        return Err(format!("{} exists; debug record does not overwrite it", out.display()));
    }
    let target = match container {
        Some(container) if encoder => Target::Video(out.to_owned(), container),
        Some(_) => Target::Folder(out.with_extension("")),
        None => Target::Folder(out.to_owned()),
    };
    if let Target::Folder(dir) = &target {
        if exists(dir)? && !dir.is_dir() {
            return Err(format!("{} exists and is not a folder", dir.display()));
        }
        for name in [picture(1), SOUND_FILE.to_owned()] {
            let file = dir.join(name);
            if exists(&file)? {
                return Err(format!("{} exists; debug record does not overwrite it", file.display()));
            }
        }
    }
    Ok(target)
}

fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at(path, error)),
    }
}

fn at(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

/// A temporary folder beside the target, on the same file system so that a rename publishes what is in it; removed
/// when dropped.
struct Staging(PathBuf);

impl Staging {
    fn beside(target: &Path) -> Result<Self, String> {
        let name = target.file_name().ok_or_else(|| format!("--out {} has no file name", target.display()))?;
        let parent = target.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|error| at(parent, error))?;
        let dir = parent.join(format!(".{}.recording-{}", name.to_string_lossy(), std::process::id()));
        fs::create_dir(&dir).map_err(|error| at(&dir, error))?;
        Ok(Self(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Gone already when the folder itself was published.
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A 16-bit stereo PCM WAV file written as the sound arrives; [`Wav::finish`] puts the sizes in its header.
struct Wav<W> {
    out: W,
    bytes: Vec<u8>,
    data: u32,
}

/// Bytes of the header [`Wav`] writes.
const WAV_HEADER: u32 = 44;

impl<W: Write + Seek> Wav<W> {
    fn new(mut out: W) -> io::Result<Self> {
        out.write_all(&wav_header(0))?;
        Ok(Self { out, bytes: Vec::new(), data: 0 })
    }

    /// Adds interleaved samples in -1..1.
    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        self.bytes.clear();
        for &sample in samples {
            // The inverse of the scale the sounds are decoded with, so that a sound at full volume keeps its values.
            let value = (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
            self.bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.data = u32::try_from(self.bytes.len())
            .ok()
            .and_then(|added| self.data.checked_add(added))
            .filter(|&data| data <= u32::MAX - WAV_HEADER)
            .ok_or_else(|| io::Error::other("the sound is too long for a WAV file"))?;
        self.out.write_all(&self.bytes)
    }

    fn finish(mut self) -> io::Result<W> {
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&wav_header(self.data))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// The header of a WAV file with `data` bytes of 16-bit PCM at the soundtrack's rate and channels.
fn wav_header(data: u32) -> [u8; WAV_HEADER as usize] {
    let block = SOUNDTRACK_CHANNELS * 2;
    let mut header = [0; WAV_HEADER as usize];
    let mut at = 0;
    let mut put = |bytes: &[u8]| {
        header[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    };
    put(b"RIFF");
    put(&(data + WAV_HEADER - 8).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16_u32.to_le_bytes());
    put(&1_u16.to_le_bytes());
    put(&SOUNDTRACK_CHANNELS.to_le_bytes());
    put(&SOUNDTRACK_RATE.to_le_bytes());
    put(&(SOUNDTRACK_RATE * u32::from(block)).to_le_bytes());
    put(&block.to_le_bytes());
    put(&16_u16.to_le_bytes());
    put(b"data");
    put(&data.to_le_bytes());
    header
}

/// `ffmpeg` with the flags every run of it shares.
fn ffmpeg() -> Process {
    let mut command = Process::new("ffmpeg");
    command.args(["-hide_banner", "-loglevel", "error", "-nostats"]).stdout(Stdio::null()).stderr(Stdio::piped());
    interrupt::shield(&mut command);
    command
}

/// What `ffmpeg` said, when it did not end well.
fn failure(status: std::process::ExitStatus, messages: &[u8]) -> String {
    format!("ffmpeg failed ({status}):\n{}", String::from_utf8_lossy(messages).trim_end())
}

/// A running `ffmpeg` that takes raw pictures on stdin and writes a video without sound.
struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Reads the messages as they come, so that `ffmpeg` never waits to write one.
    messages: Option<JoinHandle<Vec<u8>>>,
}

impl Encoder {
    fn start(video: &Path, container: Container, (width, height): (u32, u32)) -> Result<Self, String> {
        let mut child = ffmpeg()
            .args(["-f", "rawvideo", "-pixel_format", "rgba", "-video_size"])
            .arg(format!("{width}x{height}"))
            .arg("-framerate")
            .arg(FRAMES_PER_SECOND.to_string())
            .args(["-i", "-", "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"])
            .args(container.video_codec())
            .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv"])
            .arg(video)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|error| format!("starting ffmpeg: {error}"))?;
        let stdin = child.stdin.take();
        let messages = child.stderr.take().map(|mut stderr| {
            thread::spawn(move || {
                let mut messages = Vec::new();
                let read = (&mut stderr).take(LOG_LIMIT).read_to_end(&mut messages);
                if read.is_ok() {
                    drop(io::copy(&mut stderr, &mut io::sink()));
                }
                messages
            })
        });
        Ok(Self { child, stdin, messages })
    }

    fn picture(&mut self, rgba: &[u8]) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("ffmpeg takes no more pictures")?;
        match stdin.write_all(rgba) {
            Ok(()) => Ok(()),
            // `ffmpeg` ended early: what it said explains why.
            Err(error) => Err(self.close().err().unwrap_or_else(|| format!("writing to ffmpeg: {error}"))),
        }
    }

    /// Ends the video and waits for `ffmpeg`.
    fn close(&mut self) -> Result<(), String> {
        drop(self.stdin.take());
        let status = self.child.wait().map_err(|error| format!("waiting for ffmpeg: {error}"))?;
        let messages = self.messages.take().and_then(|thread| thread.join().ok()).unwrap_or_default();
        if status.success() { Ok(()) } else { Err(failure(status, &messages)) }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if self.stdin.take().is_some() {
            // The film failed elsewhere: its half of a video is not wanted.
            drop(self.child.kill());
            drop(self.child.wait());
        }
    }
}

/// Joins the video and the sound into `film`.
fn join(video: &Path, sound: &Path, film: &Path, container: Container) -> Result<(), String> {
    let output = ffmpeg()
        .arg("-i")
        .arg(video)
        .arg("-i")
        .arg(sound)
        .args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy"])
        .args(container.audio_codec())
        .arg(film)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("starting ffmpeg: {error}"))?;
    if output.status.success() { Ok(()) } else { Err(failure(output.status, &output.stderr)) }
}

/// Writes `rgba` as the PNG `path`.
fn write_picture(path: &Path, size: (u32, u32), rgba: &[u8]) -> Result<(), String> {
    let mut writer = BufWriter::new(File::create(path).map_err(|error| at(path, error))?);
    crate::png::encode(&mut writer, size, rgba).map_err(|error| at(path, error))?;
    writer.flush().map_err(|error| at(path, error))
}

/// Where the pictures and the sound go until the film is published.
struct Sink {
    target: Target,
    size: (u32, u32),
    /// `None` while the pictures are files.
    encoder: Option<Encoder>,
    /// The picture files not written yet: compressing one takes longer than drawing it, so [`Sink::write_waiting`]
    /// gives each its own thread.
    waiting: Vec<(PathBuf, Vec<u8>)>,
    pictures: u64,
    wav: Wav<BufWriter<File>>,
    /// Declared last: removed after the files in it are closed.
    staging: Staging,
}

impl Sink {
    fn create(target: Target, size: (u32, u32)) -> Result<Self, String> {
        let staging = Staging::beside(target.path())?;
        let encoder = match &target {
            Target::Video(_, container) => {
                let video = staging.0.join(format!("video.{}", container.extension()));
                Some(Encoder::start(&video, *container, size)?)
            }
            Target::Folder(_) => None,
        };
        let sound = staging.0.join(SOUND_FILE);
        let file = File::create(&sound).map_err(|error| at(&sound, error))?;
        let wav = Wav::new(BufWriter::new(file)).map_err(|error| at(&sound, error))?;
        Ok(Self { target, size, encoder, waiting: Vec::new(), pictures: 0, wav, staging })
    }

    fn take(&mut self, rgba: Vec<u8>, sound: &[f32]) -> Result<(), String> {
        self.pictures += 1;
        match &mut self.encoder {
            Some(encoder) => encoder.picture(&rgba)?,
            None => {
                let most = (WAITING_BYTES / rgba.len().max(1)).max(1);
                self.waiting.push((self.staging.0.join(picture(self.pictures)), rgba));
                if self.waiting.len() >= thread::available_parallelism().map_or(1, usize::from).min(most) {
                    self.write_waiting()?;
                }
            }
        }
        self.wav.write(sound).map_err(|error| at(&self.staging.0.join(SOUND_FILE), error))
    }

    fn write_waiting(&mut self) -> Result<(), String> {
        let size = self.size;
        thread::scope(|scope| {
            let writers: Vec<_> =
                self.waiting.iter().map(|(path, rgba)| scope.spawn(move || write_picture(path, size, rgba))).collect();
            writers
                .into_iter()
                .try_for_each(|writer| writer.join().unwrap_or_else(|_| Err("writing a picture panicked".to_owned())))
        })?;
        self.waiting.clear();
        Ok(())
    }

    /// Completes the film and renames it into place, returning where it is.
    fn publish(mut self) -> Result<PathBuf, String> {
        self.write_waiting()?;
        let Self { target, mut encoder, wav, staging, .. } = self;
        if let Some(encoder) = &mut encoder {
            encoder.close()?;
        }
        let sound = staging.0.join(SOUND_FILE);
        drop(wav.finish().map_err(|error| at(&sound, error))?);
        match target {
            Target::Video(out, container) => {
                let video = staging.0.join(format!("video.{}", container.extension()));
                let film = staging.0.join(format!("film.{}", container.extension()));
                join(&video, &sound, &film, container)?;
                move_new(&film, &out)?;
                Ok(out)
            }
            Target::Folder(out) => {
                if !exists(&out)? {
                    fs::rename(&staging.0, &out).map_err(|error| at(&out, error))?;
                    return Ok(out);
                }
                for entry in fs::read_dir(&staging.0).map_err(|error| at(&staging.0, error))? {
                    let entry = entry.map_err(|error| at(&staging.0, error))?;
                    move_new(&entry.path(), &out.join(entry.file_name()))?;
                }
                Ok(out)
            }
        }
    }
}

/// Renames `from` to `to`, which must not exist.
fn move_new(from: &Path, to: &Path) -> Result<(), String> {
    if exists(to)? {
        return Err(format!("{} exists; debug record does not overwrite it", to.display()));
    }
    fs::rename(from, to).map_err(|error| at(to, error))
}

/// Whether `ffmpeg` can be run.
fn has_ffmpeg() -> bool {
    Process::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// What the film shows.
enum Subject {
    Scenario(Live),
    /// A script or action of its own world.
    Play {
        command: Command,
        grant: Vec<String>,
    },
}

/// The film being made: the renderer, the counters and the sound of the current update.
struct Film<'a, 'c> {
    renderer: Capture<'c>,
    sink: &'a mut Sink,
    skip: u64,
    /// `--updates`: how many updates are filmed.
    limit: Option<u64>,
    /// Updates run so far, skipped ones included.
    passed: u64,
    sound: Vec<f32>,
}

impl Film<'_, '_> {
    fn full(&self) -> bool {
        self.limit.is_some_and(|limit| self.sink.pictures >= limit)
    }

    /// Takes the sound of an update and, once `--skip` is behind, its picture.
    fn update(&mut self, session: &mut Session<'_>) -> Result<(), SessionError> {
        if interrupt::requested() {
            return Err(SessionError::new("interrupted; no film was written"));
        }
        session.mix(&mut self.sound);
        self.passed += 1;
        if self.passed <= self.skip || self.full() {
            return Ok(());
        }
        let rgba = self.renderer.film_frame(session, self.sink.size).map_err(SessionError::new)?;
        self.sink.take(rgba, &self.sound).map_err(SessionError::new)?;
        let filmed = self.sink.pictures;
        if filmed.is_multiple_of(PROGRESS_EVERY) {
            let of = self.limit.map_or_else(String::new, |limit| format!(" of {limit}"));
            eprintln!("record: {filmed}{of} updates filmed ({} s)", filmed / u64::from(FRAMES_PER_SECOND));
        }
        Ok(())
    }

    /// Plays the calls of the scenario, filming every update its steps run.
    fn scenario(&mut self, session: &mut Session<'_>, live: &Live) -> Result<(), SessionError> {
        let mut director = live.headless_director();
        while !self.full() {
            let ticks = director.direct(session).map_err(|error| SessionError::new(error.to_string()))?;
            let Some(ticks) = ticks else { break };
            for _ in 0..ticks.get() {
                if self.full() {
                    break;
                }
                session.step_each(1, |session| self.update(session))?;
            }
        }
        Ok(())
    }

    /// Stands her up, then runs the script or action, filmed until she is idle again.
    fn play(&mut self, session: &mut Session<'_>, command: Command, grant: &[String]) -> Result<(), SessionError> {
        apply(session, Command::SetAutonomy(false))?;
        for key in grant {
            apply(session, Command::GrantItem(key.clone()))?;
        }
        apply(
            session,
            Command::ForceAction { action: "stand".to_owned(), params: vec![STAND_UP.to_owned()], timing: Timing::Now },
        )?;
        for _ in 0..MAX_IDLE_UPDATES {
            session.step_each(1, |session| {
                session.mix(&mut self.sound);
                Ok::<_, SessionError>(())
            })?;
            if idle(session) {
                break;
            }
        }
        apply(session, command)?;
        let start = self.passed;
        while !self.full() {
            session.step_each(1, |session| self.update(session))?;
            if self.limit.is_none() && idle(session) {
                break;
            }
            if self.limit.is_none() && self.passed - start >= MAX_IDLE_UPDATES {
                eprintln!("record: she was still busy after {MAX_IDLE_UPDATES} updates; use --updates to film longer");
                break;
            }
        }
        Ok(())
    }

    /// Steps on until `--updates` have been filmed.
    fn run_on(&mut self, session: &mut Session<'_>) -> Result<(), SessionError> {
        while self.limit.is_some() && !self.full() {
            if session.state().paused {
                return Err(SessionError::new("the world is paused, so no more updates can be filmed"));
            }
            session.step_each(1, |session| self.update(session))?;
        }
        Ok(())
    }
}

fn apply(session: &mut Session<'_>, command: Command) -> Result<(), SessionError> {
    session.command(command).map_err(|error| SessionError::new(error.to_string()))
}

fn idle(session: &Session<'_>) -> bool {
    let state = session.state();
    state.action.is_none() && state.queue.is_empty()
}

/// Everything the world thread needs to make the film.
struct Shoot {
    setup: Setup,
    start: StartRequest,
    options: Vec<(String, String)>,
    subject: Subject,
    /// `audio.enabled` and `audio.volume`.
    sound: (bool, u8),
    skip: u64,
    limit: Option<u64>,
}

impl Shoot {
    fn film(self, sink: &mut Sink) -> Result<(), String> {
        let Self { setup, start, options, subject, sound, skip, limit } = self;
        let (content, config, _temp) = engine::prepare(&setup, &start)?;
        let options =
            (!options.is_empty()).then(|| tools::request("config_set", world::options_args(&options))).transpose()?;
        Session::with(&content, &config, |session| {
            #[cfg(feature = "audio")]
            session.open_soundtrack(sound.0, sound.1)?;
            #[cfg(not(feature = "audio"))]
            if sound.0 {
                openosaka_runtime::warning!("tools", "this build has no `audio` feature; the film is silent");
            }
            if let Some(engine::Request::Commands(build)) = options {
                engine::apply(session, build).map_err(SessionError::new)?;
            }
            // Dropped before the world ends: the renderer keys its resources on the session's assets.
            let mut film = Film {
                renderer: Capture::new(&setup),
                sink,
                skip,
                limit,
                passed: 0,
                sound: vec![0.0; SOUND_PER_PICTURE * usize::from(SOUNDTRACK_CHANNELS)],
            };
            match subject {
                Subject::Scenario(live) => film.scenario(session, &live)?,
                Subject::Play { command, grant } => film.play(session, command, &grant)?,
            }
            film.run_on(session)
        })
        .map_err(|error| error.to_string())
    }
}

/// The canvas of the `display.resolution` setting, as the window uses it.
fn canvas_of(window_config: u8) -> CanvasName {
    match window_config {
        0 => CanvasName::Small,
        1 => CanvasName::Medium,
        _ => CanvasName::Big,
    }
}

/// `debug record`.
pub(crate) fn run(settings_args: &SettingsArgs, args: RecordArgs) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(Mode::Window))?;
    let encoder = has_ffmpeg();
    let target = target(&args.out, encoder)?;
    if matches!(target, Target::Video(..)) && (args.size.0 % 2 != 0 || args.size.1 % 2 != 0) {
        return Err(format!("--size {}x{}: a video needs even sides", args.size.0, args.size.1).into());
    }
    let (start, subject) = match &args.scenario {
        Some(path) => {
            let live = Live::load(path, false)?;
            let start = StartRequest {
                seed: live.seed,
                profile: live.profile.clone(),
                canvas: Some(live.canvas),
                start_time: live.start_time,
                date: Some(live.date),
                replay: None,
            };
            (start, Subject::Scenario(live))
        }
        None => {
            let canvas = args
                .canvas
                .map_or_else(|| canvas_of(settings.resolution.unwrap_or(DEFAULT_WINDOW_CONFIG)), world::canvas_name);
            let start = StartRequest {
                seed: args.seed,
                profile: None,
                canvas: Some(canvas),
                start_time: None,
                date: None,
                replay: None,
            };
            let timing = Timing::Now;
            let command = match (args.script, args.action) {
                (Some(script), _) => Command::ForceScript { script, timing },
                (None, action) => {
                    Command::ForceAction { action: action.unwrap_or_default(), params: Vec::new(), timing }
                }
            };
            (start, Subject::Play { command, grant: args.grant })
        }
    };
    if !encoder && matches!(target, Target::Folder(_)) && args.out.as_path() != target.path() {
        openosaka_runtime::warning!(
            "tools",
            "ffmpeg is not on PATH; writing frames and {SOUND_FILE} to {} instead of {}",
            target.path().display(),
            args.out.display()
        );
    }
    let shoot = Shoot {
        setup: Setup::new(&settings, settings_args.config.clone()),
        start,
        options: args.options,
        subject,
        sound: (settings.audio.enabled.unwrap_or(openosaka_config::DEFAULT_AUDIO), settings.audio.volume),
        skip: args.skip,
        limit: args.updates,
    };
    // Before the first file, which an interrupted film removes with the rest.
    interrupt::install()?;
    let mut sink = Sink::create(target, args.size)?;
    // A session needs the stack of the world thread.
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name("openosaka-record".into())
            .stack_size(engine::WORKER_STACK_BYTES)
            .spawn_scoped(scope, || shoot.film(&mut sink))
            .map_err(|error| format!("starting the recording: {error}"))?;
        worker.join().unwrap_or_else(|_| Err("the recording panicked".to_owned()))
    })?;
    let filmed = sink.pictures;
    if filmed == 0 {
        return Err("nothing to film: no update ran after --skip".into());
    }
    let folder = matches!(sink.target, Target::Folder(_));
    let out = sink.publish()?;
    let (width, height) = args.size;
    let what = if folder { format!("{} pictures and {SOUND_FILE}", filmed) } else { "a film".to_owned() };
    eprintln!(
        "record: wrote {what}: {filmed} updates, {:.3} s at {width}x{height}",
        filmed as f64 / f64::from(FRAMES_PER_SECOND)
    );
    println!("{}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use openosaka_testkit::Scratch;

    use super::*;

    #[test]
    fn a_wav_header_says_what_follows_it() {
        let mut wav = Wav::new(Cursor::new(Vec::new())).unwrap();
        wav.write(&[0.5, -0.5]).unwrap();
        wav.write(&[2.0, -2.0]).unwrap();
        let bytes = wav.finish().unwrap().into_inner();
        let u16_at = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((&bytes[0..4], &bytes[8..16], &bytes[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        assert_eq!(u32_at(4) as usize, bytes.len() - 8);
        assert_eq!(
            (u16_at(20), u16_at(22), u32_at(24), u32_at(28), u16_at(32), u16_at(34)),
            (1, 2, 48_000, 192_000, 4, 16)
        );
        assert_eq!(u32_at(40) as usize, bytes.len() - 44);
        let samples: Vec<i16> = bytes[44..].as_chunks::<2>().0.iter().map(|&pair| i16::from_le_bytes(pair)).collect();
        assert_eq!(samples, [16384, -16384, i16::MAX, i16::MIN]);
    }

    #[test]
    fn out_names_a_video_or_a_folder_and_never_overwrites() {
        let scratch = Scratch::new("record-target");
        let taken = scratch.join("taken.mp4");
        fs::write(&taken, b"mine").unwrap();
        let full = scratch.join("full");
        fs::create_dir(&full).unwrap();
        fs::write(full.join(SOUND_FILE), b"mine").unwrap();
        let file = scratch.join("plain");
        fs::write(&file, b"mine").unwrap();
        // A Windows scratch directory is a `\\?\` path: `join` drops a trailing separator there, so the name is appended
        // as text, and `/` is no separator there, so the trailing one is the platform's.
        let dotted = ["v1.0", std::path::MAIN_SEPARATOR_STR].concat();
        let path = |name: &str| {
            let mut path = scratch.join("").into_os_string();
            path.push(name);
            PathBuf::from(path)
        };
        let video = |name: &str, container| Ok(Target::Video(path(name), container));
        let folder = |name: &str| Ok(Target::Folder(path(name)));
        for (name, encoder, expected) in [
            ("a.mp4", true, video("a.mp4", Container::Mp4)),
            ("a.MKV", true, video("a.MKV", Container::Mkv)),
            ("a.webm", true, video("a.webm", Container::Webm)),
            ("a.mp4", false, folder("a")),
            ("frames", true, folder("frames")),
            (&dotted, true, folder(&dotted)),
            ("a.avi", true, Err("unknown film type")),
            ("taken.mp4", true, Err("does not overwrite")),
            ("taken.mp4", false, Err("does not overwrite")),
            ("full", true, Err("does not overwrite")),
            ("plain", true, Err("is not a folder")),
        ] {
            let found = target(&path(name), encoder);
            match expected {
                Ok(expected) => assert_eq!(found, Ok(expected), "{name}"),
                Err(needle) => assert!(found.as_ref().is_err_and(|error| error.contains(needle)), "{name}: {found:?}"),
            }
        }
    }
}
