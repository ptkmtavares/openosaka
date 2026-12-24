//! Whether another program plays sound, asked of the Windows audio sessions of every active output device: an active
//! session of another process whose peak meter moves. The sessions send no change that covers the meter, so a thread
//! reads them twice a second. NOT native-verified.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use windows::{
    Win32::{
        Media::Audio::{
            AudioSessionStateActive, DEVICE_STATE_ACTIVE, Endpoints::IAudioMeterInformation, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
        },
        System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
    },
    core::Interface,
};

/// How often the sessions are read.
const POLL: Duration = Duration::from_millis(500);

/// The lowest peak (of `1.0`) that counts as sound: a stream kept open on silence reads zero.
const SILENCE: f32 = 0.0001;

/// Watches for other programs' sound until dropped.
pub(crate) struct AudioWatch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioWatch {
    /// Calls `report` from its own thread with whether another program plays, on each change. `None`, after a warning,
    /// when the thread cannot start.
    pub(crate) fn start(report: impl Fn(bool) + Send + 'static) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::Builder::new().name("openosaka-sound".to_owned()).spawn(move || watch(&stopped, report));
        match thread {
            Ok(thread) => Some(Self { stop, thread: Some(thread) }),
            Err(error) => {
                openosaka_runtime::warning!("startup", "wallpaper.on_audio has no effect: {error}");
                None
            }
        }
    }
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// The sound thread: it owns the COM apartment its interfaces live in.
fn watch(stop: &AtomicBool, report: impl Fn(bool)) {
    // SAFETY: the first COM call of this thread; paired with `CoUninitialize` below when it succeeded.
    let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if initialised.is_err() {
        openosaka_runtime::warning!("startup", "wallpaper.on_audio has no effect: COM refused to start");
        return;
    }
    // SAFETY: COM is initialised on this thread; the class and interface are those of the system's enumerator.
    let enumerator: windows::core::Result<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) };
    match enumerator {
        Ok(enumerator) => {
            let own = std::process::id();
            let mut playing = false;
            while !stop.load(Ordering::Acquire) {
                // A device that goes away while it is read counts as silent until the next poll.
                let now = others_play(&enumerator, own).unwrap_or(false);
                if now != playing {
                    playing = now;
                    report(now);
                }
                thread::park_timeout(POLL);
            }
        }
        Err(error) => openosaka_runtime::warning!("startup", "wallpaper.on_audio has no effect: {error}"),
    }
    // SAFETY: every interface of the apartment was dropped with the match arm above.
    unsafe { CoUninitialize() };
}

/// Whether a session of a process other than `own` is audible on any active output device.
fn others_play(enumerator: &IMMDeviceEnumerator, own: u32) -> windows::core::Result<bool> {
    // SAFETY: plain calls on live interfaces of this thread's apartment; every returned interface is owned here.
    unsafe {
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..devices.GetCount()? {
            let manager: IAudioSessionManager2 = devices.Item(index)?.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for session in 0..sessions.GetCount()? {
                let control = sessions.GetSession(session)?;
                let details: IAudioSessionControl2 = control.cast()?;
                // `S_OK` marks the system sounds; other sessions answer `S_FALSE`.
                if details.IsSystemSoundsSession().0 == 0 || details.GetProcessId()? == own {
                    continue;
                }
                if control.GetState()? == AudioSessionStateActive
                    && control.cast::<IAudioMeterInformation>()?.GetPeakValue()? > SILENCE
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
