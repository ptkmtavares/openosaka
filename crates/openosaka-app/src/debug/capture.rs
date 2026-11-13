//! `debug capture`: frames of a seeded run at chosen updates, once per variant of settings, with a manifest and an
//! optional contact sheet.
//!
//! The output folder holds `<variant>/u<update>.png`, `manifest.json` (`[{variant, update, file, pose_digest}]`) and,
//! with `--sheet`, `sheet.png` (a row per variant, a column per update) with `sheet.json` (`{rows, cols, cell, gap,
//! variants, updates}`). The renderer has no font, so the sheet has no labels: `sheet.json` names the rows and columns.
use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use image::{ImageFormat, Rgba, RgbaImage, imageops};
use openosaka_config::cli::SettingsArgs;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::Setup,
    world::{Run, Start, load_scenario},
};
use crate::cli::{CaptureArgs, Crop, Variant};

/// The variant used when `--variant` is not given.
const DEFAULT_VARIANT: &str = "default";

/// Pixels between the cells of the contact sheet (and around them).
const SHEET_GAP: u32 = 4;

/// The contact sheet background.
const SHEET_BACKGROUND: Rgba<u8> = Rgba([32, 32, 32, 255]);

/// `debug capture`.
pub(crate) fn run(settings_args: &SettingsArgs, args: CaptureArgs) -> Result<(), Box<dyn Error>> {
    let updates: BTreeSet<u64> = args.at.iter().copied().collect();
    let variants = if args.variant.is_empty() {
        vec![Variant { name: DEFAULT_VARIANT.to_owned(), options: Vec::new() }]
    } else {
        args.variant.clone()
    };
    let mut names = BTreeSet::new();
    if let Some(repeated) = variants.iter().find(|variant| !names.insert(variant.name.as_str())) {
        return Err(format!("the variant `{}` is given twice", repeated.name).into());
    }
    let steps = load_scenario(args.scenario.as_deref(), "debug capture")?;
    let settings = settings_args.load_existing()?;
    openosaka_runtime::warn_compiled_out(&settings);
    fs::create_dir_all(&args.out).map_err(|error| format!("{}: {error}", args.out.display()))?;

    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    let mut manifest = Vec::new();
    // One row per variant, in the order given: the cells of each row in update order.
    let mut rows: Vec<Vec<RgbaImage>> = Vec::new();
    for variant in &variants {
        let folder = args.out.join(&variant.name);
        let options: Vec<(String, String)> = args.world.options.iter().chain(&variant.options).cloned().collect();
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
            let png =
                run.capture().map_err(|error| format!("variant `{}` at update {update}: {error}", variant.name))?;
            let cell = decode(&png)?;
            let cell = match args.crop {
                Some(crop) => crop_cell(&cell, crop)?,
                None => cell,
            };
            let file = format!("{}/u{update}.png", variant.name);
            fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
            let path = args.out.join(&file);
            // Without a crop the renderer's own bytes are kept.
            match args.crop {
                Some(_) => cell
                    .save_with_format(&path, ImageFormat::Png)
                    .map_err(|error| format!("{}: {error}", path.display()))?,
                None => fs::write(&path, &png).map_err(|error| format!("{}: {error}", path.display()))?,
            }
            manifest.push(json!({
                "variant": variant.name,
                "update": run.updates(),
                "file": file,
                "pose_digest": run.state["pose_digest"],
            }));
            row.push(cell);
        }
        rows.push(row);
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
fn decode(png: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory_with_format(png, ImageFormat::Png)
        .map(|image| image.to_rgba8())
        .map_err(|error| format!("decoding the captured frame: {error}"))
}

/// The part of `cell` inside `crop`; a rectangle that leaves the frame is refused.
fn crop_cell(cell: &RgbaImage, crop: Crop) -> Result<RgbaImage, String> {
    let fits = crop.x.checked_add(crop.width).is_some_and(|right| right <= cell.width())
        && crop.y.checked_add(crop.height).is_some_and(|bottom| bottom <= cell.height());
    if !fits {
        return Err(format!(
            "--crop {},{},{},{} leaves the {}x{} frame",
            crop.x,
            crop.y,
            crop.width,
            crop.height,
            cell.width(),
            cell.height()
        ));
    }
    Ok(imageops::crop_imm(cell, crop.x, crop.y, crop.width, crop.height).to_image())
}

/// Writes `sheet.png` and `sheet.json` into `out`: `rows[r][c]` is the cell of variant `r` at update `c`.
fn write_sheet(out: &Path, rows: &[Vec<RgbaImage>], variants: &[&str], updates: &[u64]) -> Result<(), String> {
    let cell = rows
        .iter()
        .flatten()
        .fold((0, 0), |(width, height), image| (width.max(image.width()), height.max(image.height())));
    let (count_rows, count_columns) = (rows.len() as u32, updates.len() as u32);
    let sheet_width = count_columns * (cell.0 + SHEET_GAP) + SHEET_GAP;
    let sheet_height = count_rows * (cell.1 + SHEET_GAP) + SHEET_GAP;
    let mut sheet = RgbaImage::from_pixel(sheet_width, sheet_height, SHEET_BACKGROUND);
    for (row, images) in rows.iter().enumerate() {
        for (column, image) in images.iter().enumerate() {
            let x = SHEET_GAP + column as u32 * (cell.0 + SHEET_GAP);
            let y = SHEET_GAP + row as u32 * (cell.1 + SHEET_GAP);
            imageops::replace(&mut sheet, image, i64::from(x), i64::from(y));
        }
    }
    let path: PathBuf = out.join("sheet.png");
    sheet.save_with_format(&path, ImageFormat::Png).map_err(|error| format!("{}: {error}", path.display()))?;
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
