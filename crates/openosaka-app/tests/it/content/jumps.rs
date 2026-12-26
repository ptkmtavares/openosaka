//! `openosaka debug audit jumps` on the imported content: what it finds in the scene of a small mod.
#![cfg(all(feature = "debug", feature = "window", feature = "mods"))]
use std::{error::Error, fs};

use openosaka_import::modpack;
use serde_json::Value;

use crate::support::{Scratch, stderr};

/// She shows face 5 for one update while she stands, and the room goes black for one update later.
const RULES: &str = r#"data:extend {
  { type = "script", name = "flash:once", run = function(a)
    a.emit("face", 500, 5, 20)
    a.emit("stand", "1500t")
    a.emit("fadeColor", 1, 1, 1, 0, 0, 0, 0)
    a.emit("wait", 16)
    a.emit("fadeColor", 0, 0, 0, 1, 1, 1, 0)
    a.emit("stand", "1000t")
  end },
}
"#;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_jumps_audit_finds_a_face_of_one_update_and_a_flash() -> Result<(), Box<dyn Error>> {
    let content = openosaka_testkit::content();
    let scratch = Scratch::new("audit-jumps")?;
    let source = scratch.path().join("flash");
    fs::create_dir_all(source.join("rules"))?;
    fs::write(source.join("mod.toml"), "api = 5\nid = \"flash\"\nname = \"flash\"\nversion = \"1.0.0\"\n")?;
    fs::write(source.join("rules/flash.luau"), RULES)?;
    let mods = scratch.path().join("mods");
    modpack::add(&content, &mods, &source)?;
    let out = scratch.path().join("out");
    let output = scratch
        .command()
        .arg("--content")
        .arg(&content)
        .args(["--set", &format!("paths.mods={}", mods.display())])
        .args(["debug", "audit", "jumps", "--script", "flash:once", "--out"])
        .arg(&out)
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&fs::read(out.join("jumps-audit.json"))?)?;
    let findings = report["findings"].as_array().ok_or("no findings")?;
    let faces: Vec<_> = findings.iter().filter(|finding| finding["kind"] == "face").collect();
    assert_eq!(faces.len(), 1, "{report}");
    assert_eq!((faces[0]["face"].as_u64(), faces[0]["updates"].as_u64()), (Some(5), Some(1)), "{report}");
    // Black and back: a jump into the flash and one out of it, two updates apart.
    let jumps: Vec<u64> = findings
        .iter()
        .filter(|finding| finding["kind"] == "jump")
        .filter_map(|finding| finding["update"].as_u64())
        .collect();
    assert!(jumps.windows(2).any(|pair| pair[1] - pair[0] <= 2), "{report}");
    for finding in findings {
        for picture in [&finding["before"], &finding["after"]] {
            let picture = picture.as_str().ok_or("a finding names its pictures")?;
            assert!(out.join(picture).is_file(), "{picture}");
        }
    }
    Ok(())
}
