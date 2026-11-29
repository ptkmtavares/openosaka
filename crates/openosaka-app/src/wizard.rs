//! The guided setup: native dialogs choose the original game (its folder or a `.zip`), ask whether to bring over its
//! save and settings, and import it, for people who do not use a terminal. The dialogs and the import are behind
//! [`Prompts`] and a closure, so the tests drive the whole conversation with a script.

use std::error::Error;
#[cfg(not(windows))]
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use openosaka_config::cli::SettingsArgs;
use openosaka_desktop::dialogs::{Answer, Dialogs, Level};
use openosaka_import::{GameSource, ImportError};

use crate::cli::ImportArgs;
use crate::import::{self, Carry};

/// The title of every box of the setup.
const TITLE: &str = "OpenOsaka setup";
const WELCOME: &str = "OpenOsaka plays from your own copy of the original game, Ayumu Kasuga's Mail Order Life. \
The copy is only read, never changed: OpenOsaka makes a converted copy of its own.\n\n\
Is your copy of the game a folder on this computer?\n\n\
Yes: choose the folder\nNo: choose a .zip file\nCancel: leave the setup";
const PICK_FOLDER: &str = "Select the folder of the original game (the one that holds tsu_han.exe)";
const PICK_ZIP: &str = "Select the .zip file of the original game";
const IMPORTING: &str = "OpenOsaka will now convert the game. This takes a minute or two, and nothing is shown while it \
works: a message tells you when it is done.\n\nPress OK to start.";
const DONE: &str = "The original game was imported. OpenOsaka is ready.";
const FAILED_TITLE: &str = "OpenOsaka setup failed";

/// What the setup shows and asks: the desktop's dialogs, or a script in the tests.
pub(crate) trait Prompts {
    /// Whether [`Prompts::ask`] and [`Prompts::inform`] show anything.
    fn has_message_boxes(&self) -> bool;
    /// A question with Yes, No and Cancel.
    fn ask(&mut self, title: &str, text: &str) -> Answer;
    /// A message with one button.
    fn inform(&mut self, level: Level, title: &str, text: &str);
    /// The folder the user picks; `None` when the dialog is cancelled.
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
    /// The `.zip` the user picks; `None` when the dialog is cancelled.
    fn pick_zip(&mut self, title: &str) -> Option<PathBuf>;
}

impl Prompts for Dialogs {
    fn has_message_boxes(&self) -> bool {
        Dialogs::has_message_boxes(self)
    }

    fn ask(&mut self, title: &str, text: &str) -> Answer {
        Dialogs::ask(self, title, text)
    }

    fn inform(&mut self, level: Level, title: &str, text: &str) {
        Dialogs::inform(self, level, title, text);
    }

    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        Dialogs::pick_folder(self, title)
    }

    fn pick_zip(&mut self, title: &str) -> Option<PathBuf> {
        Dialogs::pick_zip(self, title)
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
/// game the user already chose (dropped on the icon): the questions about where it is are skipped.
pub(crate) fn guided(settings_args: &SettingsArgs, first: Option<PathBuf>) -> Option<Outcome> {
    let mut dialogs = Dialogs::detect()?;
    Some(run(&mut dialogs, first, |game, carry| {
        let args = ImportArgs { game: Some(game.to_path_buf()), ..ImportArgs::default() };
        import::run_carrying(&args, settings_args, carry).map(drop)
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
        (true, true) => "a saved game and its settings",
        (true, false) => "a saved game",
        _ => "its settings",
    };
    format!(
        "The original game also has {what}. Import them into OpenOsaka?\n\n\
         Yes: import them\nNo: start from scratch\nCancel: leave the setup"
    )
}

/// The conversation: where the game is (`first` when the user already chose it), whether to bring over its save and
/// settings, the import, and the result. Without message boxes (a Linux desktop without `zenity`) only the folder
/// dialog is used: the game is a folder, a wrong choice is told in the dialog's title, and the save and settings come
/// over as with `openosaka import`.
pub(crate) fn run<P: Prompts>(
    prompts: &mut P,
    first: Option<PathBuf>,
    mut import: impl FnMut(&Path, Carry) -> Result<(), Box<dyn Error>>,
) -> Outcome {
    let boxes = prompts.has_message_boxes();
    let mut chosen = first;
    let zip = if boxes && chosen.is_none() {
        match prompts.ask(TITLE, WELCOME) {
            Answer::Yes => false,
            Answer::No => true,
            Answer::Cancel => return Outcome::Cancelled,
        }
    } else {
        false
    };
    let mut problem: Option<String> = None;
    let (game, source) = loop {
        let picked = match chosen.take() {
            Some(path) => Some(path),
            None => {
                let base = if zip { PICK_ZIP } else { PICK_FOLDER };
                let title = match &problem {
                    Some(problem) if !boxes => format!("{problem} {base}"),
                    _ => base.to_owned(),
                };
                if zip { prompts.pick_zip(&title) } else { prompts.pick_folder(&title) }
            }
        };
        let Some(path) = picked else { return Outcome::Cancelled };
        match GameSource::open(&path) {
            Ok(source) => break (path, source),
            Err(error) => {
                let text = match error {
                    ImportError::NotTheGame(_) => {
                        format!("{} is not the original game: tsu_han.exe is not in it.", path.display())
                    }
                    other => other.to_string(),
                };
                prompts.inform(Level::Error, TITLE, &text);
                problem = Some(text);
            }
        }
    };
    // One that is there but cannot be read still gets the question: "No" skips it (the import fails on an unreadable
    // file it was told to bring over).
    let (save, settings) = (source.contains("tsu_han.dat"), source.contains("tsu_han.cfg"));
    let carry = if boxes && (save || settings) {
        match prompts.ask(TITLE, &extras_text(save, settings)) {
            Answer::Yes => Carry::ALL,
            Answer::No => Carry { save: false, settings: false },
            Answer::Cancel => return Outcome::Cancelled,
        }
    } else {
        Carry::ALL
    };
    prompts.inform(Level::Info, TITLE, IMPORTING);
    match import(&game, carry) {
        Ok(()) => {
            prompts.inform(Level::Info, TITLE, DONE);
            Outcome::Imported
        }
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

    /// A scripted desktop: the answers and picks it will give, and what it was shown.
    #[derive(Default)]
    struct Script {
        boxes: bool,
        answers: VecDeque<Answer>,
        folders: VecDeque<Option<PathBuf>>,
        zips: VecDeque<Option<PathBuf>>,
        questions: Vec<String>,
        messages: Vec<(Level, String)>,
        picker_titles: Vec<String>,
    }

    impl Prompts for Script {
        fn has_message_boxes(&self) -> bool {
            self.boxes
        }

        fn ask(&mut self, _: &str, text: &str) -> Answer {
            self.questions.push(text.to_owned());
            self.answers.pop_front().unwrap_or(Answer::Cancel)
        }

        fn inform(&mut self, level: Level, _: &str, text: &str) {
            self.messages.push((level, text.to_owned()));
        }

        fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
            self.picker_titles.push(title.to_owned());
            self.folders.pop_front().flatten()
        }

        fn pick_zip(&mut self, title: &str) -> Option<PathBuf> {
            self.picker_titles.push(title.to_owned());
            self.zips.pop_front().flatten()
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
    fn converse(script: Script, fail_import: bool) -> (Outcome, Vec<(PathBuf, bool, bool)>, Script) {
        converse_from(script, None, fail_import)
    }

    /// [`converse`] for a game the user already chose.
    fn converse_from(
        script: Script,
        first: Option<PathBuf>,
        fail_import: bool,
    ) -> (Outcome, Vec<(PathBuf, bool, bool)>, Script) {
        let mut script = script;
        let mut imports = Vec::new();
        let outcome = run(&mut script, first, |path, carry| {
            imports.push((path.to_path_buf(), carry.save, carry.settings));
            if fail_import { Err("disk full".into()) } else { Ok(()) }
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
        // (game, answers: kind then extras, expected carry)
        let cases = [
            (&with_extras, vec![Answer::Yes, Answer::Yes], (true, true)),
            (&with_extras, vec![Answer::Yes, Answer::No], (false, false)),
            // Nothing to bring over: no second question.
            (&bare, vec![Answer::Yes], (true, true)),
        ];
        for (game, answers, carry) in cases {
            let script = Script {
                boxes: true,
                answers: answers.clone().into(),
                folders: [Some(game.clone())].into(),
                ..Script::default()
            };
            let (outcome, imports, script) = converse(script, false);
            assert_eq!(outcome, Outcome::Imported, "{answers:?}");
            assert_eq!(imports, vec![(game.clone(), carry.0, carry.1)], "{answers:?}");
            assert_eq!(errors(&script), 0, "{answers:?}");
            assert_eq!(script.questions.len(), answers.len(), "{answers:?}: one question per answer");
        }
    }

    #[test]
    fn a_zip_is_picked_with_the_zip_dialog() {
        let zip = PathBuf::from("original.zip");
        // The path is only opened to see it holds the game: a missing file is told and asked again, then cancelled.
        let script =
            Script { boxes: true, answers: [Answer::No].into(), zips: [Some(zip), None].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, false);
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(imports.is_empty());
        assert_eq!(errors(&script), 1, "the zip that cannot be opened is told");
        assert!(script.picker_titles.iter().all(|title| title.contains(".zip")), "{:?}", script.picker_titles);
    }

    #[test]
    fn a_folder_that_is_not_the_game_is_told_and_asked_again() {
        let scratch = Scratch::new("wizard-wrong");
        std::fs::create_dir_all(scratch.join("empty")).unwrap();
        let right = game(&scratch, "right", false);
        for boxes in [true, false] {
            let script = Script {
                boxes,
                answers: [Answer::Yes].into(),
                folders: [Some(scratch.join("empty")), Some(right.clone())].into(),
                ..Script::default()
            };
            let (outcome, imports, script) = converse(script, false);
            assert_eq!(outcome, Outcome::Imported, "boxes {boxes}");
            assert_eq!(imports.len(), 1, "boxes {boxes}");
            assert_eq!(script.picker_titles.len(), 2, "boxes {boxes}");
            // Without message boxes the reason is in the title of the next dialog; with them it is a message.
            assert_eq!(script.picker_titles[1].contains("tsu_han.exe is not in it"), !boxes, "boxes {boxes}");
        }
    }

    #[test]
    fn leaving_the_setup_imports_nothing() {
        let scratch = Scratch::new("wizard-cancel");
        let with_extras = game(&scratch, "with", true);
        let cases = [
            // (boxes, answers, folders)
            (true, vec![Answer::Cancel], vec![]),
            (true, vec![Answer::Yes], vec![None]),
            (true, vec![Answer::Yes, Answer::Cancel], vec![Some(with_extras.clone())]),
            (false, vec![], vec![None]),
        ];
        for (boxes, answers, folders) in cases {
            let script =
                Script { boxes, answers: answers.clone().into(), folders: folders.into(), ..Script::default() };
            let (outcome, imports, _) = converse(script, false);
            assert_eq!(outcome, Outcome::Cancelled, "boxes {boxes}, {answers:?}");
            assert!(imports.is_empty(), "boxes {boxes}, {answers:?}");
        }
    }

    #[test]
    fn without_message_boxes_the_save_and_settings_come_over_as_on_the_command_line() {
        let scratch = Scratch::new("wizard-no-boxes");
        let with_extras = game(&scratch, "with", true);
        let script = Script { folders: [Some(with_extras.clone())].into(), ..Script::default() };
        let (outcome, imports, script) = converse(script, false);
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
        let script = Script {
            boxes: true,
            answers: [Answer::Yes, Answer::No].into(),
            folders: [Some(game.clone())].into(),
            ..Script::default()
        };
        let (outcome, imports, script) = converse(script, false);
        assert_eq!(outcome, Outcome::Imported);
        assert_eq!(imports, vec![(game, false, false)], "answering No skips what cannot be read");
        assert_eq!(script.questions.len(), 2);
    }

    #[test]
    fn a_failed_import_is_told_once_and_returned_as_told() {
        let scratch = Scratch::new("wizard-fail");
        let script = Script {
            boxes: true,
            answers: [Answer::Yes].into(),
            folders: [Some(game(&scratch, "bare", false))].into(),
            ..Script::default()
        };
        let (outcome, imports, script) = converse(script, true);
        assert_eq!(outcome, Outcome::Failed("disk full".to_owned()));
        assert_eq!(imports.len(), 1);
        assert_eq!(errors(&script), 1, "told in one box");
        assert!(script.messages.iter().any(|(level, text)| *level == Level::Error && text.contains("disk full")));
    }

    #[test]
    fn a_game_dropped_on_the_icon_skips_the_questions_about_where_it_is() {
        let scratch = Scratch::new("wizard-drop");
        let with_extras = game(&scratch, "with", true);
        // The only question left is whether to bring the save and settings over; no dialog picks anything.
        let script = Script { boxes: true, answers: [Answer::No].into(), ..Script::default() };
        let (outcome, imports, script) = converse_from(script, Some(with_extras.clone()), false);
        assert_eq!(outcome, Outcome::Imported);
        assert_eq!(imports, vec![(with_extras, false, false)]);
        assert_eq!(script.questions.len(), 1);
        assert!(script.picker_titles.is_empty());
    }
}
