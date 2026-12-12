//! `debug.capture_log`: a failed command leaves a capture whose texts hide the user's folders, and `report --list-logs`
//! names it. Nothing is written without the setting.
#![cfg(all(feature = "mods", unix))]
use std::error::Error;

use serde_json::Value;

use crate::support::{Scratch, stderr, stdout};

#[test]
fn a_failed_command_leaves_a_redacted_capture_that_report_lists() -> Result<(), Box<dyn Error>> {
    let scratch = Scratch::new("capture-log")?;
    let missing = scratch.path().join("home/missing-mod");

    let plain = scratch.command().args(["mod", "build", "--check"]).arg(&missing).output()?;
    assert!(!plain.status.success());
    assert!(
        stdout(&scratch.run(&["report", "--list-logs"])?).contains("no diagnostic logs"),
        "nothing without the setting"
    );

    let captured = scratch
        .command()
        .args(["--set", "debug.capture_log=true", "mod", "build", "--check"])
        .arg(&missing)
        .output()?;
    assert!(!captured.status.success());
    assert!(stderr(&captured).contains("diagnostic log: "), "{}", stderr(&captured));

    let listing = stdout(&scratch.run(&["report", "--list-logs"])?);
    let name = listing.split_whitespace().next().ok_or("no log listed")?;
    let log = std::fs::read_to_string(scratch.state().join("logs").join(name))?;
    let home = scratch.path().join("home");
    assert!(!log.contains(home.to_str().ok_or("path")?), "the home folder is hidden: {log}");
    let records: Vec<Value> = log.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    let result = records.iter().find(|record| record["event"] == "mods.result").ok_or("no mods.result")?;
    assert_eq!(result["fields"]["outcome"], "failure");
    assert!(result["fields"]["detail"].as_str().is_some_and(|text| text.starts_with("~/missing-mod")), "{result}");
    assert_eq!(result["spans"][0], "mods", "{result}");

    // No session was recorded, and the log alone is still a report.
    let out = scratch.path().join("report.zip");
    let report = scratch.command().args(["report", "--include-log", "latest", "--out"]).arg(&out).output()?;
    assert!(report.status.success(), "{}", stderr(&report));
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&out)?)?;
    assert!(archive.by_name("diagnostic-log.jsonl").is_ok() && archive.by_name("doctor.json").is_ok());
    Ok(())
}
