//! `openosaka mod add <folder|zip>`, `mod build [id]`, `mod list`: install, convert and inspect mods
//! (`openosaka-import::modpack`). Reports are printed in English; an error exits with status 1 (see `main`).

use std::error::Error;

use openosaka_config::cli::SettingsArgs;
use openosaka_import::modpack::{self, BuildReport, ListReport, ModState};

use crate::cli::ModCommand;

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
    let settings = settings_args.load_existing(None)?;
    let content = std::path::absolute(settings.content_path())?;
    let mods = std::path::absolute(settings.mods_dir())?;
    println!("Content: {}", content.join("base").display());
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
                eprintln!("warning: {warning}");
            }
        }
        ModCommand::Build { id } => {
            let outcome = modpack::build(&content, &mods, id.as_deref())?;
            if outcome.reports.is_empty() && outcome.failures.is_empty() {
                println!("no mods installed in {}", mods.display());
            }
            for report in &outcome.reports {
                print_build(report);
                for warning in &report.warnings {
                    eprintln!("warning: {warning}");
                }
            }
            for warning in &outcome.warnings {
                eprintln!("warning: {warning}");
            }
            if !outcome.failures.is_empty() {
                // The mods that passed are already printed; the refused ones are the error (status 1).
                return Err(outcome.failures.join("\n").into());
            }
        }
        ModCommand::List => {
            let report = modpack::list(&content, &mods)?;
            print_list(&report);
            for warning in &report.warnings {
                eprintln!("warning: {warning}");
            }
        }
    }
    Ok(())
}
