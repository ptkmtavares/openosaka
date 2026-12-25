//! The guided setup: native dialogs choose the folder of the original game, ask whether to bring over its save and
//! settings, and import it, for people who do not use a terminal. The dialogs and the import are behind [`Prompts`]
//! and a closure, so the tests drive the whole conversation with a script.

use std::error::Error;
#[cfg(not(windows))]
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use openosaka_config::cli::SettingsArgs;
use openosaka_desktop::dialogs::{Dialogs, Level};
use openosaka_import::{GameSource, ImportError};

use crate::cli::ImportArgs;
use crate::import::{self, Bar, Carry};

/// The title of every box of the setup.
const TITLE: &str = "OpenOsaka setup";
const WELCOME: &str = "OpenOsaka needs your copy of the original game. It reads the game and never changes it.\n\nNext, choose the game's folder, the one that has tsu_han.exe.";
const PICK_FOLDER: &str = "Folder of the original game (has tsu_han.exe)";
const IMPORTING: &str = "Converting the original game";
const DONE: &str = "Done. Start OpenOsaka to play.";
const FAILED_TITLE: &str = "OpenOsaka setup failed";

/// What the setup shows and asks: the desktop's dialogs, or a script in the tests.
pub(crate) trait Prompts {
    /// Whether [`Prompts::confirm`], [`Prompts::ask`] and [`Prompts::inform`] show anything.
    fn has_message_boxes(&self) -> bool;
    /// A question with OK and Cancel: whether OK was pressed.
    fn confirm(&mut self, title: &str, text: &str) -> bool;
    /// A question with Yes and No: whether the answer is Yes.
    fn ask(&mut self, title: &str, text: &str) -> bool;
    /// A message with one button.
    fn inform(&mut self, level: Level, title: &str, text: &str);
    /// The folder the user picks; `None` when the dialog is cancelled.
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
}

impl Prompts for &Dialogs {
    fn has_message_boxes(&self) -> bool {
        Dialogs::has_message_boxes(self)
    }

    fn confirm(&mut self, title: &str, text: &str) -> bool {
        Dialogs::confirm(self, title, text)
    }

    fn ask(&mut self, title: &str, text: &str) -> bool {
        Dialogs::ask(self, title, text)
    }

    fn inform(&mut self, level: Level, title: &str, text: &str) {
        Dialogs::inform(self, level, title, text);
    }

    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        Dialogs::pick_folder(self, title)
    }
}

/// How the setup ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The game was imported.
    Imported,
    /// The user left the setup, or a dialog did not appear.
    Cancelled,
    /// The import failed. The setup already showed the reason in a box: the caller must not show it again.
    Failed(String),
}

/// Runs the setup in this desktop session: `None` when there is no graphical session to show dialogs in. `first` is a
/// game the user already chose (dropped on the icon): the questions about where it is are skipped. `starts_game` says
/// that the game starts right after the setup.
pub(crate) fn guided(settings_args: &SettingsArgs, first: Option<PathBuf>, starts_game: bool) -> Option<Outcome> {
    let dialogs = Dialogs::detect()?;
    let open_bar = || match dialogs.progress(TITLE, IMPORTING) {
        Some(mut window) => Some(Box::new(move |done| window.show(done)) as Bar<'static>),
        None => import::terminal_bar(),
    };
    Some(run(&mut &dialogs, first, starts_game, |game, carry| {
        let args = ImportArgs { game: Some(game.to_path_buf()), ..ImportArgs::default() };
        import::run_carrying(&args, settings_args, carry, &open_bar).map(drop)
    }))
}

/// Whether no terminal is there to read what the program prints: a launcher, a double click, a drop on the icon. A run
/// from a terminal reads its standard streams, a script or a test captures them.
#[cfg(not(windows))]
pub(crate) fn nobody_reads_the_terminal() -> bool {
    !std::io::stderr().is_terminal()
}

#[cfg(windows)]
pub(crate) fn nobody_reads_the_terminal() -> bool {
    crate::windows_error::stderr_unavailable() || std::env::var_os("OPENOSAKA_DESKTOP_LAUNCH").is_some()
}

/// Whether `text` was presented in a box rather than left to the standard streams.
pub(crate) fn tell(level: Level, text: &str) -> bool {
    if nobody_reads_the_terminal()
        && let Some(dialogs) = Dialogs::detect()
    {
        dialogs.inform(level, TITLE, text);
        return true;
    }
    false
}

/// What the original game holds besides its content, for the question about bringing it over.
fn extras_text(save: bool, settings: bool) -> String {
    let what = match (save, settings) {
        (true, true) => "a saved game and settings. Bring them over?",
        (true, false) => "a saved game. Bring it over?",
        _ => "settings. Bring them over?",
    };
    format!("Your copy of the original game has {what}")
}

/// The conversation: where the game is (`first` when the user already chose it), whether to bring over its save and
/// settings, the import, which can be cancelled while it runs, and the result (that it is done is told only when no game
/// starts after it). Without message boxes (a Linux desktop without `zenity`) only the folder dialog is used: a wrong choice is told in the dialog's title, and the save and settings come over as with
/// `openosaka import`.
pub(crate) fn run<P: Prompts>(
    prompts: &mut P,
    first: Option<PathBuf>,
    starts_game: bool,
    mut import: impl FnMut(&Path, Carry) -> Result<(), Box<dyn Error>>,
) -> Outcome {
    let boxes = prompts.has_message_boxes();
    if boxes && first.is_none() && !prompts.confirm(TITLE, WELCOME) {
        return Outcome::Cancelled;
    }
    let mut chosen = first;
    let mut problem: Option<String> = None;
    let (game, source) = loop {
        let picked = match chosen.take() {
            Some(path) => Some(path),
            None => {
                let title = match &problem {
                    Some(problem) if !boxes => format!("{problem} {PICK_FOLDER}"),
                    _ => PICK_FOLDER.to_owned(),
                };
                prompts.pick_folder(&title)
            }
        };
        let Some(path) = picked else { return Outcome::Cancelled };
        match GameSource::open(&path) {
            Ok(source) => break (path, source),
            Err(error) => {
                let text = error.to_string();
                prompts.inform(Level::Error, TITLE, &text);
                problem = Some(text);
            }
        }
    };
    // One that is there but cannot be read still gets the question: "No" skips it (the import fails on an unreadable
    // file it was told to bring over).
    let (save, settings) = (source.contains("tsu_han.dat"), source.contains("tsu_han.cfg"));
    let bring = !boxes || !(save || settings) || prompts.ask(TITLE, &extras_text(save, settings));
    let carry = Carry { save: bring, settings: bring };
    match import(&game, carry) {
        Ok(()) => {
            if !starts_game {
                prompts.inform(Level::Info, TITLE, DONE);
            }
            Outcome::Imported
        }
        Err(error) if matches!(error.downcast_ref(), Some(ImportError::Cancelled)) => Outcome::Cancelled,
        Err(error) => {
            let reason = error.to_string();
            prompts.inform(Level::Error, FAILED_TITLE, &reason);
            Outcome::Failed(reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::VecDeque;

    use openosaka_testkit::Scratch;

    /// A scripted desktop: the answers and picks it will give, and what it was shown. A question that has no scripted
    /// answer is confirmed.
    #[derive(Default)]
    struct Script {
        boxes: bool,
        confirms: VecDeque<bool>,
        answers: VecDeque<bool>,
        folders: VecDeque<Option<PathBuf>>,
        questions: Vec<String>,
        messages: Vec<(Level, String)>,
        picker_titles: Vec<String>,
    }

    impl Prompts for Script {
        fn has_message_boxes(&self) -> bool {
            self.boxes
        }

        fn confirm(&mut self, _: &str, text: &str) -> bool {
            self.questions.push(text.to_owned());
            self.confirms.pop_front().unwrap_or(true)
        }

        fn ask(&mut self, _: &str, text: &str) -> bool {
            self.questions.push(text.to_owned());
            self.answers.pop_front().unwrap_or(true)
        }

        fn inform(&mut self, level: Level, _: &str, text: &str) {
            self.messages.push((level, text.to_owned()));
        }

        fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
            self.picker_titles.push(title.to_owned());
            self.folders.pop_front().flatten()
        }
    }

    /// A folder that passes for the original game, with a save and settings when `extras`.
    fn game(scratch: &Scratch, name: &str, extras: bool) -> PathBuf {
        let dir = scratch.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tsu_han.exe"), b"exe").unwrap();
        if extras {
            std::fs::write(dir.join("tsu_han.dat"), b"dat").unwrap();
            std::fs::write(dir.join("tsu_han.cfg"), b"cfg").unwrap();
        }
        dir
    }

    /// Runs the setup and returns how it ended, what the import was asked to do, and the script.
    fn converse(script: Script, import_error: Option<ImportError>) -> (Outcome, Vec<(PathBuf, bool, bool)>, Script) {
        converse_from(script, None, import_error)
    }

    /// [`converse`] for a game the user already chose.
    fn converse_from(
        script: Script,
        first: Option<PathBuf>,
        mut import_error: Option<ImportError>,
    ) -> (Outcome, Vec<(PathBuf, bool, bool)>, Script) {
        let mut script = script;
        let mut imports = Vec::new();
        let outcome = run(&mut script, first, false, |path, carry| {
            imports.push((path.to_path_buf(), carry.save, carry.settings));
            import_error.take().map_or(Ok(()), |error| Err(error.into()))
        });
        (outcome, imports, script)
    }

    fn errors(script: &Script) -> usize {
        script.messages.iter().filter(|(level, _)| *level == Level::Error).count()
    }

    #[test]
    fn the_user_picks_the_game_and_decides_what_comes_over() {
        let scratch = Scratch::new("wizard-happy");
        let with_extras = game(&scratch, "with", true);
        let bare = game(&scratch, "bare", false);
        // (game, answers to the question about the save and settings, expected carry)
        let cases = [
            (&with_extras, vec![true], (true, true)),
            (&with_extras, vec![false], (false, false)),
            // Nothing to bring over: no question about it.
            (&bare, vec![], (true, true)),
        ];
        for (game, answers, carry) in cases {
            let script = Script {
                boxes: true,
                answers: answers.clone().into(),
                folders: [Some(game.clone())].into(),
                ..Script::default()
            };
            let (outcome, imports, script) = converse(script, None);
            assert_eq!(outcome, Outcome::Imported, "{answers:?}");
            assert_eq!(imports, vec![(game.clone(), carry.0, carry.1)], "{answers:?}");
            assert_eq!(errors(&script), 0, "{answers:?}");
            // The welcome, and the question about the save and settings when there is one.
            assert_eq!(script.questions.len(), answers.len() + 1, "{answers:?}");
        }
    }

    #[test]
    fn a_folder_that_is_not_the_game_is_told_and_asked_again() {
        let scratch = Scratch::new("wizard-wrong");
        std::fs::create_dir_all(scratch.join("empty")).unwrap();
        std::fs::write(scratch.join("game.zip"), b"PK").unwrap();
        let right = game(&scratch, "right", false);
        for wrong in ["empty", "game.zip"] {
            for boxes in [true, false] {
                let script = Script {
                    boxes,
                    folders: [Some(scratch.join(wrong)), Some(right.clone())].into(),
                    ..Script::default()
                };
                let (outcome, imports, script) = converse(script, None);
                assert_eq!(outcome, Outcome::Imported, "{wrong}, boxes {boxes}");
                assert_eq!(imports.len(), 1, "{wrong}, boxes {boxes}");
                assert_eq!(script.picker_titles.len(), 2, "{wrong}, boxes {boxes}");
                // Without message boxes the reason is in the title of the next dialog; with them it is a message.
                assert_eq!(script.picker_titles[1].contains("no `tsu_han.exe`"), !boxes, "{wrong}, boxes {boxes}");
            }
        }
    }

    #[test]
    fn leaving_the_setup_imports_nothing() {
        // (boxes, whether the welcome is confirmed)
        for (boxes, confirmed) in [(true, false), (true, true), (false, true)] {
            let script = Script { boxes, confirms: [confirmed].into(), folders: [None].into(), ..Script::default() };
            let (outcome, imports, _) = converse(script, None);
            assert_eq!(outcome, Outcome::Cancelled, "boxes {boxes}, confirmed {confirmed}");
            assert!(imports.is_empty(), "boxes {boxes}, confirmed {confirmed}");
        }
    }

    #[test]
    fn without_message_boxes_the_save_and_settings_come_over_as_on_the_command_line() {
        let scratch = Scratch::new("wizard-no-boxes");
        let with_extras = game(&scratch, "with", true);
        let script = Script { folders: [Some(with_extras.clone())].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, None);
        assert_eq!(outcome, Outcome::Imported);
        assert_eq!(imports, vec![(with_extras, true, true)]);
        assert!(script.questions.is_empty());
    }

    #[test]
    fn a_save_that_cannot_be_read_is_still_asked_about() {
        let scratch = Scratch::new("wizard-unreadable");
        let game = game(&scratch, "game", false);
        // A folder where the save should be: present, but not a file the import can read.
        std::fs::create_dir_all(game.join("tsu_han.dat")).unwrap();
        let script =
            Script { boxes: true, answers: [false].into(), folders: [Some(game.clone())].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, None);
        assert_eq!(outcome, Outcome::Imported);
        assert_eq!(imports, vec![(game, false, false)], "answering No skips what cannot be read");
        assert_eq!(script.questions.len(), 2, "the welcome and the save");
    }

    #[test]
    fn a_failed_import_is_told_once_and_returned_as_told() {
        let scratch = Scratch::new("wizard-fail");
        let script = Script { boxes: true, folders: [Some(game(&scratch, "bare", false))].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, Some(ImportError::Encode("disk full".to_owned())));
        assert_eq!(outcome, Outcome::Failed("encode error: disk full".to_owned()));
        assert_eq!(imports.len(), 1);
        assert_eq!(errors(&script), 1, "told in one box");
        assert!(script.messages.iter().any(|(level, text)| *level == Level::Error && text.contains("disk full")));
    }

    #[test]
    fn cancelling_the_import_leaves_the_setup_without_another_box() {
        let scratch = Scratch::new("wizard-cancel-import");
        let script = Script { boxes: true, folders: [Some(game(&scratch, "bare", false))].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, Some(ImportError::Cancelled));
        assert_eq!(outcome, Outcome::Cancelled);
        assert_eq!(imports.len(), 1);
        assert!(script.messages.is_empty());
    }

    #[test]
    fn the_end_is_told_only_when_no_game_starts_after_it() {
        let scratch = Scratch::new("wizard-done");
        let game = game(&scratch, "bare", false);
        for starts_game in [true, false] {
            let mut script = Script { boxes: true, ..Script::default() };
            let outcome = run(&mut script, Some(game.clone()), starts_game, |_, _| Ok(()));
            assert_eq!(outcome, Outcome::Imported, "starts the game: {starts_game}");
            assert_eq!(script.messages.is_empty(), starts_game, "starts the game: {starts_game}");
        }
    }

    #[test]
    fn a_game_dropped_on_the_icon_skips_the_welcome_and_the_picker() {
        let scratch = Scratch::new("wizard-drop");
        let with_extras = game(&scratch, "with", true);
        // The question left: what to bring over; no dialog picks anything.
        let script = Script { boxes: true, answers: [false].into(), ..Script::default() };
        let (outcome, imports, script) = converse_from(script, Some(with_extras.clone()), None);
        assert_eq!(outcome, Outcome::Imported);
        assert_eq!(imports, vec![(with_extras, false, false)]);
        assert_eq!(script.questions.len(), 1);
        assert!(script.picker_titles.is_empty());
    }
}
