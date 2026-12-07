//! Regression of the automatic camera controller against the live camera oracle, to within the last bits that the
//! original's reciprocal estimate leaves (`openosaka_testkit::close_at_unit_scale`; integer words are exact).
//!
//! Input is the derived per-callback fixture (under `$OPENOSAKA_RUNTIME/camera-autoport-20261009-01`)
//! produced from the raw WineDbg oracle JSONL. The controller starts cold at callback 1 from the constructor-time committed pair
//! and is fed each callback's `dt` and candidate list; its Wait band chain is computed natively. After every
//! callback, the native state is compared with the oracle words at the entry of the next callback,
//! and each oracle chain output is reproduced from the oracle mean and the previous commit.
//! Every callback after the first of a segment starts from the oracle's entry state of that callback (an input), so that
//! the last bits the original's reciprocal estimate leaves do not add up across callbacks.
//! A callback whose candidate list was truncated by the capture (three recorded nodes) cannot be replayed
//! exactly and is reported unverified, never compared. The replay is split into segments of complete
//! callbacks; each later segment is seeded from its own first callback's entry snapshot (an input) and
//! compared only against later entries (expected outputs). Inactive-state timers come from the constructor.

use openosaka_testkit::runtime;

use openosaka_scene::camera::{
    CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMode, CameraSourceState,
    wait_band_point,
};

const FIXTURE_DIR: &str = "camera-autoport-20261009-01";

/// Steady-state camera configuration. The `camera-inputs.tsv` config row supplies the eye, minimum radial
/// distance, height terms, and wheel timeout; its projection words are the constructor values. The steady
/// projection is the `projection-inputs.tsv` family from sequence 524 on: fov
/// factor `0x3989421d`, aspect 4:3, near 100, far 10000. The chain output depends on all four.
pub(super) fn config() -> CameraConfig {
    CameraConfig {
        eye_x: 950.0,
        eye_z: 850.0,
        minimum_radial_distance: 500.0,
        eye_height_numerator: 650_000.0,
        eye_height_offset: -50.0,
        fov_factor: openosaka_scene::scene::FOV_FACTOR,
        aspect: 1.3333334,
        near: openosaka_scene::scene::NEAR_PLANE,
        far: openosaka_scene::scene::FAR_PLANE,
        wheel_timeout: 3_000.0,
        normalization_epsilon: 1.4210855e-14,
        auto_enabled: true,
    }
}

/// One wrapper callback (`k` is 1-based) with raw dwords from the derived fixture.
struct Row {
    k: usize,
    dt: u32,
    candidates: Vec<[u32; 3]>,
    capped: bool,
    owner: Option<Vec<u32>>,
    mode: u32,
    timer: u32,
    cur_index: u32,
    req_index: u32,
    cur: Option<Vec<u32>>,
    commit: Option<([u32; 3], u32)>,
    chain: Option<([u32; 3], [u32; 3])>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Complete,
    Capped,
    Tail,
}

/// Inclusive 1-based callback range of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Segment {
    first: usize,
    last: usize,
    kind: Kind,
}

#[derive(Debug, Default)]
struct Tally {
    callbacks: [usize; 3],
    words: [usize; 3],
    chain_checks: usize,
    chain_outputs: usize,
    skipped_capped: usize,
    unverified_tail: usize,
    segments: Vec<Segment>,
}

fn hex(text: &str) -> u32 {
    u32::from_str_radix(text, 16).unwrap_or_else(|error| panic!("fixture word {text}: {error}"))
}

fn words(text: &str, count: usize) -> Vec<u32> {
    let parsed: Vec<u32> = text.split(',').map(hex).collect();
    assert_eq!(parsed.len(), count, "fixture word count in {text}");
    parsed
}

fn optional_words(text: &str, count: usize) -> Option<Vec<u32>> {
    (text != "-").then(|| words(text, count))
}

fn triple(words: &[u32]) -> [u32; 3] {
    [words[0], words[1], words[2]]
}

fn commit_pair(text: &str) -> Option<([u32; 3], u32)> {
    if text == "-/-" {
        return None;
    }
    let (p, s) = text.split_once('/').expect("commit pair");
    Some((triple(&words(p, 3)), hex(s)))
}

fn parse_row(line: &str) -> Row {
    let t: Vec<&str> = line.split(' ').collect();
    assert_eq!(t.len(), 16, "fixture row columns: {line}");
    let candidates =
        if t[3] == "-" { Vec::new() } else { t[3].split(';').map(|node| triple(&words(node, 3))).collect() };
    let chain = if t[14] == "-/-" {
        None
    } else {
        let (pos, out) = t[14].split_once('/').expect("chain pair");
        Some((triple(&words(pos, 3)), triple(&words(out, 3))))
    };
    Row {
        k: t[0].parse().expect("callback index"),
        dt: hex(t[1]),
        candidates,
        capped: t[4] == "1",
        owner: optional_words(t[5], 32),
        mode: hex(t[6]),
        timer: hex(t[9]),
        cur_index: hex(t[10]),
        req_index: hex(t[11]),
        cur: optional_words(t[12], 38),
        commit: commit_pair(t[13]),
        chain,
    }
}

/// Parse a fixture; returns the constructor-time committed pair and the callback rows in order.
fn load(name: &str) -> (([u32; 3], u32), Vec<Row>) {
    let path = runtime().join(FIXTURE_DIR).join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("camera oracle fixture {}: {error}", path.display()));
    let mut initial = None;
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(pair) = line.strip_prefix("# initial_commit ") {
            initial = commit_pair(pair);
        } else if !line.starts_with('#') && !line.is_empty() {
            rows.push(parse_row(line));
        }
    }
    let initial = initial.expect("fixture initial_commit header");
    assert!(rows.len() >= 2, "{name}: fixture has no callbacks");
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row.k, index + 1, "fixture callbacks are consecutive");
    }
    (initial, rows)
}

fn source_fsm(index: u32) -> CameraFsm {
    match index {
        0 => CameraFsm::Track,
        1 => CameraFsm::Wait,
        2 => CameraFsm::Overlook,
        other => panic!("unmeasured FSM index {other:#x}"),
    }
}

fn fsm_word(fsm: CameraFsm) -> u32 {
    match fsm {
        CameraFsm::Track => 0,
        CameraFsm::Wait => 1,
        CameraFsm::Overlook => 2,
    }
}

fn source_mode(word: u32) -> CameraMode {
    match word {
        0 => CameraMode::Manual,
        1 => CameraMode::Automatic,
        0xffff_ffff => CameraMode::Initial,
        other => panic!("unmeasured mode word {other:#x}"),
    }
}

fn mode_word(mode: CameraMode) -> u32 {
    match mode {
        CameraMode::Automatic => 1,
        CameraMode::Manual => 0,
        CameraMode::Initial => 0xffff_ffff,
    }
}

fn float(word: u32) -> f32 {
    f32::from_bits(word)
}

/// Record one compared word. `expected` is the oracle or contract value, `actual` the native value.
fn check(tally: &mut Tally, state: usize, k: usize, name: &str, expected: u32, actual: u32) -> Result<(), String> {
    tally.words[state] += 1;
    if expected == actual {
        Ok(())
    } else {
        Err(format!("callback {k} {name}: expected {expected:#010x} got {actual:#010x}"))
    }
}

/// Like `check`, for a word that is an `f32` the native arithmetic computes: it is within the last bits that the
/// original's reciprocal estimate leaves (`openosaka_testkit::close_at_unit_scale`).
fn check_float(
    tally: &mut Tally,
    state: usize,
    k: usize,
    name: &str,
    expected: u32,
    actual: u32,
) -> Result<(), String> {
    tally.words[state] += 1;
    if openosaka_testkit::close_at_unit_scale(float(actual), float(expected)) {
        Ok(())
    } else {
        Err(format!("callback {k} {name}: expected {expected:#010x} got {actual:#010x}"))
    }
}

/// Seed a controller from the oracle entry of `next` (callback k+1) and the committed pair of callback k.
/// Inactive-state timers are not dumped by the oracle and are carried from `carry`.
fn seed_from(next: &Row, commit: ([u32; 3], u32), carry: CameraSourceState) -> CameraSourceState {
    let owner = next.owner.as_ref().expect("reseed requires owner words");
    let cur = next.cur.as_ref().expect("reseed requires state words");
    let fsm = source_fsm(next.cur_index);
    let mut seeded = CameraSourceState {
        scalar: float(owner[0x48 / 4]),
        target: [float(owner[0x4c / 4]), float(owner[0x50 / 4]), float(owner[0x54 / 4])],
        mean: [float(owner[0x2c / 4]), float(owner[0x30 / 4]), float(owner[0x34 / 4])],
        previous_mean: [float(owner[0x3c / 4]), float(owner[0x40 / 4]), float(owner[0x44 / 4])],
        target_scalar: float(owner[0x20 / 4]),
        previous_target_scalar: float(owner[0x24 / 4]),
        candidate_count: owner[0x28 / 4] as usize,
        previous_candidate_count: owner[0x38 / 4] as usize,
        committed_target: [float(commit.0[0]), float(commit.0[1]), float(commit.0[2])],
        committed_scalar: float(commit.1),
        timer: float(next.timer),
        mode: source_mode(next.mode),
        fsm,
        requested: source_fsm(next.req_index),
        ..carry
    };
    match fsm {
        CameraFsm::Track => {
            seeded.track_speed_timer = float(cur[0x24 / 4]);
            seeded.track_count_timer = float(cur[0x28 / 4]);
            seeded.track_wait_timer = float(cur[0x2c / 4]);
        }
        CameraFsm::Overlook => seeded.overlook_timer = float(cur[0x24 / 4]),
        CameraFsm::Wait => {
            seeded.wait_flag = cur[0x24 / 4] & 0xff != 0;
            seeded.wait_speed_timer = float(cur[0x28 / 4]);
            seeded.wait_count_timer = float(cur[0x2c / 4]);
            seeded.wait_expiry = float(cur[0x30 / 4]);
        }
    }
    seeded
}

/// Compare the native state after callback `row.k` with the oracle entry of callback `next` (k+1).
fn compare(tally: &mut Tally, row: &Row, next: &Row, native: &CameraSourceState) -> Result<(), String> {
    let k = row.k;
    let state = next.cur_index as usize;
    let owner = next.owner.as_ref().expect("compared callback has owner words");
    let cur = next.cur.as_ref().expect("compared callback has state words");
    let fsm = source_fsm(next.cur_index);

    // Owner outputs and counts (B+0x20..0x54): expected = oracle, actual = native.
    check(tally, state, k + 1, "B+0x28 count", owner[0x28 / 4], native.candidate_count as u32)?;
    check(tally, state, k + 1, "B+0x38 previous count", owner[0x38 / 4], native.previous_candidate_count as u32)?;
    let owner_floats: [(&str, u32, u32); 12] = [
        ("B+0x20 target scalar", owner[0x20 / 4], native.target_scalar.to_bits()),
        ("B+0x24 previous target scalar", owner[0x24 / 4], native.previous_target_scalar.to_bits()),
        ("B+0x2c mean.x", owner[0x2c / 4], native.mean[0].to_bits()),
        ("B+0x30 mean.y", owner[0x30 / 4], native.mean[1].to_bits()),
        ("B+0x34 mean.z", owner[0x34 / 4], native.mean[2].to_bits()),
        ("B+0x3c previous mean.x", owner[0x3c / 4], native.previous_mean[0].to_bits()),
        ("B+0x40 previous mean.y", owner[0x40 / 4], native.previous_mean[1].to_bits()),
        ("B+0x44 previous mean.z", owner[0x44 / 4], native.previous_mean[2].to_bits()),
        ("B+0x48 scalar", owner[0x48 / 4], native.scalar.to_bits()),
        ("B+0x4c target.x", owner[0x4c / 4], native.target[0].to_bits()),
        ("B+0x50 target.y", owner[0x50 / 4], native.target[1].to_bits()),
        ("B+0x54 target.z", owner[0x54 / 4], native.target[2].to_bits()),
    ];
    for (name, expected, actual) in owner_floats {
        check_float(tally, state, k + 1, name, expected, actual)?;
    }

    // Tuning words (maxV0, maxV1, timerC0, timerC1) and the override byte: constant in the oracle.
    for (name, offset, expected) in [
        ("B+0x58 maxV0", 0x58, 0x3fcc_cccd),
        ("B+0x5c maxV1", 0x5c, 0x3f80_0000),
        ("B+0x60 timerC0", 0x60, 0x42c8_0000),
        ("B+0x64 timerC1", 0x64, 0x453b_8000),
    ] {
        check(tally, state, k + 1, name, expected, owner[offset / 4])?;
    }
    check(tally, state, k + 1, "B+0x68 override byte", 0, owner[0x68 / 4] & 0xff)?;

    // Wrapper words, FSM indices, and the committed pair (A+0x2ac / A+0x2b8) from this callback's setter.
    check(tally, state, k + 1, "A+0x310 mode", next.mode, mode_word(native.mode))?;
    check_float(tally, state, k + 1, "A+0x3d8 timer", next.timer, native.timer.to_bits())?;
    check(tally, state, k + 1, "F+8 current index", next.cur_index, fsm_word(native.fsm))?;
    check(tally, state, k + 1, "F+4 requested index", next.req_index, fsm_word(native.requested))?;
    let (commit_p, commit_s) = row.commit.expect("compared callback has its committed setter");
    for axis in 0..3 {
        check_float(tally, state, k, "committed target", commit_p[axis], native.committed_target[axis].to_bits())?;
    }
    check_float(tally, state, k, "committed scalar", commit_s, native.committed_scalar.to_bits())?;

    // Active state: timers from the oracle state object; constant words are the contract ctor literals.
    match fsm {
        CameraFsm::Track => {
            check_float(tally, state, k + 1, "T+0x24 speed timer", cur[0x24 / 4], native.track_speed_timer.to_bits())?;
            check_float(tally, state, k + 1, "T+0x28 count timer", cur[0x28 / 4], native.track_count_timer.to_bits())?;
            check_float(
                tally,
                state,
                k + 1,
                "T+0x2c wait countdown",
                cur[0x2c / 4],
                native.track_wait_timer.to_bits(),
            )?;
            for (name, offset, expected) in [
                ("T+0x30", 0x30, 0x457a_0000),
                ("T+0x34", 0x34, 0x4120_0000),
                ("T+0x38", 0x38, 0x3a51_b717),
                ("T+0x3c", 0x3c, 0),
                ("T+0x40", 0x40, 0),
                ("T+0x44", 0x44, 0x4282_0000),
                ("T+0x48", 0x48, 0x3b03_126f),
                ("T+0x4c", 0x4c, 0x3951_b717),
                ("T+0x50", 0x50, 0x4270_0000),
            ] {
                check(tally, state, k + 1, name, expected, cur[offset / 4])?;
            }
        }
        CameraFsm::Overlook => {
            check_float(tally, state, k + 1, "O+0x24 timer", cur[0x24 / 4], native.overlook_timer.to_bits())?;
            for (name, offset, expected) in [
                ("O+0x28", 0x28, 0x457a_0000),
                ("O+0x2c", 0x2c, 0x4120_0000),
                ("O+0x30", 0x30, 0x3a1d_4952),
                ("O+0x34", 0x34, 0),
                ("O+0x38", 0x38, 0),
                ("O+0x3c", 0x3c, 0x4120_0000),
                ("O+0x40", 0x40, 0x3a83_126f),
                ("O+0x44", 0x44, 0x3951_b717),
                ("O+0x48", 0x48, 0),
            ] {
                check(tally, state, k + 1, name, expected, cur[offset / 4])?;
            }
        }
        CameraFsm::Wait => {
            // W+0x24 is a byte flag; its upper three bytes keep the allocation sentinel 0xbaadf0.
            let flag_word = cur[0x24 / 4];
            check(tally, state, k + 1, "W+0x24 sentinel bytes", 0xbaad_f000, flag_word & 0xffff_ff00)?;
            check(tally, state, k + 1, "W+0x24 flag byte", flag_word & 0xff, native.wait_flag as u32)?;
            check_float(tally, state, k + 1, "W+0x28 speed timer", cur[0x28 / 4], native.wait_speed_timer.to_bits())?;
            check_float(tally, state, k + 1, "W+0x2c count timer", cur[0x2c / 4], native.wait_count_timer.to_bits())?;
            check_float(tally, state, k + 1, "W+0x30 expiry", cur[0x30 / 4], native.wait_expiry.to_bits())?;
            for (name, offset, expected) in [
                ("W+0x34", 0x34, 0x459c_4000),
                ("W+0x38", 0x38, 0x3e4c_cccd),
                ("W+0x3c", 0x3c, 0x3ecc_cccd),
                ("W+0x40", 0x40, 0x4120_0000),
                ("W+0x44", 0x44, 0x3a83_126f),
                ("W+0x48", 0x48, 0),
                ("W+0x4c", 0x4c, 0),
                ("W+0x50", 0x50, 0x41c0_0000),
                ("W+0x54", 0x54, 0x3a51_b717),
                ("W+0x58", 0x58, 0x3851_b717),
                ("W+0x5c", 0x5c, 0x41a0_0000),
            ] {
                check(tally, state, k + 1, name, expected, cur[offset / 4])?;
            }
        }
    }
    tally.callbacks[state] += 1;

    // The chain's pos is the mean at chain time (B+0x2c after this callback's mean update).
    if let Some((pos, _)) = row.chain {
        tally.chain_checks += 1;
        for axis in 0..3 {
            check_float(tally, state, k, "chain pos = mean", pos[axis], native.mean[axis].to_bits())?;
        }
    }
    Ok(())
}

/// Replay a fixture; see `replay_rows`.
fn replay(name: &str) -> Result<Tally, String> {
    let (initial_commit, rows) = load(name);
    replay_rows(initial_commit, &rows)
}

/// Group consecutive callbacks into segments. A capped callback has an incomplete candidate list and is
/// unverified; so is the final callback, which has no successor entry to compare against.
fn segments(rows: &[Row]) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let kind = match (index + 1 == rows.len(), row.capped) {
            (true, _) => Kind::Tail,
            (_, true) => Kind::Capped,
            _ => Kind::Complete,
        };
        match out.last_mut() {
            Some(last) if last.kind == kind && kind != Kind::Tail => last.last = row.k,
            _ => out.push(Segment { first: row.k, last: row.k, kind }),
        }
    }
    out
}

/// Replay complete segments only. The first starts cold from the constructor pair; every later one is seeded
/// from its own first callback's entry snapshot plus the pair committed by the callback before it, with
/// inactive-state timers (never dumped by the oracle) taken from the constructor state, not carried over
/// the skipped block. Within a segment the controller is driven by `update` alone and compared with the
/// next callback's entry; oracle words after a callback are only ever expected values.
///
/// The controller is driven by `update` alone; its Wait band chain comes from its own committed state.
/// Every chain output is also recomputed from the oracle mean and the commit before its callback, and
/// complete callbacks compare the controller's chain after the update.
fn replay_rows(initial_commit: ([u32; 3], u32), rows: &[Row]) -> Result<Tally, String> {
    let mut tally = Tally { segments: segments(rows), ..Tally::default() };
    let initial = CameraInitialState {
        scalar: float(initial_commit.1),
        timer: 0.0,
        target: [float(initial_commit.0[0]), float(initial_commit.0[1]), float(initial_commit.0[2])],
        previous_mean: [0.0; 3],
        mean: [0.0; 3],
        mode: CameraMode::Initial,
        fsm: CameraFsm::Overlook,
    };
    let cold = || CameraController::new(config(), initial);
    for index in 0..rows.len() - 1 {
        // Callback k reads the pair committed by callback k-1 (the constructor-time pair for k = 1).
        let committed = match index {
            0 => committed_floats(initial_commit),
            _ => committed_floats(rows[index - 1].commit.expect("chain input has its committed setter")),
        };
        if let Some((pos, out)) = rows[index].chain {
            check_chain_output(&mut tally, rows[index].k, committed, pos, out)?;
        }
    }
    for segment in tally.segments.clone() {
        let len = segment.last - segment.first + 1;
        match segment.kind {
            Kind::Capped => tally.skipped_capped += len,
            Kind::Tail => tally.unverified_tail += len,
            Kind::Complete => {}
        }
        if segment.kind != Kind::Complete {
            continue;
        }
        let first = segment.first - 1;
        let mut controller = match first {
            0 => cold(),
            _ => {
                let commit = rows[first - 1].commit.expect("segment start has the previous committed setter");
                CameraController::from_source_state(config(), seed_from(&rows[first], commit, cold().source_state()))
            }
        };
        for index in first..segment.last {
            let row = &rows[index];
            if index > first {
                // Each callback starts from the oracle's entry state: the original's reciprocal estimate leaves the native
                // arithmetic a few bits away, and a replay that feeds its own state back would add those up.
                let commit = rows[index - 1].commit.expect("a complete callback has the previous committed setter");
                controller =
                    CameraController::from_source_state(config(), seed_from(row, commit, controller.source_state()));
            }
            let candidates: Vec<[f32; 3]> =
                row.candidates.iter().map(|c| [float(c[0]), float(c[1]), float(c[2])]).collect();
            controller
                .update(float(row.dt), CameraInput::default(), &candidates)
                .map_err(|error| format!("callback {}: {error}", row.k))?;
            compare(&mut tally, row, &rows[index + 1], &controller.source_state())?;
            if let Some((_, out)) = row.chain {
                check_native_chain(&mut tally, row.k, controller.last_wait_chain(), out)?;
            }
        }
    }
    Ok(tally)
}

fn committed_floats((target, scalar): ([u32; 3], u32)) -> ([f32; 3], f32) {
    ([float(target[0]), float(target[1]), float(target[2])], float(scalar))
}

/// Recompute one Wait band chain from the oracle mean and the commit before its callback.
fn check_chain_output(
    tally: &mut Tally,
    k: usize,
    committed: ([f32; 3], f32),
    pos: [u32; 3],
    out: [u32; 3],
) -> Result<(), String> {
    let mean = [float(pos[0]), float(pos[1]), float(pos[2])];
    let point = wait_band_point(&config(), committed, mean).map_err(|error| format!("callback {k}: {error}"))?;
    tally.chain_outputs += 1;
    for axis in 0..3 {
        check_float(tally, 1, k, "chain out (recomputed)", out[axis], point[axis].to_bits())?;
    }
    Ok(())
}

/// The controller's own Wait band chain after `update` must equal the oracle output.
fn check_native_chain(tally: &mut Tally, k: usize, point: Option<[f32; 3]>, out: [u32; 3]) -> Result<(), String> {
    let point = point.ok_or_else(|| format!("callback {k}: Wait band chain not computed"))?;
    for axis in 0..3 {
        check_float(tally, 1, k, "chain out (native update)", out[axis], point[axis].to_bits())?;
    }
    Ok(())
}

fn report(name: &str, tally: &Tally) {
    eprintln!(
        "{name}: callbacks compared Track={} Wait={} Overlook={}; words compared Track={} Wait={} Overlook={}; \
         chain checks={}; chain outputs={}; capped unverified={}; tail unverified={}; segments={:?}",
        tally.callbacks[0],
        tally.callbacks[1],
        tally.callbacks[2],
        tally.words[0],
        tally.words[1],
        tally.words[2],
        tally.chain_checks,
        tally.chain_outputs,
        tally.skipped_capped,
        tally.unverified_tail,
        tally.segments,
    );
}

fn seg(first: usize, last: usize, kind: Kind) -> Segment {
    Segment { first, last, kind }
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn camera_oracle_run04_matches_every_callback() {
    let tally = replay("camera-oracle-run04.tsv").unwrap_or_else(|mismatch| panic!("first mismatch: {mismatch}"));
    report("run04", &tally);
    assert_eq!(tally.segments, [seg(1, 2_999, Kind::Complete), seg(3_000, 3_000, Kind::Tail)]);
    assert_eq!(tally.skipped_capped, 0, "run 04 candidate lists are complete");
    assert_eq!(tally.unverified_tail, 1, "the last callback has no successor entry to compare against");
    assert_eq!(tally.callbacks.iter().sum::<usize>(), 2_999, "every callback after the first is compared");
    assert_eq!(tally.chain_checks, 776, "every Wait callback's chain pos is the mean");
    assert_eq!(tally.chain_outputs, 776, "every Wait chain output is reproduced");
}

/// Run 05 candidate capture is truncated at three nodes for callbacks 7276..=9393 (2118, all Overlook but
/// one). Those are unverified: only the complete segments on either side are compared, each seeded from its
/// own entry snapshot (the second from callback 9394's entry and callback 9393's committed pair).
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME); heavy 12459-callback replay, run with --ignored"]
fn camera_oracle_run05_matches_callbacks_with_complete_candidates() {
    let tally = replay("camera-oracle-run05.tsv").unwrap_or_else(|mismatch| panic!("first mismatch: {mismatch}"));
    report("run05", &tally);
    assert_eq!(
        tally.segments,
        [
            seg(1, 7_275, Kind::Complete),
            seg(7_276, 9_393, Kind::Capped),
            seg(9_394, 12_458, Kind::Complete),
            seg(12_459, 12_459, Kind::Tail),
        ]
    );
    assert_eq!(tally.skipped_capped, 2_118);
    assert_eq!(tally.unverified_tail, 1);
    assert_eq!(tally.callbacks.iter().sum::<usize>(), 10_340, "7275 + 3065 compared callbacks");
    assert_eq!(tally.chain_outputs, 4_026, "every Wait chain output is reproduced within the original's ulps");
}

/// Expected outputs are compared only: corrupting the oracle entry of callback 9395 (the output of 9394, the
/// first replayed callback after the capped block) must fail, as must corrupting 9394's own seed snapshot.
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn camera_oracle_run05_boundary_uses_entry_snapshot_only_as_input() {
    let (commit, rows) = load("camera-oracle-run05.tsv");
    replay_rows(commit, &rows).expect("pristine fixture replays");
    for (row, word) in [(9_395, 0x2c / 4), (9_394, 0x2c / 4)] {
        let (commit, mut rows) = load("camera-oracle-run05.tsv");
        rows[row - 1].owner.as_mut().unwrap()[word] ^= 0x0040_0000;
        replay_rows(commit, &rows).expect_err("a corrupted oracle word must be rejected");
    }
}

/// Corrupting a candidate of a complete callback must be rejected (the comparator sees the input).
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn camera_oracle_run04_rejects_corrupted_candidate() {
    let (commit, mut rows) = load("camera-oracle-run04.tsv");
    let row = rows.iter_mut().find(|row| row.k > 100 && !row.candidates.is_empty()).unwrap();
    row.candidates[0][0] ^= 0x0040_0000;
    replay_rows(commit, &rows).expect_err("a corrupted candidate must change the replayed state");
}

/// At `WindowConfig` 2 the original passes aspect 1.25, which only rescales the band's x.
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn wait_band_x_follows_the_canvas_aspect() {
    let (commit, _) = load("camera-oracle-run04.tsv");
    let committed = committed_floats(commit);
    let mean = [committed.0[0] + 120.0, committed.0[1] + 30.0, committed.0[2] - 60.0];
    let wide = CameraConfig { aspect: 1280.0f32 / 1024.0, ..config() };
    assert_eq!(wide.aspect.to_bits(), 0x3fa0_0000);
    assert_eq!(config().aspect.to_bits(), 0x3faa_aaab);
    let (narrow, wide) =
        (wait_band_point(&config(), committed, mean).unwrap(), wait_band_point(&wide, committed, mean).unwrap());
    assert_eq!(narrow[1].to_bits(), wide[1].to_bits());
    let ratio = wide[0] / narrow[0];
    assert!((ratio - 1.3333334 / 1.25).abs() < 1e-4, "{ratio}");
}
