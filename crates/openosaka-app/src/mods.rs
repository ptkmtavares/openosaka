//! Installed-mod management through `openosaka-import::modpack`.
//! Reports are printed in English; an error exits with status 1 (see `main`).

use std::{error::Error, path::Path};

use openosaka_config::cli::SettingsArgs;
use openosaka_import::modpack::{self, BuildReport, ListReport, ModState, RelativeOrder};
use openosaka_rules::stage::Operation;

use crate::cli::{ModCommand, ModProfileCommand, ModTemplate};

fn print_targets(content: &Path, mods: &Path, prefix: Option<&str>, model: Option<&str>) -> Result<(), Box<dyn Error>> {
    let store = openosaka_content::ContentStore::open_with_mods(content, mods)?;
    for warning in store.warnings() {
        openosaka_runtime::warning!("mods", "{warning}");
    }
    if let Some(name) = model {
        let asset = store.load_model(name)?;
        println!("Model: {}", asset.name);
        println!("Materials:");
        for material in &asset.materials {
            println!("  {}", material.name);
        }
        println!("Transforms:");
        for transform in &asset.transforms {
            println!("  {}", transform.name);
        }
    } else {
        let mut resources = Vec::new();
        for category in ["models/", "anims/", "textures/", "ui/", "sounds/"] {
            resources.extend(store.list_prefix(category));
        }
        resources.sort_unstable();
        let prefix = prefix.unwrap_or("").as_bytes();
        let mut found = false;
        for logical in resources {
            if !logical.as_bytes().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)) {
                continue;
            }
            found = true;
            let provider =
                if logical.starts_with("models/") { store.model_origin(logical) } else { store.origin(logical) };
            if let Some(provider) = provider {
                print!("{logical} ({provider})");
                if let Some(member) = logical.strip_prefix("sounds/") {
                    for (alias, cue_member) in openosaka_content::CUES {
                        if cue_member == member {
                            print!(" [cue: {alias}]");
                        }
                    }
                    if member == openosaka_content::MUSIC_MEMBER {
                        print!(" [ending music]");
                    }
                }
                println!();
            }
        }
        if !found {
            println!("No matching resources");
        }
    }
    Ok(())
}

fn print_build(report: &BuildReport) {
    println!("mod `{}`: {} resource(s) converted", report.id, report.resources.len());
    for logical in &report.resources {
        println!("  {logical}");
    }
}

fn print_list(report: &ListReport) {
    if report.mods.is_empty() {
        println!("No mods installed");
    } else {
        println!("Mods (load order; last wins):");
    }
    for entry in &report.mods {
        let place = entry.position.map_or_else(|| "-".to_owned(), |position| position.to_string());
        let label = match (&entry.name, &entry.version) {
            (Some(name), Some(version)) => format!(" \"{name}\" {version}"),
            _ => String::new(),
        };
        let state = match &entry.state {
            ModState::Ok => "ok".to_owned(),
            ModState::Disabled => "disabled".to_owned(),
            ModState::Stale => format!("stale: run `openosaka mod build {}`", entry.id),
            ModState::Ignored(reason) => format!("ignored: {reason}"),
        };
        let replaced = entry.resources.iter().filter(|resource| resource.replaces_base).count();
        println!("  {place}. {}{label} [{state}]", entry.id);
        println!("     {} resource(s), {replaced} replace base content", entry.resources.len());
        for resource in &entry.resources {
            let note = if resource.replaces_base { " (replaces base)" } else { "" };
            println!("       {}{note}", resource.logical);
        }
        if !entry.rule_changes.is_empty() {
            println!("     {} rule change(s)", entry.rule_changes.len());
            for touch in &entry.rule_changes {
                let sign = match touch.operation {
                    Operation::Add => '+',
                    Operation::Modify => '~',
                    Operation::Remove => '-',
                };
                println!("       {sign} {} `{}`", touch.kind, touch.name);
            }
        }
    }
    if !report.conflicts.is_empty() {
        println!("Conflicts (the last mod in the list wins):");
        for conflict in &report.conflicts {
            let winner = conflict.mods.last().map_or("", String::as_str);
            println!("  {}: {} (winner: {winner})", conflict.resource, conflict.mods.join(", "));
        }
    }
}

pub(crate) fn run(settings_args: &SettingsArgs, command: ModCommand) -> Result<(), Box<dyn Error>> {
    let operation = match &command {
        ModCommand::Add { .. } => "add",
        ModCommand::Build { check: Some(_), .. } => "check",
        ModCommand::Build { .. } => "build",
        ModCommand::Update { .. } => "update",
        ModCommand::Profile { command: ModProfileCommand::Apply { .. } } => "apply_profile",
        _ => "other",
    };
    let span = tracing::info_span!(target: "openosaka::mods", "mods", operation);
    span.in_scope(|| {
        let result = run_inner(settings_args, command);
        if operation != "other" {
            match &result {
                Ok(()) => tracing::debug!(
                    target: "openosaka::mods", event = "mods.result", operation, outcome = "success",
                    "Mod operation completed"
                ),
                Err(error) => tracing::debug!(
                    target: "openosaka::mods", event = "mods.result", operation, outcome = "failure",
                    detail = %error, "Mod operation failed"
                ),
            }
        }
        result
    })
}

fn run_inner(settings_args: &SettingsArgs, command: ModCommand) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(None)?;
    let content = std::path::absolute(settings.content_path())?;
    let mods = std::path::absolute(settings.mods_dir())?;
    println!("Content: {}", content.join("base").display());
    let enabling = matches!(&command, ModCommand::Enable { .. });
    println!("mods:     {}", mods.display());
    match command {
        ModCommand::Add { path: source } => {
            let report = modpack::add(&content, &mods, &source)?;
            println!(
                "mod `{}` (\"{}\" {}) installed in {}",
                report.manifest.id,
                report.manifest.name,
                report.manifest.version,
                report.installed.display()
            );
            println!(
                "order.txt: {}",
                if report.order_added {
                    "id appended at the end (last wins)"
                } else {
                    "id is already listed; position unchanged"
                }
            );
            print_build(&report.build);
            for warning in &report.build.warnings {
                openosaka_runtime::warning!("mods", "{warning}");
            }
            println!("Changes take effect the next time OpenOsaka starts.");
        }
        ModCommand::Build { id: _, check: Some(source), pack } => {
            let report = modpack::check(&content, &mods, &source, pack.as_deref())?;
            print_build(&report);
            for warning in &report.warnings {
                openosaka_runtime::warning!("mods", "{warning}");
            }
            println!("Checked {}; not installed", report.id);
            if let Some(path) = pack {
                println!("Packed {}", path.display());
            }
        }
        ModCommand::Build { id, check: None, pack: _ } => {
            let outcome = modpack::build(&content, &mods, id.as_deref())?;
            tracing::debug!(
                target: "openosaka::mods",
                event = "mods.build",
                built = outcome.reports.len(),
                failed = outcome.failures.len(),
                "Mod build finished"
            );
            if outcome.reports.is_empty() && outcome.failures.is_empty() {
                println!("no mods installed in {}", mods.display());
            }
            for report in &outcome.reports {
                print_build(report);
                for warning in &report.warnings {
                    openosaka_runtime::warning!("mods", "{warning}");
                }
            }
            if !outcome.reports.is_empty() {
                println!("Changes take effect the next time OpenOsaka starts.");
            }
            for warning in &outcome.warnings {
                openosaka_runtime::warning!("mods", "{warning}");
            }
            if !outcome.failures.is_empty() {
                // The mods that passed are already printed; the refused ones are the error (status 1).
                return Err(outcome.failures.join("\n").into());
            }
        }
        ModCommand::Targets { prefix, model } => {
            print_targets(&content, &mods, prefix.as_deref(), model.as_deref())?;
        }
        ModCommand::Export { resource, file } => {
            let exported = modpack::export(&content, &mods, &resource, &file)?;
            println!("{} ({}) written to {}", exported.logical, exported.summary, file.display());
            println!("It derives from the original game: keep it for your own use.");
        }
        ModCommand::Init { id, directory, template } => {
            let name = match template {
                ModTemplate::Material => {
                    modpack::init(&id, &directory)?;
                    "material"
                }
                ModTemplate::Decor => {
                    modpack::init_decor(&id, &directory)?;
                    "decor"
                }
                ModTemplate::SoundEvent => {
                    modpack::init_sound_event(&id, &directory)?;
                    "sound-event"
                }
                ModTemplate::Rules => {
                    modpack::init_rules(&id, &directory)?;
                    "rules"
                }
            };
            println!("Created {name} project in {}", directory.display());
            if matches!(template, ModTemplate::Material) {
                println!("Next: openosaka mod targets --model OSAKA");
            }
            if matches!(template, ModTemplate::Rules) {
                println!("Next: openosaka debug rules types > rules.d.luau, for a Luau language server");
            }
            println!("Next: run openosaka mod build --check with the project directory as its last argument");
            println!("Then: run openosaka mod add with the project directory as its last argument");
        }
        ModCommand::Enable { id } | ModCommand::Disable { id } => {
            let enabled = enabling;
            if modpack::set_enabled(&mods, &id, enabled)? {
                println!("mod `{id}` {}", if enabled { "enabled" } else { "disabled" });
                println!("Changes take effect the next time OpenOsaka starts.");
            } else {
                println!("mod `{id}` is already {}", if enabled { "enabled" } else { "disabled" });
            }
        }
        ModCommand::Move { id, before, after } => {
            let relative = match (before.as_deref(), after.as_deref()) {
                (Some(other), None) => RelativeOrder::Before(other),
                (None, Some(other)) => RelativeOrder::After(other),
                _ => unreachable!("clap requires exactly one ordering flag"),
            };
            if modpack::move_mod(&mods, &id, relative)? {
                println!("mod `{id}` moved");
                println!("Changes take effect the next time OpenOsaka starts.");
            } else {
                println!("mod `{id}` is already in that position");
            }
        }
        ModCommand::Update { path } => {
            let report = modpack::update(&content, &mods, &path)?;
            println!("mod `{}` updated in {}", report.install.manifest.id, report.install.installed.display());
            println!("Previous source: {}", report.previous_source.display());
            print_build(&report.install.build);
            for warning in &report.install.build.warnings {
                openosaka_runtime::warning!("mods", "{warning}");
            }
            println!("Changes take effect the next time OpenOsaka starts.");
        }
        ModCommand::Remove { id } => {
            let report = modpack::remove(&mods, &id)?;
            println!("mod `{}` removed", report.id);
            println!("Previous source: {}", report.previous_source.display());
            println!("Changes take effect the next time OpenOsaka starts.");
        }
        ModCommand::Profile { command } => match command {
            ModProfileCommand::Export { file } => {
                modpack::export_profile(&content, &mods, &file)?;
                println!("Exported profile to {}", file.display());
            }
            ModProfileCommand::Apply { file } => {
                let changed = modpack::apply_profile(&content, &mods, &file)?;
                tracing::debug!(target: "openosaka::mods", event = "mods.profile_applied", changed, "Mod profile processed");
                if changed {
                    println!("Applied profile {}", file.display());
                    println!("Changes take effect the next time OpenOsaka starts.");
                } else {
                    println!("Profile {} is already applied", file.display());
                }
            }
        },
        ModCommand::List => {
            let report = modpack::list(&content, &mods)?;
            print_list(&report);
            for warning in &report.warnings {
                openosaka_runtime::warning!("mods", "{warning}");
            }
        }
    }
    Ok(())
}
