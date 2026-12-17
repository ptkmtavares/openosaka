//! The operations the menu queues for the end of the run: they need the saves and the mods directory to be free, so they
//! run after the world has saved and its content is released. Each one is the library call the matching `openosaka save`
//! or `openosaka mod` command makes.

use openosaka_config::{Change, Persistence, Settings};
use openosaka_menu::host::ExitOp;
use openosaka_rules::Ruleset;
use openosaka_runtime::saves::Saves;
use openosaka_sim::Tables;

/// The key that names the save that plays.
const SAVE_KEY: &str = "game.save";

/// What the operations did.
pub(crate) struct Outcome {
    /// One line for each operation that failed.
    pub(crate) failures: Vec<String>,
    /// The name the save that played has now, when it was renamed: a process that starts next must name that save.
    pub(crate) renamed: Option<openosaka_config::SaveName>,
}

/// Runs `ops` in order; a failure does not stop the ones after it.
pub(crate) fn run(ops: &[ExitOp], settings: &Settings, persistence: Option<&Persistence>) -> Outcome {
    let tables = Tables::of(Ruleset::builtin());
    let mut outcome = Outcome { failures: Vec::new(), renamed: None };
    for op in ops {
        if let Err(reason) = one(op, settings, persistence, &tables, &mut outcome.renamed) {
            let line = format!("{}: {reason}", describe(op));
            openosaka_runtime::warning!("window", "{line}");
            outcome.failures.push(line);
        }
    }
    outcome
}

/// What an operation does, for the line that reports its failure.
fn describe(op: &ExitOp) -> String {
    match op {
        ExitOp::RenamePlaying(to) => format!("renaming the playing save to `{to}`"),
        ExitOp::RecoverSave(name) => format!("restoring save `{name}` from its backup"),
        ExitOp::ModAdd(path) => format!("adding the mod {}", path.display()),
        ExitOp::ModUpdate { id, path } => format!("updating mod `{id}` from {}", path.display()),
        ExitOp::ModBuild(id) => format!("building mod `{id}`"),
        ExitOp::ModRemove(id) => format!("removing mod `{id}`"),
    }
}

fn one(
    op: &ExitOp,
    settings: &Settings,
    persistence: Option<&Persistence>,
    tables: &Tables<'_>,
    renamed: &mut Option<openosaka_config::SaveName>,
) -> Result<(), String> {
    match op {
        ExitOp::RenamePlaying(to) => {
            let persistence = persistence.ok_or("this run did not save")?;
            Saves::at(&persistence.saves, tables).rename(&persistence.save, to).map_err(|error| error.to_string())?;
            *renamed = Some(to.clone());
            follow_rename(settings, &persistence.save, to)
        }
        ExitOp::RecoverSave(name) => {
            let persistence = persistence.ok_or("this run did not save")?;
            Saves::at(&persistence.saves, tables).recover(name).map_err(|error| error.to_string())
        }
        ExitOp::ModAdd(_) | ExitOp::ModUpdate { .. } | ExitOp::ModBuild(_) | ExitOp::ModRemove(_) => {
            mod_op(op, settings)
        }
    }
}

/// Points `game.save` at the new name when the settings file names the save that was renamed.
fn follow_rename(
    settings: &Settings,
    from: &openosaka_config::SaveName,
    to: &openosaka_config::SaveName,
) -> Result<(), String> {
    let file = Settings::load(settings.source.as_deref(), None).map_err(|error| error.to_string())?;
    if file.game.save != *from {
        return Ok(());
    }
    let change = if to.as_str() == openosaka_config::SaveName::DEFAULT {
        Change::Reset(SAVE_KEY)
    } else {
        Change::Set(SAVE_KEY, to.as_str())
    };
    let protected = super::simulate::settings_protected(&settings.content_path(), settings);
    settings
        .update(&[change], &protected)
        .map(drop)
        .map_err(|error| format!("save `{from}` was renamed to `{to}`, but {SAVE_KEY} could not be updated: {error}"))
}

#[cfg(feature = "mods")]
fn mod_op(op: &ExitOp, settings: &Settings) -> Result<(), String> {
    use openosaka_import::modpack;

    let content = std::path::absolute(settings.content_path()).map_err(|error| error.to_string())?;
    let mods = std::path::absolute(settings.mods_dir()).map_err(|error| error.to_string())?;
    match op {
        ExitOp::ModAdd(path) => {
            let report = modpack::add(&content, &mods, path).map_err(|error| error.to_string())?;
            report.build.warnings.iter().for_each(|warning| openosaka_runtime::warning!("mods", "{warning}"));
        }
        ExitOp::ModUpdate { id, path } => {
            // The archive decides which mod is replaced; the player chose this one.
            let held = modpack::archive_id(path).map_err(|error| error.to_string())?;
            if held != *id {
                return Err(format!("{} holds the mod `{held}`, not `{id}`; nothing was changed", path.display()));
            }
            let report = modpack::update(&content, &mods, path).map_err(|error| error.to_string())?;
            report.install.build.warnings.iter().for_each(|warning| openosaka_runtime::warning!("mods", "{warning}"));
        }
        ExitOp::ModBuild(id) => {
            let outcome = modpack::build(&content, &mods, Some(id)).map_err(|error| error.to_string())?;
            outcome.warnings.iter().for_each(|warning| openosaka_runtime::warning!("mods", "{warning}"));
            if !outcome.failures.is_empty() {
                return Err(outcome.failures.join("; "));
            }
        }
        ExitOp::ModRemove(id) => {
            modpack::remove(&mods, id).map_err(|error| error.to_string())?;
        }
        ExitOp::RenamePlaying(_) | ExitOp::RecoverSave(_) => {}
    }
    Ok(())
}

#[cfg(not(feature = "mods"))]
fn mod_op(_op: &ExitOp, _settings: &Settings) -> Result<(), String> {
    Err("this build has no mods".to_owned())
}
