//! `openosaka save list|show|grant|use|create|copy|rename|delete|export|import`: the named saves of the saves directory.
//! The work is `openosaka_runtime::saves`; this module formats what it finds, asks before a deletion and keeps
//! `game.save` (the save that plays) pointing at a save that exists.

use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use openosaka_config::{Change, SaveName, Settings, cli::SettingsArgs};
use openosaka_content::ContentStore;
use openosaka_rules::{Resolution, Ruleset};
use openosaka_runtime::saves::{Condition, OwnedItems, SaveInfo, Saves};
use openosaka_sim::Tables;
use serde_json::{Value as Json, json};

use crate::{AppError, cli::SaveCommand, config_cmd};

/// The key that names the save that plays.
const SAVE_KEY: &str = "game.save";
/// Seconds in a minute, for save age display.
const SECONDS_PER_MINUTE: u64 = 60;
/// Seconds in an hour, for save age display.
const SECONDS_PER_HOUR: u64 = 60 * SECONDS_PER_MINUTE;
/// Seconds in a day, for save age display.
const SECONDS_PER_DAY: u64 = 24 * SECONDS_PER_HOUR;

/// The rules the installed mods put in force, as a game resolves them; `None` without imported content, where only the
/// built-in ones exist.
///
/// # Errors
/// The content folder holds an import that cannot be opened, or its rules do not resolve.
fn configured_rules(settings: &Settings) -> Result<Option<Resolution>, String> {
    let content = settings.content_path();
    if !content.join("base").is_dir() {
        return Ok(None);
    }
    let opened = ContentStore::open_with_mods(&content, &settings.mods_dir())
        .map_err(|error| format!("content at {}: {error}", content.display()))?;
    let resolution = openosaka_rules::resolve(&opened).map_err(|error| error.to_string())?;
    for warning in resolution.content(&opened).warnings() {
        openosaka_runtime::warning!("mods", "{warning}");
    }
    Ok(Some(resolution))
}

/// Runs one `save` subcommand. It reads saves under the rules of the installed mods, like the game. A content folder
/// that cannot be read is a warning and the built-in rules, so the saves stay reachable; only `grant`, which names
/// items of the rules, is refused.
pub(crate) fn run(args: &SettingsArgs, command: SaveCommand) -> Result<(), AppError> {
    let settings = args.load_existing(None)?;
    let dir = settings.saves_dir(None, openosaka_config::host_env, openosaka_config::IS_WINDOWS)?;
    let resolution = match configured_rules(&settings) {
        Err(reason) if !matches!(command, SaveCommand::Grant { .. }) => {
            openosaka_runtime::warning!("mods", "{reason}; saves are read with the built-in rules");
            None
        }
        resolution => resolution?,
    };
    let tables = Tables::of(resolution.as_ref().map_or_else(|| Ruleset::builtin(), Resolution::ruleset));
    let saves = Saves::at(&dir, &tables);
    let playing = &settings.game.save;
    match command {
        SaveCommand::List { json } => list(&saves, playing, json),
        SaveCommand::Show { name, json } => show(&saves, name.as_ref().unwrap_or(playing), playing, json),
        SaveCommand::Grant { name, items, counts, money } => grant(&saves, &name, &items, &counts, money),
        SaveCommand::Use { name } => use_save(args, &saves, &name),
        SaveCommand::Create { name } => create(&saves, &name),
        SaveCommand::Copy { from, to } => copy(&saves, &from, &to),
        SaveCommand::Rename { from, to } => rename(args, &saves, &from, &to),
        SaveCommand::Delete { name, yes } => {
            let file_plays = file_save(args)?;
            delete(&saves, playing, &file_plays, &name, yes)
        }
        SaveCommand::Export { name, file } => export(&saves, &name, &file),
        SaveCommand::Import { file, name } => import(&saves, &file, &name),
    }
}

/// The unit and count that tell how long ago something was: "just now", "5 minutes ago", "2 days ago".
fn ago(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (count, unit) = match seconds {
        0..SECONDS_PER_MINUTE => return "just now".to_owned(),
        SECONDS_PER_MINUTE..SECONDS_PER_HOUR => (seconds / SECONDS_PER_MINUTE, "minute"),
        SECONDS_PER_HOUR..SECONDS_PER_DAY => (seconds / SECONDS_PER_HOUR, "hour"),
        _ => (seconds / SECONDS_PER_DAY, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

/// When a save was last written, in words; `-` when the platform did not say.
fn saved(info: &SaveInfo, now: SystemTime) -> String {
    match info.modified {
        Some(modified) => ago(now.duration_since(modified).unwrap_or_default()),
        None => "-".to_owned(),
    }
}

/// What is wrong with a save, or what to know about it, in one line; empty for a save that is simply ready.
fn note(info: &SaveInfo) -> String {
    // `play --recover-backup` restores the save that plays, so it names this one.
    let restore = || format!("`openosaka --set game.save={} play --recover-backup` restores the backup", info.name);
    let state = match &info.condition {
        Condition::Ready(_) => String::new(),
        Condition::NeedsRecovery => format!("no primary save; {}", restore()),
        Condition::Damaged(reason) => format!("damaged ({reason}); {}", restore()),
        Condition::NewerVersion(version) => format!("written by a newer version of the game (save format {version})"),
        Condition::Unreadable(reason) => format!("unreadable ({reason})"),
    };
    match (info.in_use, state.is_empty()) {
        (true, true) => "in use".to_owned(),
        (true, false) => format!("in use; {state}"),
        (false, _) => state,
    }
}

/// `save list`.
fn list(saves: &Saves, playing: &SaveName, json: bool) -> Result<(), AppError> {
    let infos = saves.list()?;
    if json {
        let all: Vec<Json> = infos.iter().map(|info| info_json(info, playing)).collect();
        println!("{}", serde_json::to_string_pretty(&json!({ "playing": playing.as_str(), "saves": all }))?);
        return Ok(());
    }
    let now = SystemTime::now();
    let plays_exists = infos.iter().any(|info| info.name == *playing);
    if infos.is_empty() {
        println!(
            "no saves yet: the game makes `default` when its first run ends; `openosaka save create NAME` makes another"
        );
    } else {
        let header = ["NAME", "BALANCE", "OWNED", "SAVED", "NOTE"].map(str::to_owned);
        let rows: Vec<[String; 5]> = infos
            .iter()
            .map(|info| {
                let (balance, owned) = match &info.condition {
                    Condition::Ready(progress) => (progress.balance.to_string(), progress.owned.to_string()),
                    _ => ("-".to_owned(), "-".to_owned()),
                };
                [info.name.to_string(), balance, owned, saved(info, now), note(info)]
            })
            .collect();
        let widths: Vec<usize> = (0..4)
            .map(|column| {
                rows.iter()
                    .map(|row| row[column].chars().count())
                    .chain(std::iter::once(header[column].chars().count()))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let print_row = |marker, row: &[String; 5]| {
            let cells: Vec<String> =
                (0..4).map(|column| format!("{:<width$}", row[column], width = widths[column])).collect();
            println!("{marker} {} {}", cells.join("  "), row[4].trim_end());
        };
        print_row(' ', &header);
        for (row, info) in rows.iter().zip(&infos) {
            print_row(if info.name == *playing { '*' } else { ' ' }, row);
        }
    }
    if plays_exists {
        println!("\n* plays; `openosaka save use NAME` changes it");
    } else if playing.as_str() == SaveName::DEFAULT {
        println!("\n`default` plays and does not exist yet: the game makes it when a run ends");
    } else {
        println!(
            "\n`{playing}` plays (game.save) and is not a save: `openosaka save create {playing}` makes it, or `openosaka save use NAME` picks another"
        );
    }
    Ok(())
}

/// One save as JSON.
fn info_json(info: &SaveInfo, playing: &SaveName) -> Json {
    let (state, detail, progress) = match &info.condition {
        Condition::Ready(progress) => ("ready", Json::Null, Some(*progress)),
        Condition::NeedsRecovery => ("needs_recovery", Json::Null, None),
        Condition::Damaged(reason) => ("damaged", json!(reason), None),
        Condition::NewerVersion(version) => ("newer_version", json!(version), None),
        Condition::Unreadable(reason) => ("unreadable", json!(reason), None),
    };
    let unix = info.modified.and_then(|modified| modified.duration_since(UNIX_EPOCH).ok()).map(|age| age.as_secs());
    json!({
        "name": info.name.as_str(),
        "playing": info.name == *playing,
        "folder": info.dir.to_string_lossy(),
        "state": state,
        "detail": detail,
        "balance": progress.map(|progress| progress.balance),
        "owned": progress.map(|progress| progress.owned),
        "items": progress.map(|progress| progress.items),
        "saved_unix": unix,
        "backup": info.backup,
        "in_use": info.in_use,
    })
}

/// `save grant NAME ITEM... [--count NAME=VALUE]... [--money N]`.
fn grant(
    saves: &Saves,
    name: &SaveName,
    items: &[String],
    counts: &[(String, u32)],
    money: Option<u32>,
) -> Result<(), AppError> {
    let dropped = saves.grant(name, items, counts, money)?;
    if dropped.counters > 0 {
        openosaka_runtime::warning!(
            "saves",
            "{} counters of mods that are off do not fit in the save and were left out; the previous file is its \
             backup",
            dropped.counters
        );
    }
    if dropped.items > 0 {
        openosaka_runtime::warning!(
            "saves",
            "{} owned items of mods that are off do not fit in the save and were left out; the previous file is its \
             backup",
            dropped.items
        );
    }
    let mut done = Vec::new();
    if !items.is_empty() {
        done.push(format!("given {}", items.join(", ")));
    }
    for (counter, value) in counts {
        done.push(format!("{counter} set to {value}"));
    }
    if let Some(money) = money {
        done.push(format!("balance set to {money}"));
    }
    println!("save `{name}`: {}", done.join("; "));
    Ok(())
}

/// `save show [NAME]`.
fn show(saves: &Saves, name: &SaveName, playing: &SaveName, json: bool) -> Result<(), AppError> {
    let info = saves.info(name)?;
    let owned = match info.condition {
        Condition::Ready(_) => saves.owned_items(name)?,
        _ => OwnedItems::default(),
    };
    let counters = match info.condition {
        Condition::Ready(_) => saves.counters(name)?,
        _ => Vec::new(),
    };
    if json {
        let mut shown = info_json(&info, playing);
        shown["owned_items"] = json!(owned.items);
        shown["gift_items"] = json!(owned.gifts);
        shown["kept_items"] = json!(owned.kept);
        shown["counters"] = counters
            .iter()
            .map(|counter| json!({ "name": counter.name, "value": counter.value, "applied": counter.applied }))
            .collect();
        println!("{}", serde_json::to_string_pretty(&shown)?);
        return Ok(());
    }
    println!("{}{}", info.name, if info.name == *playing { " (plays)" } else { "" });
    println!("  folder:  {}", info.dir.display());
    match &info.condition {
        Condition::Ready(progress) => {
            println!("  state:   ready");
            println!("  balance: {}", progress.balance);
            println!("  items:   {} owned of {} the save keeps a state for", progress.owned, progress.items);
            println!("  bought:  {}", if owned.items.is_empty() { "-".to_owned() } else { owned.items.join(", ") });
            if !owned.gifts.is_empty() {
                println!("  gifts:   {} (the shop does not sell them)", owned.gifts.join(", "));
            }
            if !owned.kept.is_empty() {
                println!("  kept:    {} (of mods that are not applied)", owned.kept.join(", "));
            }
            for counter in &counters {
                let note = if counter.applied { "" } else { " (of a mod that is not applied)" };
                println!("  counter: {} = {}{note}", counter.name, counter.value);
            }
        }
        _ => println!("  state:   {}", note(&info)),
    }
    println!("  saved:   {}", saved(&info, SystemTime::now()));
    println!("  backup:  {}", if info.backup { "yes" } else { "no" });
    println!("  in use:  {}", if info.in_use { "yes" } else { "no" });
    Ok(())
}

/// Selects the default save by resetting the key, or names another save explicitly.
fn playing_change(name: &SaveName) -> Change<'_> {
    if name.as_str() == SaveName::DEFAULT { Change::Reset(SAVE_KEY) } else { Change::Set(SAVE_KEY, name.as_str()) }
}

/// `save use NAME`: the save that plays from the next start. `default` is the unset state of `game.save`.
fn use_save(args: &SettingsArgs, saves: &Saves, name: &SaveName) -> Result<(), AppError> {
    if name.as_str() != SaveName::DEFAULT {
        saves.info(name)?;
    }
    let path = config_cmd::change_setting(args, playing_change(name))?;
    println!("`{name}` plays from the next start ({SAVE_KEY} in {})", path.display());
    Ok(())
}

/// `save create NAME`.
fn create(saves: &Saves, name: &SaveName) -> Result<(), AppError> {
    saves.create(name)?;
    println!("save `{name}` made from the original's fresh state; `openosaka save use {name}` makes it play");
    Ok(())
}

/// `save copy FROM TO`.
fn copy(saves: &Saves, from: &SaveName, to: &SaveName) -> Result<(), AppError> {
    saves.copy(from, to)?;
    println!("save `{to}` made from `{from}`; the backup is not copied, and `{from}` is unchanged");
    Ok(())
}

/// The persistent selection, without one-run overrides.
fn file_save(args: &SettingsArgs) -> Result<SaveName, AppError> {
    Ok(SettingsArgs { config: args.config.clone(), ..SettingsArgs::default() }.load_existing(None)?.game.save)
}

/// `save rename FROM TO`; the settings file follows when it names `FROM` as the save that plays.
fn rename(args: &SettingsArgs, saves: &Saves, from: &SaveName, to: &SaveName) -> Result<(), AppError> {
    let file_plays = file_save(args)?;
    saves.rename(from, to)?;
    if file_plays == *from {
        let path = config_cmd::change_setting(args, playing_change(to)).map_err(|error| {
            let reason = match error {
                AppError::Other(source) => source.to_string(),
                _ => "settings update failed".to_owned(),
            };
            format!("save `{from}` was renamed to `{to}`, but {SAVE_KEY} could not be updated: {reason}; run `openosaka save use {to}` after fixing the settings error")
        })?;
        println!("{SAVE_KEY} in {} now names `{to}`", path.display());
    }
    println!("save `{from}` is now `{to}`");
    Ok(())
}

/// `save delete NAME`: refused for the save that plays, asked about before anything is deleted.
fn delete(
    saves: &Saves,
    playing: &SaveName,
    file_plays: &SaveName,
    name: &SaveName,
    yes: bool,
) -> Result<(), AppError> {
    let info = saves.info(name)?;
    if name == playing || name == file_plays {
        return Err(
            format!("`{name}` is the save that plays ({SAVE_KEY}); `openosaka save use` another one first").into()
        );
    }
    let what = match &info.condition {
        Condition::Ready(progress) => {
            format!("`{name}` (balance {}, {} items owned)", progress.balance, progress.owned)
        }
        _ => format!("`{name}`"),
    };
    let question = format!("Delete the save {what} and its backup? This cannot be undone.");
    let refusal = || format!("save delete removes {what} for good; pass --yes to confirm");
    if !config_cmd::confirmed(yes, &question, refusal)? {
        println!("Nothing changed.");
        return Ok(());
    }
    saves.delete(name)?;
    println!("save `{name}` deleted");
    Ok(())
}

/// `save export NAME FILE`.
fn export(saves: &Saves, name: &SaveName, file: &Path) -> Result<(), AppError> {
    saves.export(name, file)?;
    println!("save `{name}` written to {}", file.display());
    Ok(())
}

/// `save import FILE NAME`.
fn import(saves: &Saves, file: &Path, name: &SaveName) -> Result<(), AppError> {
    saves.import(file, name)?;
    println!("save `{name}` made from {}; `openosaka save use {name}` makes it play", file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long_ago_is_told_in_the_largest_unit_that_fits() {
        for (seconds, expected) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (119, "1 minute ago"),
            (3_599, "59 minutes ago"),
            (3_600, "1 hour ago"),
            (86_399, "23 hours ago"),
            (86_400, "1 day ago"),
            (3 * 86_400 + 5, "3 days ago"),
        ] {
            assert_eq!(ago(Duration::from_secs(seconds)), expected, "{seconds} seconds");
        }
    }
}
