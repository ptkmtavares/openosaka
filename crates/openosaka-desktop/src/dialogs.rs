//! Native file and message dialogs, for the guided setup that runs before any window exists. On Windows they are the
//! common dialogs; on Linux the file dialogs go through the XDG desktop portal (`zenity` when there is none) and the
//! message boxes through `zenity`. `rfd` does not say why a dialog did not appear, so a missing answer reads as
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

/// The button pressed on a question. Closing the box is [`Answer::Cancel`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The first button.
    Yes,
    /// The second button.
    No,
    /// The third button, or the box closed.
    Cancel,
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

    /// A question with Yes, No and Cancel; [`Answer::Cancel`] without message boxes.
    pub fn ask(&self, title: &str, text: &str) -> Answer {
        if !self.messages {
            return Answer::Cancel;
        }
        match rfd::MessageDialog::new()
            .set_title(title)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show()
        {
            rfd::MessageDialogResult::Yes => Answer::Yes,
            rfd::MessageDialogResult::No => Answer::No,
            _ => Answer::Cancel,
        }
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
