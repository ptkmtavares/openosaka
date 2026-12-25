//! Native file and message dialogs, for the guided setup that runs before any window exists. On Windows they are the
//! common dialogs; on Linux the file dialogs go through the XDG desktop portal (`zenity` when there is none) and the
//! message boxes and the progress bar through `zenity`. `rfd` does not say why a dialog did not appear, so a missing answer reads as
//! "cancelled"; [`Dialogs::detect`] only rules out what can be known beforehand.

use std::path::PathBuf;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// What a message box says about its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Something the user should know.
    Info,
    /// Something went wrong.
    Error,
}

/// The dialogs this desktop session can show.
#[derive(Debug)]
pub struct Dialogs {
    messages: bool,
}

/// Whether a graphical session exists to show a dialog in: always on Windows, a Wayland or X11 display on Linux.
#[cfg(target_os = "linux")]
fn desktop_session() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

#[cfg(windows)]
fn desktop_session() -> bool {
    true
}

#[cfg(not(any(target_os = "linux", windows)))]
fn desktop_session() -> bool {
    false
}

/// Whether message boxes work: the Windows ones always do, the Linux ones need `zenity` (the portal has no message box).
#[cfg(windows)]
fn message_boxes() -> bool {
    true
}

#[cfg(not(windows))]
fn message_boxes() -> bool {
    use std::process::{Command, Stdio};
    Command::new("zenity")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl Dialogs {
    /// The dialogs of this session, or `None` without a graphical session.
    pub fn detect() -> Option<Self> {
        desktop_session().then(|| Self { messages: message_boxes() })
    }

    /// Whether [`Dialogs::ask`] and [`Dialogs::inform`] show anything. Without message boxes only the file dialogs work.
    pub fn has_message_boxes(&self) -> bool {
        self.messages
    }

    /// A question with Yes and No, where Enter answers Yes: whether the answer is Yes. `false` when the box is closed or
    /// without message boxes.
    pub fn ask(&self, title: &str, text: &str) -> bool {
        self.messages
            && rfd::MessageDialog::new()
                .set_title(title)
                .set_description(text)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
    }

    /// A question with OK and Cancel: whether OK was pressed. `false` without message boxes.
    pub fn confirm(&self, title: &str, text: &str) -> bool {
        self.messages
            && rfd::MessageDialog::new()
                .set_title(title)
                .set_description(text)
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok
    }

    /// A message with one button; nothing without message boxes.
    pub fn inform(&self, level: Level, title: &str, text: &str) {
        if !self.messages {
            return;
        }
        let level = match level {
            Level::Info => rfd::MessageLevel::Info,
            Level::Error => rfd::MessageLevel::Error,
        };
        rfd::MessageDialog::new()
            .set_level(level)
            .set_title(title)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }

    /// A window with `text` over an empty progress bar and a Cancel button; `None` without message boxes or when it
    /// cannot be shown.
    pub fn progress(&self, title: &str, text: &str) -> Option<ProgressBox> {
        self.messages.then(|| ProgressBox::open(title, text)).flatten()
    }

    /// The folder the user picks, or `None` when the dialog is cancelled or did not appear.
    pub fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    /// [`Dialogs::pick_folder`] belonging to `parent`: the dialog opens over that window and not behind it.
    pub fn pick_folder_over<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &self,
        parent: &W,
        title: &str,
    ) -> Option<PathBuf> {
        rfd::FileDialog::new().set_parent(parent).set_title(title).pick_folder()
    }

    /// The file the user picks, among those the filter names (its label and extensions) when there is one, or `None`
    /// when the dialog is cancelled or did not appear. The dialog belongs to `parent`.
    pub fn pick_file_over<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &self,
        parent: &W,
        title: &str,
        filter: Option<(&str, &[&str])>,
    ) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new().set_parent(parent).set_title(title);
        match filter {
            Some((name, extensions)) => dialog.add_filter(name, extensions),
            None => dialog,
        }
        .pick_file()
    }

    /// The path the user chooses to write, starting from `suggested` as the file name, or `None` when the dialog is
    /// cancelled or did not appear. The dialog belongs to `parent`.
    pub fn save_file_over<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &self,
        parent: &W,
        title: &str,
        suggested: &str,
    ) -> Option<PathBuf> {
        rfd::FileDialog::new().set_parent(parent).set_title(title).set_file_name(suggested).save_file()
    }
}

/// The window of [`Dialogs::progress`]. Dropping it closes it.
#[cfg(windows)]
#[derive(Debug)]
pub struct ProgressBox {
    dialog: windows::Win32::UI::Shell::IProgressDialog,
    /// Leaves COM after `dialog` is released: fields are dropped in their order.
    _com: Com,
}

/// COM on this thread, left when dropped.
#[cfg(windows)]
#[derive(Debug)]
struct Com;

#[cfg(windows)]
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: pairs with the successful `CoInitializeEx` of `ProgressBox::open` on this thread; the box holds a COM
        // interface, so neither can have moved to another thread.
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

#[cfg(windows)]
impl ProgressBox {
    fn open(title: &str, text: &str) -> Option<Self> {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        };
        use windows::Win32::UI::Shell::{IProgressDialog, PROGDLG_AUTOTIME};
        use windows::core::{GUID, HSTRING};
        /// `CLSID_ProgressDialog` of the Windows SDK's `shlguid.h`.
        const PROGRESS_DIALOG: GUID = GUID::from_u128(0xf8383852_fcd3_11d1_a6b9_006097df5bd4);
        // SAFETY: no pointer is passed; `Com` pairs the call with `CoUninitialize` only when it succeeded.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().ok()?;
        let com = Com;
        // SAFETY: COM is initialized on this thread, and the strings outlive the calls, which copy them.
        let dialog = unsafe {
            let dialog: IProgressDialog = CoCreateInstance(&PROGRESS_DIALOG, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetTitle(&HSTRING::from(title)).ok()?;
            dialog.SetLine(1, &HSTRING::from(text), false, None).ok()?;
            dialog.StartProgressDialog(None, None, PROGDLG_AUTOTIME, None).ok()?;
            dialog
        };
        Some(Self { dialog, _com: com })
    }

    /// Fills the bar up to `done`, from 0 to 1: `false` once the user cancelled.
    pub fn show(&mut self, done: f32) -> bool {
        // SAFETY: `dialog` is a live interface of this thread's apartment, and the calls take no pointers.
        unsafe {
            // A bar that does not move is no reason to stop the work.
            let _ = self.dialog.SetProgress((done * 100.0) as u32, 100);
            !self.dialog.HasUserCancelled().as_bool()
        }
    }
}

#[cfg(windows)]
impl Drop for ProgressBox {
    fn drop(&mut self) {
        // SAFETY: `dialog` is a live interface of this thread's apartment.
        let _ = unsafe { self.dialog.StopProgressDialog() };
    }
}

/// The window of [`Dialogs::progress`]. Dropping it closes it.
#[cfg(not(windows))]
#[derive(Debug)]
pub struct ProgressBox {
    zenity: std::process::Child,
}

#[cfg(not(windows))]
impl ProgressBox {
    fn open(title: &str, text: &str) -> Option<Self> {
        use std::process::{Command, Stdio};
        let zenity = Command::new("zenity")
            .args(["--progress", "--auto-close", "--percentage=0", "--title", title, "--text", text])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self { zenity })
    }

    /// Fills the bar up to `done`, from 0 to 1: `false` once the user cancelled.
    pub fn show(&mut self, done: f32) -> bool {
        use std::io::Write;
        if let Some(input) = &mut self.zenity.stdin {
            // A window that is gone is told by its exit status, not by the closed pipe.
            let _ = writeln!(input, "{}", (done * 100.0) as u32);
        }
        // `zenity` ends with 1 for its Cancel button and for a closed window.
        !matches!(self.zenity.try_wait(), Ok(Some(status)) if status.code() == Some(1))
    }
}

#[cfg(not(windows))]
impl Drop for ProgressBox {
    fn drop(&mut self) {
        // Both fail only when it already ended.
        let _ = self.zenity.kill();
        let _ = self.zenity.wait();
    }
}
