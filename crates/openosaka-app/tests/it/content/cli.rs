//! `openosaka debug run` and `debug bench` on the imported content: the scenario runner, and what the bench reports
//! about memory, power, allocations and the offscreen renderer.
#![cfg(feature = "debug")]
use std::{error::Error, io, process::Output};

use serde_json::Value;

use crate::support::{Scratch, answered, stderr};

type TestResult = Result<(), Box<dyn Error>>;

/// `debug bench --json` on the imported content for `updates` timed updates (after 20 of warm-up, one repetition) with
/// the `extra` arguments.
fn bench(scratch: &Scratch, updates: &str, extra: &[&str]) -> io::Result<Output> {
    let content = openosaka_testkit::content().to_string_lossy().into_owned();
    let mut args = vec![
        "--content",
        &content,
        "debug",
        "bench",
        "--updates",
        updates,
        "--warmup",
        "20",
        "--repeat",
        "1",
        "--json",
    ];
    args.extend_from_slice(extra);
    scratch.run(&args)
}

/// The report of a `debug bench` that must succeed.
fn bench_report(scratch: &Scratch, updates: &str, extra: &[&str]) -> Result<Value, Box<dyn Error>> {
    let output = bench(scratch, updates, extra)?;
    assert!(output.status.success(), "{extra:?}: {}", stderr(&output));
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[cfg(feature = "window")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_run_plays_a_scenario_and_saves_a_frame() -> TestResult {
    let content = openosaka_testkit::content();
    let scratch = Scratch::new("debug-run")?;
    let scenario = scratch.path().join("s.jsonl");
    std::fs::write(
        &scenario,
        "{\"tool\":\"world_start\",\"args\":{\"seed\":7}}\n\
         {\"tool\":\"world_step\",\"args\":{\"passes\":600}}\n\
         {\"tool\":\"frame_capture\",\"save\":\"u600.png\"}\n",
    )?;
    let out = scratch.path().join("out");
    let output = scratch.run(&[
        "--content",
        &content.to_string_lossy(),
        "debug",
        "run",
        &scenario.to_string_lossy(),
        "--out",
        &out.to_string_lossy(),
    ])?;
    assert!(output.status.success(), "{}", stderr(&output));
    let results = std::fs::read_to_string(out.join("results.jsonl"))?;
    let lines: Vec<Value> = results.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|line| line["ok"] == true), "{results}");
    assert_eq!(lines[2]["result"]["image"].as_str(), Some("u600.png"), "{results}");
    assert_eq!(lines[1]["result"]["state"]["updates"].as_u64(), Some(600), "{results}");
    let png = std::fs::read(out.join("u600.png"))?;
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_trace_preserves_output_when_scenario_exceeds_the_limit() -> TestResult {
    let content = openosaka_testkit::content();
    let scratch = Scratch::new("trace-scenario-limit")?;
    let scenario = scratch.path().join("scenario.jsonl");
    let out = scratch.path().join("trace.jsonl");
    std::fs::write(
        &scenario,
        "{\"tool\":\"world_state\",\"save\":\"other.json\"}\n{\"tool\":\"world_step\",\"args\":{\"passes\":3}}\n",
    )?;
    for (updates, succeeds) in [("2", false), ("3", true)] {
        std::fs::write(&out, b"previous trace")?;
        let output = scratch
            .command()
            .arg("--content")
            .arg(&content)
            .args(["debug", "trace", "--seed", "1", "--updates", updates, "--scenario"])
            .arg(&scenario)
            .arg("--out")
            .arg(&out)
            .output()?;
        assert_eq!(output.status.success(), succeeds, "updates={updates}: {}", stderr(&output));
        let trace = std::fs::read(&out)?;
        assert!(scratch.path().join("other.json").is_file(), "a distinct scenario save should work");
        if succeeds {
            let line: Value = serde_json::from_slice(&trace)?;
            assert_eq!(line["u"], 3, "the exact boundary produces one trace line");
        } else {
            assert_eq!(trace, b"previous trace", "an overshooting scenario must not truncate the old trace");
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter when the window feature is enabled"]
fn debug_bench_power_adds_the_whole_run_measurements_and_the_renderers_adapter() -> TestResult {
    let scratch = Scratch::new("debug-bench-power")?;
    let plain = bench_report(&scratch, "40", &[])?;
    assert!(plain["power"].is_null(), "{plain}");
    let measured = bench_report(&scratch, "40", &["--power"])?;
    for source in ["package", "gpu", "process"] {
        assert!(answered(&measured["power"][source]), "{source}: {measured}");
    }
    assert!(measured["step_allocs"].is_null(), "the sampler allocates, so --power turns the counting off: {measured}");
    assert!(measured["power"]["adapter"].is_null(), "no renderer, no adapter: {measured}");
    #[cfg(feature = "window")]
    {
        let drawn = bench_report(&scratch, "40", &["--power", "--render"])?;
        assert!(drawn["power"]["adapter"]["name"].is_string(), "{drawn}");
        assert!(drawn["power"]["adapter"]["kind"].is_string(), "{drawn}");
    }
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter when the window feature is enabled"]
fn debug_bench_memory_reports_each_phase_of_loading_and_what_the_scene_holds() -> TestResult {
    let scratch = Scratch::new("debug-bench-memory")?;
    let plain = bench_report(&scratch, "20", &[])?;
    assert!(plain["memory"].is_null() && plain["scene_memory"].is_null(), "{plain}");
    let measured = bench_report(&scratch, "20", &["--memory"])?;
    let phases: Vec<&str> =
        measured["memory"].as_array().ok_or("no phases")?.iter().filter_map(|row| row["phase"].as_str()).collect();
    assert_eq!(phases, ["process start", "content index opened", "world built", "warmed up"], "{measured}");
    for phase in measured["memory"].as_array().ok_or("no phases")? {
        assert!(phase["heap_bytes"].is_i64(), "missing heap measurement: {phase}");
    }
    let scene = &measured["scene_memory"];
    assert!(scene["textures"].as_u64() > Some(0) && scene["encoded_ktx2_bytes"].as_u64() > Some(0), "{scene}");
    assert_eq!(scene["held_ktx2_bytes"], 0, "the encoded textures stay on disk: {scene}");
    assert!(scene["rgba8_chain_bytes"].as_u64() > scene["rgba8_level0_bytes"].as_u64(), "{scene}");
    #[cfg(feature = "window")]
    {
        let drawn = bench_report(&scratch, "20", &["--memory", "--render"])?;
        let phases: Vec<&str> =
            drawn["memory"].as_array().ok_or("no phases")?.iter().filter_map(|row| row["phase"].as_str()).collect();
        assert_eq!(
            &phases[4..],
            ["gpu context created", "scene uploaded", "gpu context released", "gpu context rebuilt"],
            "{drawn}"
        );
        assert!(drawn["release_cycles"].is_null(), "one drop and rebuild is the table's own rows: {drawn}");
        let cycled = bench_report(&scratch, "20", &["--memory", "--render", "--release-cycles", "4"])?;
        let cycles = cycled["release_cycles"]["cycles"].as_array().ok_or("no cycles")?;
        assert_eq!(cycles.len(), 4, "{cycled}");
        assert!(
            cycles
                .iter()
                .all(|cycle| cycle["rebuilt_rss_kib"].as_u64() > Some(0)
                    && cycle["rebuild_seconds"].as_f64() > Some(0.0)),
            "{cycled}"
        );
        assert!(
            cycled["release_cycles"]["rss_growth_kib_per_cycle"].is_number(),
            "three cycles from the second on give a slope: {cycled}"
        );
        let alone = bench(&scratch, "20", &["--release-cycles", "3"])?;
        assert!(!alone.status.success(), "--release-cycles needs --memory and --render");
    }
    Ok(())
}

/// A film into a folder: one picture and 800 stereo frames of sound for every update the scenario runs.
#[cfg(all(feature = "window", feature = "audio"))]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_record_writes_a_picture_and_its_sound_for_every_update() -> TestResult {
    let content = openosaka_testkit::content().to_string_lossy().into_owned();
    let scratch = Scratch::new("debug-record")?;
    let scenario = scratch.path().join("s.jsonl");
    std::fs::write(
        &scenario,
        "{\"tool\":\"world_start\",\"args\":{\"seed\":7}}\n\
         {\"tool\":\"shop_offer\",\"args\":{\"key\":\"chair\"}}\n\
         {\"tool\":\"world_step\",\"args\":{\"passes\":90}}\n",
    )?;
    let film = |name: &str| -> Result<Vec<u8>, Box<dyn Error>> {
        let out = scratch.path().join(name);
        let (scenario, folder) = (scenario.to_string_lossy(), out.to_string_lossy());
        let args = ["--content", &content, "debug", "record", "--scenario", &scenario, "--out", &folder];
        let output = scratch.run(&[&args[..], &["--size", "160x120", "--skip", "30"]].concat())?;
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(out.join("frame-000060.png").is_file() && !out.join("frame-000061.png").exists());
        Ok(std::fs::read(out.join("sound.wav"))?)
    };
    let sound = film("first")?;
    assert_eq!(sound.len(), 44 + 60 * 800 * 4);
    assert!(sound[44..].iter().any(|&byte| byte != 0), "the shop is heard");
    assert!(sound == film("second")?, "the same scenario gives the same sound bytes");
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_reports_the_allocations_of_each_update_and_frame() -> TestResult {
    let scratch = Scratch::new("debug-bench")?;
    let counted = bench_report(&scratch, "40", &["--frame"])?;
    for (key, timed) in [("step_allocs", 40), ("frame_allocs", 40)] {
        let allocs = &counted[key];
        assert_eq!(allocs["timed"], timed, "{key}: {counted}");
        for figure in ["count", "bytes"] {
            let order: Vec<f64> =
                ["min", "median", "p99", "max"].iter().filter_map(|stat| allocs[figure][stat].as_f64()).collect();
            assert!(order.len() == 4 && order.windows(2).all(|pair| pair[0] <= pair[1]), "{key}.{figure}: {allocs}");
        }
    }

    let without_frames = bench_report(&scratch, "40", &[])?;
    assert_eq!(without_frames["step_allocs"]["timed"], 40);
    assert!(without_frames["frame_allocs"].is_null() && without_frames["frame_us"].is_null(), "{without_frames}");

    let uncounted = bench_report(&scratch, "40", &["--frame", "--no-allocations"])?;
    assert!(uncounted["step_allocs"].is_null() && uncounted["frame_allocs"].is_null(), "{uncounted}");
    assert_eq!(uncounted["step_us"]["count"], 40, "the timings are still taken: {uncounted}");

    // `--blend` implies `--frame` and times the presenter's blend once per frame.
    let blended = bench_report(&scratch, "40", &["--blend"])?;
    for key in ["blend_us", "frame_us"] {
        assert_eq!(blended[key]["count"], 40, "{key}: {blended}");
    }
    assert_eq!(blended["blend_allocs"]["timed"], 40, "{blended}");
    assert!(counted["blend_us"].is_null() && counted["blend_allocs"].is_null(), "{counted}");
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_times_the_frames_drawn_with_an_overlay_open() -> TestResult {
    let scratch = Scratch::new("debug-bench-overlay")?;
    let offers = ["bodyBlade", "nekoMimi", "clothBlue", "kotatsu", "ending"];
    let runs = [&["--overlay", "shop"][..], &["--overlay", "ending"], &["--overlay", "menu"]]
        .into_iter()
        .map(<[&str]>::to_vec)
        .chain(offers.iter().map(|&offer| vec!["--overlay", "shop", "--offer", offer]));
    for extra in runs {
        let overlay = extra[1];
        let report = bench_report(&scratch, "40", &extra)?;
        assert_eq!(report["overlay"]["kind"], overlay, "{report}");
        // `--overlay` implies `--frame`, and each of the 40 updates is followed by a frame with the overlay up.
        assert_eq!(report["frame_allocs"]["timed"], 40, "{extra:?}: {report}");
        assert_eq!(report["frame_us"]["count"], 40, "{extra:?}: {report}");
    }
    let report = bench_report(&scratch, "40", &["--overlay", "shop", "--offer", "kotatsu"])?;
    assert_eq!(report["overlay"]["offer"], "kotatsu", "{report}");

    let unknown = bench(&scratch, "40", &["--overlay", "shop", "--offer", "nope"])?;
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("nope"), "{}", stderr(&unknown));
    let stray = bench(&scratch, "40", &["--overlay", "menu", "--offer", "kotatsu"])?;
    assert!(!stray.status.success());
    assert!(stderr(&stray).contains("--offer needs --overlay shop"), "{}", stderr(&stray));
    Ok(())
}

/// `--render` times each draw call and its separate completion wait after the first draw builds the GPU scene.
#[cfg(feature = "window")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter (a software one will do)"]
fn debug_bench_draws_each_frame_on_the_offscreen_renderer() -> TestResult {
    let scratch = Scratch::new("debug-bench-render")?;
    for extra in [&["--render"][..], &["--render", "--overlay", "menu"][..]] {
        let report = bench_report(&scratch, "20", extra)?;
        // `--render` implies `--blend` and `--frame`, and every frame is drawn once.
        for key in ["render_us", "render_wait_us", "render_allocs", "blend_us", "frame_us"] {
            assert_eq!(
                report[key]["count"].as_u64().or(report[key]["timed"].as_u64()),
                Some(20),
                "{extra:?} {key}: {report}"
            );
        }
        assert!(report["render_allocs"]["count"]["median"].is_number(), "{extra:?}: {report}");
    }
    Ok(())
}
