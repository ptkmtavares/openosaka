//! `openosaka debug run` and `debug bench` on the imported content: the scenario runner, and what the bench reports
//! about memory, power, allocations and the offscreen renderer.
#![cfg(feature = "debug")]
use std::{error::Error, io, process::Output};

use serde_json::Value;

use crate::support::{Scratch, answered, stderr};

type TestResult = Result<(), Box<dyn Error>>;

/// The most allocations the first blend of a run may make: it gives the presenter its own copy of the frame (22 measured).
/// A blend that allocated per draw would make more than this every time.
const FIRST_BLEND_ALLOCS: u64 = 40;

/// Allocations above the largest median measured that the render guards allow. Our choice: wgpu's own bookkeeping makes a
/// few more or fewer calls per backend and per wgpu release (49 on Vulkan against 57 on GL for the same frame), so the
/// margin has to clear that spread, and a draw of ours that allocated would add one per draw (about fifty in a room
/// frame), so it must stay far below that.
#[cfg(feature = "window")]
const RENDER_ALLOCS_MARGIN: u64 = 10;

/// The most allocations the median frame of `debug bench --render` may make: all of them are wgpu's own (encoder, pass
/// and tracker bookkeeping, the staging belt's copies and re-map, the submit); 49 measured on Vulkan, 57 on GL through a
/// software rasterizer (the larger one, so the guard holds on either), plus [`RENDER_ALLOCS_MARGIN`].
#[cfg(feature = "window")]
const RENDER_ALLOCS: u64 = 57 + RENDER_ALLOCS_MARGIN;

/// [`RENDER_ALLOCS`] with the menu panel drawn over the room: 76 measured on Vulkan, 85 on GL, plus the margin.
#[cfg(feature = "window")]
const RENDER_MENU_ALLOCS: u64 = 85 + RENDER_ALLOCS_MARGIN;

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
    let heap = |phase: usize| measured["memory"][phase]["heap_bytes"].as_i64().unwrap_or(i64::MIN);
    assert!(heap(2) > heap(1), "building the world adds heap: {measured}");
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
    // Every buffer a step and a frame fill is reserved when the world is built, so not even the first ones allocate.
    for key in ["step_allocs", "frame_allocs"] {
        for figure in ["count", "bytes"] {
            assert_eq!(counted[key][figure]["max"], 0, "{key}.{figure}: {counted}");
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
    // The first blend gives the presenter its own copy of the frame (about twenty allocations, once); the counter is live
    // for it, and every later blend allocates nothing.
    let blend = &blended["blend_allocs"]["count"];
    assert!(blend["max"].as_u64().is_some_and(|max| (1..=FIRST_BLEND_ALLOCS).contains(&max)), "{blended}");
    assert_eq!(blend["median"], 0, "{blended}");
    for key in ["step_allocs", "frame_allocs"] {
        assert_eq!(blended[key]["count"]["max"], 0, "{key}: {blended}");
    }
    Ok(())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_times_the_frames_drawn_with_an_overlay_open() -> TestResult {
    let scratch = Scratch::new("debug-bench-overlay")?;
    // Every overlay, and each shop offer, runs its steps and frames with no allocation at all.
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
        for key in ["step_allocs", "frame_allocs"] {
            for figure in ["count", "bytes"] {
                assert_eq!(report[key][figure]["max"], 0, "{extra:?} {key}.{figure}: {report}");
            }
        }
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

/// `--render` draws each frame (the presenter's blend, with the menu panel over it) on an offscreen renderer and times
/// the draw call alone, after the first draw has built the GPU copy of the scene.
#[cfg(feature = "window")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter (a software one will do)"]
fn debug_bench_draws_each_frame_on_the_offscreen_renderer() -> TestResult {
    let scratch = Scratch::new("debug-bench-render")?;
    for (extra, ceiling) in
        [(&["--render"][..], RENDER_ALLOCS), (&["--render", "--overlay", "menu"][..], RENDER_MENU_ALLOCS)]
    {
        let report = bench_report(&scratch, "20", extra)?;
        // `--render` implies `--blend` and `--frame`, and every frame is drawn once.
        for key in ["render_us", "render_allocs", "blend_us", "frame_us"] {
            assert_eq!(
                report[key]["count"].as_u64().or(report[key]["timed"].as_u64()),
                Some(20),
                "{extra:?} {key}: {report}"
            );
        }
        // Nothing of ours allocates around the draw, and the draw makes what wgpu makes and no more: a draw of ours that
        // allocated would add one per draw to the median.
        for key in ["step_allocs", "frame_allocs"] {
            assert_eq!(report[key]["count"]["max"], 0, "{extra:?} {key}: {report}");
        }
        let median = report["render_allocs"]["count"]["median"].as_u64();
        assert!(median.is_some_and(|median| (1..=ceiling).contains(&median)), "{extra:?} render median: {report}");
    }
    Ok(())
}
