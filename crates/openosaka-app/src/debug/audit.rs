//! `debug audit transitions|dress|fit`: the transition, dress and fit audits of `openosaka-runtime` as commands, and the
//! report files `debug audit jumps` writes as they do.
//!
//! Each flag of the command is one field of the audit's options struct, which the audit documents; a flag that is not
//! given leaves the audit's default. The command opens the imported content with its mods the way the game does, runs the
//! audit, writes the report files it returns into `--out` and prints their paths. A failed gate prints one line per
//! failure and ends the command with an error (exit status 1).
use std::{error::Error, fs, path::Path};

use openosaka_config::cli::SettingsArgs;
use openosaka_content::ContentStore;
use openosaka_runtime::debug::{
    AuditOutput, DressAuditOptions, FitAuditOptions, TransitionAuditOptions, dress_audit, fit_audit, transition_audit,
};

use crate::debug_args::{AuditGroupArgs, DressArgs, FitArgs, TransitionsArgs};

/// Sets each named field of `$options` to the flag's value when the flag was given.
macro_rules! given {
    ($options:expr, $args:expr, $($field:ident),+ $(,)?) => {
        $(
            if let Some(value) = &$args.$field {
                $options.$field = value.clone();
            }
        )+
    };
}

/// The imported content the settings name, with the mods of the mods directory applied.
fn open_content(settings_args: &SettingsArgs) -> Result<ContentStore, Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let dir = settings.content_dir()?;
    let mods = settings.mods_dir();
    let store = ContentStore::open_with_mods(&dir, &mods)
        .map_err(|error| format!("content at {} with the mods in {}: {error}", dir.display(), mods.display()))?;
    for warning in store.warnings() {
        openosaka_runtime::warning!("tools", "{warning}");
    }
    Ok(store)
}

/// Writes the files of `output` under `out`, prints their paths, and fails when a gate failed.
pub(super) fn write_output(out: &Path, output: AuditOutput) -> Result<(), Box<dyn Error>> {
    for (name, _) in &output.files {
        if Path::new(name).file_name().is_none_or(|plain| plain != name.as_str()) {
            return Err(format!("the audit named a file with a directory, `{name}`").into());
        }
    }
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    for (name, text) in &output.files {
        let path = out.join(name);
        fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        println!("{}", path.display());
    }
    if output.failures.is_empty() {
        return Ok(());
    }
    for failure in &output.failures {
        eprintln!("audit failure: {failure}");
    }
    Err(format!("{} audit gate(s) failed", output.failures.len()).into())
}

/// The knobs of the forced and natural-sequence groups.
fn apply_group(options: &mut TransitionAuditOptions, group: &AuditGroupArgs) {
    given!(options, group, play_ms, blend, window);
    options.scripts = group.scripts.clone();
}

/// The options a `debug audit transitions` command line asks for.
fn transition_options(args: &TransitionsArgs) -> TransitionAuditOptions {
    let mut options = TransitionAuditOptions::default();
    given!(
        options,
        args,
        modes,
        seeds,
        updates,
        forced,
        forced_stride,
        sequence,
        threshold,
        reduction,
        teleport,
        cloth_limit,
        enforce,
        table
    );
    apply_group(&mut options, &args.group);
    options.floors = args.floors.clone();
    options.threads = args.threads;
    options.plain = args.plain;
    options.loose = args.loose;
    options.dump = args.dump.clone();
    options.dump_frame = args.dump_frame;
    options.dump_bone = args.dump_bone;
    options.explain = args.explain.clone();
    options.list_bones = args.list_bones;
    options.pair = args.pair.clone();
    options
}

/// `debug audit transitions`.
pub(crate) fn transitions(settings_args: &SettingsArgs, args: TransitionsArgs) -> Result<(), Box<dyn Error>> {
    let options = transition_options(&args);
    let content = open_content(settings_args)?;
    write_output(&args.out, transition_audit(&content, &options)?)
}

/// `debug audit fit`: the installed body and, when mods apply, the content without them.
pub(crate) fn fit(settings_args: &SettingsArgs, args: FitArgs) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let installed = open_content(settings_args)?;
    let base = if installed.mods().is_empty() {
        None
    } else {
        let dir = settings.content_dir()?;
        Some(ContentStore::open(&dir).map_err(|error| format!("content at {}: {error}", dir.display()))?)
    };
    let options = FitAuditOptions {
        seed: args.seed,
        mod_options: settings.mod_options.clone(),
        hidden_content: settings.game.hidden_content,
    };
    write_output(&args.out, fit_audit(&installed, base.as_ref(), &options)?)
}

/// `debug audit dress`.
pub(crate) fn dress(settings_args: &SettingsArgs, args: DressArgs) -> Result<(), Box<dyn Error>> {
    let mut options = DressAuditOptions::default();
    given!(options, args, seeds, updates, every, sequence, forced, forced_stride, modes, list);
    if let Some(canvas) = args.canvas {
        options.canvas = super::world::canvas_text(canvas).to_owned();
    }
    apply_group(&mut options.transition, &args.group);
    options.threads = args.threads;
    options.facts = args.facts;
    options.spots = args.spots.clone();
    options.pairs = args.pairs.clone();
    options.dump = args.dump.clone();
    let content = open_content(settings_args)?;
    write_output(&args.out, dress_audit(&content, &options)?)
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;
    use crate::{
        cli::{Cli, Command},
        debug_args::{AuditCommand, DebugCommand},
    };

    fn transitions_args(args: &[&str]) -> TransitionsArgs {
        let cli =
            Cli::try_parse_from(["openosaka", "debug", "audit", "transitions"].into_iter().chain(args.iter().copied()))
                .unwrap();
        match cli.command {
            Some(Command::Debug { command: Some(DebugCommand::Audit(AuditCommand::Transitions(args))) }) => *args,
            other => panic!("not an audit: {other:?}"),
        }
    }

    #[test]
    fn no_flag_but_out_is_the_standard_audit() {
        let options = transition_options(&transitions_args(&["--out", "d"]));
        let standard = TransitionAuditOptions::default();
        assert_eq!(format!("{options:?}"), format!("{standard:?}"));
    }

    #[test]
    fn each_flag_sets_its_option() {
        let options = transition_options(&transitions_args(&[
            "--out",
            "d",
            "--seeds",
            "1",
            "--updates",
            "2000",
            "--forced",
            "0",
            "--sequence",
            "off",
            "--modes",
            "on",
            "--threshold",
            "0",
            "--play-ms",
            "0",
            "--scripts",
            "stand,wash",
            "--plain",
            "--dump",
            "walk,wait:3",
            "--dump-frame",
            "7",
        ]));
        assert_eq!((options.seeds, options.updates, options.forced, options.sequence), (1, 2000, false, false));
        assert_eq!((options.modes.as_str(), options.threshold, options.play_ms), ("on", 0.0, 0.0));
        assert_eq!(options.scripts.as_deref(), Some("stand,wash"));
        assert!(options.plain && !options.loose);
        assert_eq!((options.dump.as_deref(), options.dump_frame), (Some("walk,wait:3"), Some(7)));
    }

    #[test]
    fn a_bad_switch_is_refused_by_the_parser() {
        let parsed = Cli::try_parse_from(["openosaka", "debug", "audit", "transitions", "--out", "d", "--forced", "2"]);
        assert!(parsed.is_err());
    }

    #[test]
    fn an_audit_file_name_with_a_directory_is_refused() {
        let output = AuditOutput { files: vec![("../x".to_string(), String::new())], failures: vec![] };
        let scratch = openosaka_testkit::Scratch::new("audit-name");
        let error = write_output(&scratch.dir(), output).unwrap_err();
        assert!(error.to_string().contains("directory"), "{error}");
    }

    #[test]
    fn failed_gates_are_an_error_after_the_files_are_written() {
        let scratch = openosaka_testkit::Scratch::new("audit-gate");
        let out = scratch.dir();
        let output = AuditOutput {
            files: vec![("a.json".to_string(), "{}".to_string())],
            failures: vec!["natural: 1 transition fails".to_string()],
        };
        let error = write_output(&out, output).unwrap_err();
        assert!(error.to_string().contains("1 audit gate"), "{error}");
        assert_eq!(fs::read_to_string(out.join("a.json")).unwrap(), "{}");
    }
}
