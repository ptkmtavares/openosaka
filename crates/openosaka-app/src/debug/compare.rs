//! `debug compare A B`: what differs between two files, or two folders of captures and traces.
//!
//! Folders pair their files by relative path and name the paths only one side has. A pair is compared by its kind:
//! `.png` pixel by pixel (the differing pixel count, the largest channel delta, the bounding box of the differences and,
//! with `--out`, a difference image), `.jsonl` line by line (the first differing line and the JSON pointers that
//! differ on it), `.json` as one document, anything else byte for byte. The command succeeds when nothing differs.
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use crate::{debug_args::CompareArgs, png::Rgba};

/// How many differing JSON pointers a report names.
const MAX_POINTERS: usize = 20;

/// The colour of a differing pixel in a difference image.
const DIFFERENCE_PIXEL: [u8; 4] = [255, 0, 0, 255];

/// The colour of the gutters between the images of a strip: one no render uses by chance.
const GUTTER_PIXEL: [u8; 4] = [255, 0, 255, 255];

/// The width of a strip's gutters, in pixels of the enlarged strip.
const GUTTER_WIDTH: u32 = 8;

/// The longest side a strip may have, in pixels: a strip of three enlarged regions past it is refused, not written.
const MAX_STRIP_SIDE: u32 = 16_384;

/// `debug compare`.
pub(crate) fn run(args: CompareArgs) -> Result<(), Box<dyn Error>> {
    // Two files are compared whatever their names: they pair under the name of the first.
    let single = (!args.a.is_dir() && !args.b.is_dir()).then(|| PathBuf::from(name_of(&args.a)));
    let (files_a, files_b) = (list(&args.a, single.as_deref())?, list(&args.b, single.as_deref())?);
    let only_a: Vec<String> =
        files_a.keys().filter(|path| !files_b.contains_key(*path)).map(|p| report_path(p)).collect();
    let only_b: Vec<String> =
        files_b.keys().filter(|path| !files_a.contains_key(*path)).map(|p| report_path(p)).collect();
    let mut files = Vec::new();
    for (relative, path_a) in &files_a {
        if let Some(path_b) = files_b.get(relative) {
            files.push(compare_file(relative, path_a, path_b, &args)?);
        }
    }
    let differing = files.iter().filter(|file| file["identical"] == false).count();
    let identical = differing == 0 && only_a.is_empty() && only_b.is_empty();
    if args.json {
        let report = json!({ "identical": identical, "only_a": only_a, "only_b": only_b, "files": files });
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for file in files.iter().filter(|file| file["identical"] == false) {
            println!("{}: {}", file["path"].as_str().unwrap_or_default(), describe(file));
        }
        for path in &only_a {
            println!("{path}: only in {}", args.a.display());
        }
        for path in &only_b {
            println!("{path}: only in {}", args.b.display());
        }
        println!(
            "{} files compared, {differing} differ, {} only in A, {} only in B",
            files.len(),
            only_a.len(),
            only_b.len()
        );
    }
    if identical { Ok(()) } else { Err("the inputs differ".into()) }
}

/// The files of `path` by native relative path: a file is itself under `file_name` (default its own name), a folder is walked.
fn list(path: &Path, file_name: Option<&Path>) -> Result<BTreeMap<PathBuf, PathBuf>, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut files = BTreeMap::new();
    if metadata.is_dir() {
        walk(path, Path::new(""), &mut files)?;
    } else {
        files.insert(file_name.map_or_else(|| PathBuf::from(name_of(path)), Path::to_path_buf), path.to_owned());
    }
    Ok(files)
}

/// The last component of `path` as text.
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn report_path(path: &Path) -> String {
    path.components().map(|component| component.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn walk(folder: &Path, prefix: &Path, files: &mut BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
        let path = entry.path();
        let name = prefix.join(entry.file_name());
        let kind = entry.file_type().map_err(|error| format!("{}: {error}", path.display()))?;
        if kind.is_dir() {
            walk(&path, &name, files)?;
        } else if kind.is_symlink() {
            let target = fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            if target.is_dir() {
                return Err(format!("{}: directory symlinks cannot be compared", path.display()));
            }
            if target.is_file() {
                files.insert(name, path);
            }
        } else if kind.is_file() {
            files.insert(name, path);
        }
    }
    Ok(())
}

/// Compares the pair `relative` of the two inputs, by its kind.
fn compare_file(relative: &Path, a: &Path, b: &Path, args: &CompareArgs) -> Result<Value, String> {
    let read = |path: &Path| fs::read(path).map_err(|error| format!("{}: {error}", path.display()));
    let (bytes_a, bytes_b) = (read(a)?, read(b)?);
    let extension = relative.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    let mut entry = match extension {
        "png" => png(relative, &bytes_a, &bytes_b, args)?,
        "jsonl" => jsonl(&bytes_a, &bytes_b),
        "json" => json_document(&bytes_a, &bytes_b),
        _ => None,
    }
    .unwrap_or_else(|| json!({ "kind": "bytes", "identical": bytes_a == bytes_b }));
    entry["path"] = json!(report_path(relative));
    Ok(entry)
}

/// One line about a differing file for the human output.
fn describe(file: &Value) -> String {
    match file["kind"].as_str() {
        Some("png") => match file.get("size_mismatch") {
            Some(sizes) => format!("sizes differ ({} against {})", sizes["a"], sizes["b"]),
            None => format!(
                "{} pixels differ (largest channel delta {}, bounding box {})",
                file["differing_pixels"], file["max_delta"], file["bbox"]
            ),
        },
        Some("jsonl") => format!(
            "first difference at line {}: {}",
            file["first_difference"]["line"], file["first_difference"]["pointers"]
        ),
        Some("json") => format!("differs at {}", file["pointers"]),
        _ => "bytes differ".to_owned(),
    }
}

/// Compares two PNGs; `None` when either does not decode (the pair is then compared as bytes).
fn png(relative: &Path, bytes_a: &[u8], bytes_b: &[u8], args: &CompareArgs) -> Result<Option<Value>, String> {
    let (Ok(a), Ok(b)) = (Rgba::decode(bytes_a), Rgba::decode(bytes_b)) else {
        return Ok(None);
    };
    if a.dimensions() != b.dimensions() {
        return Ok(Some(json!({
            "kind": "png",
            "identical": false,
            "size_mismatch": { "a": [a.width(), a.height()], "b": [b.width(), b.height()] },
        })));
    }
    let (origin, a, b) = match args.crop {
        Some(crop) => {
            let part = |image: &Rgba| {
                image.crop(crop.x, crop.y, crop.width, crop.height).ok_or_else(|| {
                    format!(
                        "--crop {},{},{},{} leaves the {}x{} image {}",
                        crop.x,
                        crop.y,
                        crop.width,
                        crop.height,
                        image.width(),
                        image.height(),
                        relative.display()
                    )
                })
            };
            ((crop.x, crop.y), part(&a)?, part(&b)?)
        }
        None => ((0, 0), a, b),
    };
    let (mut differing, mut max_delta) = (0_u64, 0_u8);
    // The bounding box of the differing pixels: left, top, right, bottom (inclusive).
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for (x, y, pixel_a) in a.pixels() {
        let pixel_b = b.pixel(x, y);
        let delta = pixel_a.into_iter().zip(pixel_b).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
        max_delta = max_delta.max(delta);
        let differs = delta > args.tolerance;
        if differs {
            differing += 1;
            bounds = Some(bounds.map_or((x, y, x, y), |(left, top, right, bottom)| {
                (left.min(x), top.min(y), right.max(x), bottom.max(y))
            }));
        }
    }
    let mut entry = json!({
        "kind": "png",
        "identical": differing == 0,
        "differing_pixels": differing,
        "max_delta": max_delta,
        "bbox": bounds.map(|(left, top, right, bottom)| json!({
            "x": origin.0 + left, "y": origin.1 + top, "width": right - left + 1, "height": bottom - top + 1,
        })),
    });
    if let Some(out) = args.out.as_ref() {
        let difference = difference_image(&a, &b, args.tolerance);
        if differing > 0 {
            entry["diff_image"] = json!(save_beside(out, relative, "diff.png", &difference)?);
        }
        if args.strip {
            entry["strip_image"] =
                json!(save_beside(out, relative, "strip.png", &strip(&a, &b, &difference, args.zoom)?)?);
        }
    }
    Ok(Some(entry))
}

/// The difference of two images of one size: a differing pixel (a channel off by more than `tolerance`) in
/// [`DIFFERENCE_PIXEL`], the rest as `a` darkened by half.
fn difference_image(a: &Rgba, b: &Rgba, tolerance: u8) -> Rgba {
    let mut difference = Rgba::filled(a.width(), a.height(), [0; 4]);
    for (x, y, pixel_a) in a.pixels() {
        let delta = pixel_a.into_iter().zip(b.pixel(x, y)).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
        let [red, green, blue, _] = pixel_a;
        difference.set_pixel(
            x,
            y,
            if delta > tolerance { DIFFERENCE_PIXEL } else { [red / 2, green / 2, blue / 2, 255] },
        );
    }
    difference
}

/// `a`, `b` and `difference` side by side, each enlarged `zoom` times, with a [`GUTTER_PIXEL`] gutter between them.
fn strip(a: &Rgba, b: &Rgba, difference: &Rgba, zoom: u32) -> Result<Rgba, String> {
    let (region_width, region_height) = a.dimensions();
    let too_big = || {
        format!(
            "a strip of three {region_width}x{region_height} regions at {zoom}x is over {MAX_STRIP_SIDE} pixels \
             wide; use a smaller --crop or --zoom"
        )
    };
    let side = |pixels: u32| pixels.checked_mul(zoom).filter(|side| *side <= MAX_STRIP_SIDE);
    let (width, height) = (side(region_width).ok_or_else(too_big)?, side(region_height).ok_or_else(too_big)?);
    let total = width.checked_mul(3).and_then(|total| total.checked_add(2 * GUTTER_WIDTH));
    let total = total.filter(|total| *total <= MAX_STRIP_SIDE).ok_or_else(too_big)?;
    let mut strip = Rgba::filled(total, height, GUTTER_PIXEL);
    for (index, image) in [a, b, difference].into_iter().enumerate() {
        let enlarged = image.zoomed(zoom).ok_or_else(too_big)?;
        strip.paste(&enlarged, index as u32 * (width + GUTTER_WIDTH), 0);
    }
    Ok(strip)
}

/// Writes `image` to `<out>/<relative>.<suffix>`, creating the folders, and returns the path.
fn save_beside(out: &Path, relative: &Path, suffix: &str, image: &Rgba) -> Result<String, String> {
    let mut name = relative.as_os_str().to_os_string();
    name.push(".");
    name.push(suffix);
    let path = out.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    image.save(&path)?;
    Ok(path.display().to_string())
}

/// Compares two JSON-lines files: the first differing line, with the pointers that differ on it. `None` when the
/// files are not text.
fn jsonl(bytes_a: &[u8], bytes_b: &[u8]) -> Option<Value> {
    let (text_a, text_b) = (std::str::from_utf8(bytes_a).ok()?, std::str::from_utf8(bytes_b).ok()?);
    let (lines_a, lines_b): (Vec<&str>, Vec<&str>) = (text_a.lines().collect(), text_b.lines().collect());
    let mut entry = json!({ "kind": "jsonl", "identical": true, "lines_a": lines_a.len(), "lines_b": lines_b.len() });
    for (index, pair) in lines_a.iter().zip(&lines_b).enumerate() {
        if pair.0 == pair.1 {
            continue;
        }
        let (a, b) = match (serde_json::from_str::<Value>(pair.0), serde_json::from_str::<Value>(pair.1)) {
            (Ok(a), Ok(b)) => (a, b),
            _ => (Value::String((*pair.0).to_owned()), Value::String((*pair.1).to_owned())),
        };
        if a != b {
            let mut pointers = Vec::new();
            differences(&a, &b, "", &mut pointers);
            entry["identical"] = json!(false);
            entry["first_difference"] = json!({ "line": index + 1, "pointers": pointers });
            return Some(entry);
        }
    }
    if lines_a.len() != lines_b.len() {
        let common = lines_a.len().min(lines_b.len());
        entry["identical"] = json!(false);
        entry["first_difference"] = json!({
            "line": common + 1,
            "pointers": [],
            "missing_in": if lines_a.len() < lines_b.len() { "a" } else { "b" },
        });
    }
    Some(entry)
}

/// Compares two JSON documents by their pointers. `None` when either does not parse.
fn json_document(bytes_a: &[u8], bytes_b: &[u8]) -> Option<Value> {
    let (a, b): (Value, Value) = (serde_json::from_slice(bytes_a).ok()?, serde_json::from_slice(bytes_b).ok()?);
    let mut pointers = Vec::new();
    differences(&a, &b, "", &mut pointers);
    Some(json!({ "kind": "json", "identical": a == b, "pointers": pointers }))
}

/// Appends the JSON pointers at which `a` and `b` differ, up to [`MAX_POINTERS`] in all. A value present on one side
/// only, or of another type, is reported at its own pointer.
fn differences(a: &Value, b: &Value, pointer: &str, found: &mut Vec<String>) {
    if found.len() >= MAX_POINTERS {
        return;
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let child = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => differences(a, b, &child, found),
                    _ => push(found, child),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for index in 0..a.len().max(b.len()) {
                let child = format!("{pointer}/{index}");
                match (a.get(index), b.get(index)) {
                    (Some(a), Some(b)) => differences(a, b, &child, found),
                    _ => push(found, child),
                }
            }
        }
        _ if a != b => push(found, pointer.to_owned()),
        _ => {}
    }
}

fn push(found: &mut Vec<String>, pointer: String) {
    if found.len() < MAX_POINTERS {
        found.push(pointer);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{GUTTER_PIXEL, GUTTER_WIDTH, MAX_POINTERS, differences};
    use crate::png::Rgba;

    fn compare_args() -> crate::debug_args::CompareArgs {
        crate::debug_args::CompareArgs {
            a: "a".into(),
            b: "b".into(),
            tolerance: 4,
            out: None,
            crop: None,
            strip: false,
            zoom: 4,
            json: true,
        }
    }

    fn encoded(image: &Rgba) -> Vec<u8> {
        let mut bytes = Vec::new();
        let rgba: Vec<u8> = image.pixels().flat_map(|(_, _, pixel)| pixel).collect();
        crate::png::encode(&mut bytes, image.dimensions(), &rgba).unwrap();
        bytes
    }

    #[test]
    fn a_crop_compares_only_its_rectangle_and_reports_in_whole_image_coordinates() {
        let a = Rgba::filled(8, 8, [10, 10, 10, 255]);
        let mut b = a.clone();
        b.set_pixel(0, 0, [200, 10, 10, 255]);
        b.set_pixel(5, 6, [10, 200, 10, 255]);
        let (a, b) = (encoded(&a), encoded(&b));
        let mut args = compare_args();
        args.crop = Some(crate::debug_args::Crop { x: 4, y: 4, width: 4, height: 4 });
        let inside = super::png(std::path::Path::new("f.png"), &a, &b, &args).unwrap().unwrap();
        assert_eq!(inside["differing_pixels"], 1, "only the pixel inside the crop counts");
        assert_eq!(inside["bbox"], json!({"x": 5, "y": 6, "width": 1, "height": 1}));
        args.crop = Some(crate::debug_args::Crop { x: 2, y: 2, width: 2, height: 2 });
        let outside = super::png(std::path::Path::new("f.png"), &a, &b, &args).unwrap().unwrap();
        assert_eq!(outside["identical"], true);
        args.crop = Some(crate::debug_args::Crop { x: 6, y: 6, width: 4, height: 4 });
        let error = super::png(std::path::Path::new("f.png"), &a, &b, &args).unwrap_err();
        assert!(error.contains("leaves the 8x8 image f.png"), "{error}");
    }

    #[test]
    fn a_strip_puts_both_images_and_their_difference_side_by_side_enlarged() {
        let a = Rgba::filled(2, 1, [10, 20, 30, 255]);
        let mut b = a.clone();
        b.set_pixel(1, 0, [200, 20, 30, 255]);
        let difference = super::difference_image(&a, &b, 0);
        let strip = super::strip(&a, &b, &difference, 3).unwrap();
        let panel = 2 * 3;
        assert_eq!(strip.dimensions(), (3 * panel + 2 * GUTTER_WIDTH, 3));
        assert_eq!(strip.pixel(0, 0), [10, 20, 30, 255], "A, enlarged");
        assert_eq!(strip.pixel(panel, 0), GUTTER_PIXEL, "the gutter follows A");
        let second = panel + GUTTER_WIDTH;
        assert_eq!(strip.pixel(second + 5, 2), [200, 20, 30, 255], "B's second pixel fills the last 3x3 block");
        let third = 2 * second;
        assert_eq!(strip.pixel(third + 3, 1), super::DIFFERENCE_PIXEL, "the differing pixel is marked");
        assert_eq!(strip.pixel(third, 1), [5, 10, 15, 255], "an equal pixel is A darkened by half");
    }

    #[test]
    fn a_strip_too_large_to_write_is_refused_before_it_is_built() {
        let image = Rgba::filled(2000, 1, [0, 0, 0, 255]);
        let Err(error) = super::strip(&image, &image, &image, 16) else { panic!("a strip over the limit was built") };
        assert!(error.contains("smaller --crop or --zoom"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn folder_walk_keeps_non_utf8_names() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let scratch = openosaka_testkit::Scratch::fixture("compare-paths");
        std::fs::write(scratch.join(OsString::from_vec(vec![0xff])), b"a").unwrap();
        std::fs::write(scratch.join(OsString::from_vec(vec![0xfe])), b"b").unwrap();
        let files = super::list(&scratch, None).unwrap();
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn json_lines_compare_values_and_report_missing_lines() {
        let equal = super::jsonl(b"{\"x\":1}\n", b"{ \"x\": 1 }\n").unwrap();
        assert_eq!(equal["identical"], true);
        let changed = super::jsonl(b"{\"x\":1}\n", b"{\"x\":2}\n").unwrap();
        assert_eq!(changed["first_difference"]["pointers"], json!(["/x"]));
        let missing = super::jsonl(b"{}\n", b"{}\n{}\n").unwrap();
        assert_eq!(missing["first_difference"]["line"], 2);
        assert_eq!(missing["first_difference"]["missing_in"], "a");
        assert!(super::jsonl(&[0xff], b"{}").is_none());
    }

    #[test]
    fn png_comparison_respects_tolerance_and_inclusive_bounds() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        crate::png::encode(&mut a, (2, 2), &[0; 16]).unwrap();
        crate::png::encode(&mut b, (2, 2), &[0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 5, 0]).unwrap();
        let mut args = compare_args();
        let compare = |args: &_| super::png(std::path::Path::new("frame.png"), &a, &b, args).unwrap().unwrap();
        let one = compare(&args);
        assert_eq!(one["differing_pixels"], 1);
        assert_eq!(one["bbox"], json!({"x": 1, "y": 1, "width": 1, "height": 1}));
        args.tolerance = 0;
        let two = compare(&args);
        assert_eq!(two["differing_pixels"], 2);
        assert_eq!(two["bbox"], json!({"x": 0, "y": 1, "width": 2, "height": 1}));
    }

    #[test]
    fn pointers_name_the_differing_values_and_stop_at_the_limit() {
        let mut found = Vec::new();
        differences(&json!({ "a": [1, 2], "b/c": 1, "d": 1 }), &json!({ "a": [1, 3], "b/c": 2 }), "", &mut found);
        assert_eq!(found, ["/a/1", "/b~1c", "/d"]);
        let many: Vec<u32> = (0..100).collect();
        let other: Vec<u32> = many.iter().map(|n| n + 1).collect();
        let mut found = Vec::new();
        differences(&json!(many), &json!(other), "", &mut found);
        assert_eq!(found.len(), MAX_POINTERS);
    }
}
