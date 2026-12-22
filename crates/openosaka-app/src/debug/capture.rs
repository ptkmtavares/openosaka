//! `debug capture`: frames of a seeded run at chosen updates, once per variant of settings, with a manifest and an
//! optional contact sheet.
//!
//! The output folder holds `<variant>/u<update>.png`, `manifest.json` (`[{variant, update, file, pose_digest}]`, and
//! `mods`, those applied and left out, in each entry of a world with mods) and, with `--sheet`, `sheet.png` (a row per
//! variant, a column per update) with `sheet.json` (`{rows, cols, cell, gap, variants, updates}`). The renderer has no
//! font, so the sheet has no labels: `sheet.json` names the rows and columns.
use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::Setup,
    world::{Run, Start, TUNE_PREFIX, load_scenario},
};
use crate::{
    debug_args::{CaptureArgs, Crop, Variant},
    png::Rgba,
};

/// The variant used when `--variant` is not given.
const DEFAULT_VARIANT: &str = "default";

/// Pixels between the cells of the contact sheet (and around them).
const SHEET_GAP: u32 = 4;

/// Bound the sheet's RGBA allocation to the same 512 MiB limit as decoded images.
const MAX_SHEET_BYTES: u64 = 1 << 29;

/// The contact sheet background.
const SHEET_BACKGROUND: [u8; 4] = [32, 32, 32, 255];

/// `debug capture`.
pub(crate) fn run(settings_args: &SettingsArgs, args: CaptureArgs) -> Result<(), Box<dyn Error>> {
    let updates: BTreeSet<u64> = args.at.iter().copied().collect();
    let variants = if args.variant.is_empty() {
        vec![Variant { name: DEFAULT_VARIANT.to_owned(), options: Vec::new() }]
    } else {
        args.variant.clone()
    };
    let mut names = BTreeSet::new();
    if let Some(repeated) = variants.iter().find(|variant| !names.insert(variant.name.to_lowercase())) {
        return Err(format!("the variant `{}` is given twice", repeated.name).into());
    }
    let steps = load_scenario(args.scenario.as_deref(), "debug capture")?;
    check_capture_collisions(&steps, &updates)?;
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    fs::create_dir_all(&args.out).map_err(|error| format!("{}: {error}", args.out.display()))?;

    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    let mut manifest = Vec::new();
    // One row per variant, in the order given: the cells of each row in update order.
    let mut rows: Vec<Vec<Rgba>> = Vec::new();
    for variant in &variants {
        let folder = args.out.join(&variant.name);
        fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        // The run's `--tune`s come before the variant's own options, so a variant can override them.
        let tuning = args.tune.tune.iter().map(|(name, value)| (format!("{TUNE_PREFIX}{name}"), value.clone()));
        let options: Vec<(String, String)> =
            args.world.options.iter().cloned().chain(tuning).chain(variant.options.iter().cloned()).collect();
        let mut run = Run::start(
            &client,
            &Start {
                command: "debug capture",
                seed: args.seed,
                canvas: args.world.canvas,
                options: &options,
                scenario: &steps,
                scenario_out: &folder,
            },
        )
        .map_err(|error| format!("variant `{}`: {error}", variant.name))?;
        let mut row = Vec::new();
        for &update in &updates {
            run.step_to(update).map_err(|error| format!("variant `{}`: {error}", variant.name))?;
            let (png, lighting) = run
                .capture(args.menu.clone(), args.lighting)
                .map_err(|error| format!("variant `{}` at update {update}: {error}", variant.name))?;
            let cell = if args.crop.is_some() || args.sheet {
                let cell = decode(&png)?;
                Some(match args.crop {
                    Some(crop) => crop_cell(&cell, crop)?,
                    None => cell,
                })
            } else {
                None
            };
            let file = format!("{}/u{update}.png", variant.name);
            let path = args.out.join(&file);
            // Without a crop the renderer's own bytes are kept.
            match (&cell, args.crop) {
                (Some(cell), Some(_)) => cell.save(&path)?,
                _ => fs::write(&path, &png).map_err(|error| format!("{}: {error}", path.display()))?,
            }
            let mut entry = json!({
                "variant": variant.name,
                "update": run.updates(),
                "file": file,
                "pose_digest": run.state["pose_digest"],
            });
            if let Some(lighting) = lighting {
                entry["lighting"] = lighting;
            }
            if let Some(mods) = &run.mods {
                entry["mods"] = mods.clone();
            }
            manifest.push(entry);
            if args.sheet
                && let Some(cell) = cell
            {
                row.push(cell);
            }
        }
        if args.sheet {
            rows.push(row);
        }
    }
    drop(client);

    let manifest_path = args.out.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    if args.sheet {
        let names: Vec<&str> = variants.iter().map(|variant| variant.name.as_str()).collect();
        let columns: Vec<u64> = updates.iter().copied().collect();
        write_sheet(&args.out, &rows, &names, &columns)?;
    }
    println!("{}", args.out.display());
    Ok(())
}

/// A PNG as RGBA pixels.
fn decode(png: &[u8]) -> Result<Rgba, String> {
    Rgba::decode(png).map_err(|error| format!("decoding the captured frame: {error}"))
}

/// The part of `cell` inside `crop`; a rectangle that leaves the frame is refused.
fn crop_cell(cell: &Rgba, crop: Crop) -> Result<Rgba, String> {
    cell.crop(crop.x, crop.y, crop.width, crop.height).ok_or_else(|| {
        format!(
            "--crop {},{},{},{} leaves the {}x{} frame",
            crop.x,
            crop.y,
            crop.width,
            crop.height,
            cell.width(),
            cell.height()
        )
    })
}

/// Writes `sheet.png` and `sheet.json` into `out`: `rows[r][c]` is the cell of variant `r` at update `c`.
fn write_sheet(out: &Path, rows: &[Vec<Rgba>], variants: &[&str], updates: &[u64]) -> Result<(), String> {
    let cell = rows
        .iter()
        .flatten()
        .fold((0, 0), |(width, height), image| (width.max(image.width()), height.max(image.height())));
    let (sheet_width, sheet_height) = sheet_size(rows.len(), updates.len(), cell)?;
    let (count_rows, count_columns) = (rows.len(), updates.len());
    let mut sheet = Rgba::filled(sheet_width, sheet_height, SHEET_BACKGROUND);
    for (row, images) in rows.iter().enumerate() {
        for (column, image) in images.iter().enumerate() {
            let x = SHEET_GAP + column as u32 * (cell.0 + SHEET_GAP);
            let y = SHEET_GAP + row as u32 * (cell.1 + SHEET_GAP);
            sheet.paste(image, x, y);
        }
    }
    let path: PathBuf = out.join("sheet.png");
    sheet.save(&path)?;
    let description: Value = json!({
        "rows": count_rows,
        "cols": count_columns,
        "cell": [cell.0, cell.1],
        "gap": SHEET_GAP,
        "variants": variants,
        "updates": updates,
    });
    let path = out.join("sheet.json");
    let text = serde_json::to_string_pretty(&description).map_err(|error| error.to_string())?;
    fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Checks geometry before allocating or computing cell offsets.
fn sheet_size(rows: usize, columns: usize, cell: (u32, u32)) -> Result<(u32, u32), String> {
    let side = |count: usize, size: u32| {
        u32::try_from(count).ok()?.checked_mul(size.checked_add(SHEET_GAP)?)?.checked_add(SHEET_GAP)
    };
    let width = side(columns, cell.0).ok_or("contact sheet dimensions are too large")?;
    let height = side(rows, cell.1).ok_or("contact sheet dimensions are too large")?;
    if u64::from(width) * u64::from(height) > MAX_SHEET_BYTES / 4 {
        return Err("contact sheet exceeds the 512 MiB image limit".into());
    }
    Ok((width, height))
}

/// Scenario saves must not overwrite a capture, or create a directory at its path.
fn check_capture_collisions(steps: &[super::scenario::Step], updates: &BTreeSet<u64>) -> Result<(), String> {
    use std::path::Component;

    for step in steps {
        let Some(save) = &step.save else { continue };
        let Some(Component::Normal(name)) =
            Path::new(save).components().find(|part| !matches!(part, Component::CurDir))
        else {
            continue;
        };
        let name = name.to_string_lossy();
        for update in updates {
            let capture = format!("u{update}.png");
            let conflicts = if name.contains("{i}") {
                // A repetition index is a canonical decimal substring of the capture name.
                (0..capture.len()).any(|start| {
                    (start + 1..=capture.len()).any(|end| {
                        let index = &capture[start..end];
                        index.parse::<u32>().is_ok_and(|i| {
                            i < step.repeat
                                && i.to_string() == index
                                && name.replace("{i}", index).eq_ignore_ascii_case(&capture)
                        })
                    })
                })
            } else {
                name.eq_ignore_ascii_case(&capture)
            };
            if conflicts {
                return Err(format!("line {}: `save` conflicts with capture {capture}", step.line));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_geometry_checks_dimensions_and_allocation() {
        assert_eq!(sheet_size(2, 3, (10, 20)).unwrap(), (46, 52));
        assert!(sheet_size(1, usize::MAX, (1, 1)).is_err());
        assert!(sheet_size(1, 1, (u32::MAX, 1)).is_err());
        assert!(sheet_size(1, 1, (11_578, 11_578)).is_err());
        assert!(sheet_size(1, 1, (11_577, 11_577)).is_ok());
        assert!(sheet_size(1, 1, (16_376, 8_184)).is_ok());
        assert!(sheet_size(1, 1, (16_377, 8_184)).is_err());
    }

    #[test]
    fn scenario_saves_cannot_collide_with_captures() {
        let updates = BTreeSet::from([0, 12, 22]);
        for save in ["u0.png", "./U12.PNG", "u{i}.png", "u{i}{i}.png", "u12.png/child"] {
            let text = format!(r#"{{"tool":"world_state","save":"{save}","repeat":13}}"#);
            let steps = super::super::scenario::parse(&text).unwrap();
            assert!(check_capture_collisions(&steps, &updates).is_err(), "{save}");
        }
        for save in ["u01.png", "u13.png", "sub/u0.png", "u{i}.jpg", "u{i}{i}.png"] {
            let text = format!(r#"{{"tool":"world_state","save":"{save}","repeat":2}}"#);
            let steps = super::super::scenario::parse(&text).unwrap();
            assert!(check_capture_collisions(&steps, &updates).is_ok(), "{save}");
        }
    }
}
