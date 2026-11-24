//! Regression of the camera Manual container and its input gate against the live Manual captures, to within the last bits
//! that the original's reciprocal estimate leaves (`openosaka_testkit::close_at_unit_scale`; integer words are exact).
//!
//! Each fixture `<run>.tsv` (under `$OPENOSAKA_RUNTIME/camera-manual-20261009-01/fixtures`) is derived
//! from the raw WineDbg JSONL. Per wrapper callback it lists the dt, the wrapper flag, the
//! mouse and keyboard reads (`left:shift:dx:dy:wheel`), the candidate list, and the owner and state words at
//! entry. The controller is fed those inputs from the entry words of every callback, and after it its state is compared with
//! the entry words of the next callback: owner, timers, FSM indices, the committed pair (`A+0x2ac`/`A+0x2b8`),
//! and the Manual radius (`M+0x18`). Capped candidate lists cannot be replayed exactly; those callbacks are
//! skipped and the controller is re-seeded from the next callback's entry, as in the Auto oracle test.

use openosaka_testkit::runtime;

use openosaka_scene::camera::{
    CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMode, CameraSourceState,
};

const FIXTURE_DIR: &str = "camera-manual-20261009-01/fixtures";

/// Every derived Manual capture. Runs 00, 01, 02, 05 and 06 were failed or unparsed attempts and have no fixture.
const RUNS: [&str; 10] = [
    "03-explore-mouse.tsv",
    "04-diag-input.tsv",
    "07-manual-cfg1-vec.tsv",
    "08-manual-cfg1-full.tsv",
    "09-right-middle.tsv",
    "10-manual-cfg0.tsv",
    "11-natural-watch.tsv",
    "12-scalar-control.tsv",
    "13-vertical-middle.tsv",
    "14-rshift.tsv",
];

/// Steady-state camera configuration, as in `camera_oracle.rs`; the Manual captures run the same projection.
fn config(auto_enabled: bool) -> CameraConfig {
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
        auto_enabled,
    }
}

/// One wrapper callback (`k` is 1-based) with raw dwords from the derived fixture.
struct Row {
    k: usize,
    dt: u32,
    input: CameraInput,
    candidates: Vec<[u32; 3]>,
    capped: bool,
    owner: Option<Vec<u32>>,
    mode: u32,
    /// Byte `A+0x30c` (CameraMode p). The source stores one byte over the `0xbaadf0` allocation sentinel.
    enable: u32,
    /// Byte `A+0x37c` (forced Auto), one byte over the same sentinel.
    override_byte: u32,
    timer: u32,
    cur_index: u32,
    req_index: u32,
    cur: Option<Vec<u32>>,
    commit: ([u32; 3], u32),
    radius: u32,
}

#[derive(Default)]
struct Tally {
    callbacks: [usize; 3],
    words: [usize; 3],
    skipped_capped: usize,
    orbit: usize,
    shift_scalar: usize,
    wheel: usize,
    idle: usize,
    commits: usize,
    /// Callbacks compared on wrapper words alone (before the first Automatic update).
    wrapper_only: usize,
    radius_changes: usize,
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

fn commit_pair(text: &str) -> ([u32; 3], u32) {
    let (p, s) = text.split_once('/').expect("commit pair");
    (triple(&words(p, 3)), hex(s))
}

fn parse_input(text: &str) -> CameraInput {
    let fields: Vec<i64> = text.split(':').map(|field| field.parse().expect("input field")).collect();
    assert_eq!(fields.len(), 5, "input fields in {text}");
    CameraInput {
        flag: false,
        left_button: fields[0] != 0,
        shift: fields[1] != 0,
        mouse_dx: fields[2] as i32,
        mouse_dy: fields[3] as i32,
        wheel: fields[4] as i32,
    }
}

fn parse_row(line: &str) -> Row {
    let t: Vec<&str> = line.split(' ').collect();
    assert_eq!(t.len(), 16, "fixture row columns: {line}");
    let candidates =
        if t[4] == "-" { Vec::new() } else { t[4].split(';').map(|node| triple(&words(node, 3))).collect() };
    let input = parse_input(t[3]);
    Row {
        k: t[0].parse().expect("callback index"),
        dt: hex(t[1]),
        input: CameraInput { flag: (hex(t[2]) & 0xff) != 0, ..input },
        candidates,
        capped: t[5] == "1",
        owner: optional_words(t[6], 32),
        mode: hex(t[7]),
        enable: hex(t[8]) & 0xff,
        override_byte: hex(t[9]) & 0xff,
        timer: hex(t[10]),
        cur_index: hex(t[11]),
        req_index: hex(t[12]),
        cur: optional_words(t[13], 38),
        commit: commit_pair(t[14]),
        radius: hex(t[15]),
    }
}

/// Parse a fixture; returns the constructor-time committed pair, the CameraMode flag, and the rows.
fn load(name: &str) -> (([u32; 3], u32), bool, Vec<Row>) {
    let path = runtime().join(FIXTURE_DIR).join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("camera manual fixture {}: {error}", path.display()));
    let mut initial = None;
    let mut cameramode = None;
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(pair) = line.strip_prefix("# initial_commit ") {
            initial = Some(commit_pair(pair));
        } else if let Some(digit) = line.strip_prefix("# cameramode ") {
            cameramode = Some(digit.parse::<u32>().expect("cameramode digit"));
        } else if !line.starts_with('#') && !line.is_empty() {
            rows.push(parse_row(line));
        }
    }
    let initial = initial.expect("fixture initial_commit header");
    let cameramode = cameramode.expect("fixture cameramode header");
    assert!(cameramode <= 1, "unmeasured CameraMode {cameramode}");
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row.k, index + 1, "fixture callbacks are consecutive");
        assert_eq!(row.enable, cameramode, "A+0x30c byte equals the CameraMode digit at callback {}", row.k);
    }
    (initial, cameramode == 1, rows)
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

fn vec_floats(words: [u32; 3]) -> [f32; 3] {
    words.map(float)
}

/// Record one compared word. `expected` is the fixture or contract value, `actual` the native value.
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

/// Seed a controller from the entry words of `next` (callback k+1) and the committed pair of callback k.
/// Inactive-state timers are not dumped and are carried from `carry`.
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
        committed_target: vec_floats(commit.0),
        committed_scalar: float(commit.1),
        timer: float(next.timer),
        mode: source_mode(next.mode),
        fsm,
        requested: source_fsm(next.req_index),
        manual_radius: float(next.radius),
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

/// Wrapper words only, for callbacks before the first Automatic update: the owner and FSM state objects
/// are not created then (`cur_index` stays -1 and the owner dump is absent). Checks the mode, override
/// byte, return timer, Manual radius, and the committed pair written by callback `row.k`.
fn compare_wrapper(tally: &mut Tally, row: &Row, next: &Row, native: &CameraSourceState) -> Result<(), String> {
    let k = row.k;
    check(tally, 0, k + 1, "A+0x310 mode", next.mode, mode_word(native.mode))?;
    check(tally, 0, k + 1, "A+0x37c override", 0, next.override_byte)?;
    check_float(tally, 0, k + 1, "A+0x3d8 timer", next.timer, native.timer.to_bits())?;
    check_float(tally, 0, k + 1, "M+0x18 radius", next.radius, native.manual_radius.to_bits())?;
    if next.radius != row.radius {
        tally.radius_changes += 1;
    }
    for axis in 0..3 {
        check_float(tally, 0, k, "committed target", row.commit.0[axis], native.committed_target[axis].to_bits())?;
    }
    check_float(tally, 0, k, "committed scalar", row.commit.1, native.committed_scalar.to_bits())?;
    tally.commits += 1;
    tally.wrapper_only += 1;
    Ok(())
}

/// Compare the native state after callback `row.k` with the entry words of `next` (k+1), and the committed
/// pair and Manual radius written by callback `row.k`.
fn compare(tally: &mut Tally, row: &Row, next: &Row, native: &CameraSourceState) -> Result<(), String> {
    let k = row.k;
    let state = next.cur_index as usize;
    let owner = next.owner.as_ref().expect("compared callback has owner words");
    let cur = next.cur.as_ref().expect("compared callback has state words");
    let fsm = source_fsm(next.cur_index);

    // Owner outputs and counts (B+0x20..0x54). The Manual path never writes these.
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
    for (name, offset, expected) in [
        ("B+0x58 maxV0", 0x58, 0x3fcc_cccd),
        ("B+0x5c maxV1", 0x5c, 0x3f80_0000),
        ("B+0x60 timerC0", 0x60, 0x42c8_0000),
        ("B+0x64 timerC1", 0x64, 0x453b_8000),
    ] {
        check(tally, state, k + 1, name, expected, owner[offset / 4])?;
    }
    check(tally, state, k + 1, "B+0x68 override byte", 0, owner[0x68 / 4] & 0xff)?;

    // Wrapper words, FSM indices, the Manual radius, and the committed pair.
    check(tally, state, k + 1, "A+0x310 mode", next.mode, mode_word(native.mode))?;
    check(tally, state, k + 1, "A+0x37c override", 0, next.override_byte)?;
    check_float(tally, state, k + 1, "A+0x3d8 timer", next.timer, native.timer.to_bits())?;
    check(tally, state, k + 1, "F+8 current index", next.cur_index, fsm_word(native.fsm))?;
    check(tally, state, k + 1, "F+4 requested index", next.req_index, fsm_word(native.requested))?;
    check_float(tally, state, k + 1, "M+0x18 radius", next.radius, native.manual_radius.to_bits())?;
    if next.radius != row.radius {
        tally.radius_changes += 1;
    }
    for axis in 0..3 {
        check_float(tally, state, k, "committed target", row.commit.0[axis], native.committed_target[axis].to_bits())?;
    }
    check_float(tally, state, k, "committed scalar", row.commit.1, native.committed_scalar.to_bits())?;
    tally.commits += 1;

    // Active state: timers from the state object; constant words are the contract constructor literals.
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
        }
        CameraFsm::Overlook => {
            check_float(tally, state, k + 1, "O+0x24 timer", cur[0x24 / 4], native.overlook_timer.to_bits())?;
        }
        CameraFsm::Wait => {
            let flag_word = cur[0x24 / 4];
            check(tally, state, k + 1, "W+0x24 sentinel bytes", 0xbaad_f000, flag_word & 0xffff_ff00)?;
            check(tally, state, k + 1, "W+0x24 flag byte", flag_word & 0xff, native.wait_flag as u32)?;
            check_float(tally, state, k + 1, "W+0x28 speed timer", cur[0x28 / 4], native.wait_speed_timer.to_bits())?;
            check_float(tally, state, k + 1, "W+0x2c count timer", cur[0x2c / 4], native.wait_count_timer.to_bits())?;
            check_float(tally, state, k + 1, "W+0x30 expiry", cur[0x30 / 4], native.wait_expiry.to_bits())?;
        }
    }
    tally.callbacks[state] += 1;
    Ok(())
}

/// Classify the callback by the input path of `0040cbc0` that it takes when Manual is selected.
fn count_path(tally: &mut Tally, input: CameraInput) {
    if input.flag && input.left_button && (input.mouse_dx != 0 || input.mouse_dy != 0) {
        if input.shift {
            tally.shift_scalar += 1;
        } else {
            tally.orbit += 1;
        }
    } else if input.wheel != 0 {
        tally.wheel += 1;
    } else {
        tally.idle += 1;
    }
}

/// Replay one fixture. Returns the tally, or the first mismatch.
fn replay(name: &str) -> Result<Tally, String> {
    let (initial_commit, auto_enabled, rows) = load(name);
    let mut tally = Tally::default();
    let initial = CameraInitialState {
        scalar: float(initial_commit.1),
        timer: 0.0,
        target: vec_floats(initial_commit.0),
        previous_mean: [0.0; 3],
        mean: [0.0; 3],
        mode: CameraMode::Initial,
        fsm: CameraFsm::Overlook,
    };
    let mut controller = CameraController::new(config(auto_enabled), initial);
    let mut carry = controller.source_state();
    for index in 0..rows.len() - 1 {
        let row = &rows[index];
        let next = &rows[index + 1];
        if row.capped {
            // Candidate list longer than the recorded nodes: skip this update and re-seed at callback k+1.
            tally.skipped_capped += 1;
            controller = CameraController::from_source_state(config(auto_enabled), seed_from(next, row.commit, carry));
            carry = controller.source_state();
            continue;
        }
        count_path(&mut tally, row.input);
        if index > 0 && row.owner.is_some() {
            // Each callback starts from the entry words: the original's reciprocal estimate leaves the native
            // arithmetic a few bits away, and a replay that feeds its own state back would add those up.
            controller = CameraController::from_source_state(
                config(auto_enabled),
                seed_from(row, rows[index - 1].commit, carry),
            );
        }
        let candidates: Vec<[f32; 3]> = row.candidates.iter().map(|c| vec_floats(*c)).collect();
        controller
            .update(float(row.dt), row.input, &candidates)
            .map_err(|error| format!("callback {}: {error}", row.k))?;
        let native = controller.source_state();
        if next.owner.is_none() {
            compare_wrapper(&mut tally, row, next, &native)?;
        } else {
            compare(&mut tally, row, next, &native)?;
        }
        carry = native;
    }
    Ok(tally)
}

fn report(name: &str, tally: &Tally) {
    eprintln!(
        "{name}: callbacks Track={} Wait={} Overlook={} (wrapper-only={}); words Track={} Wait={} Overlook={}; \
         commits={} radius changes={}; paths orbit={} shift={} wheel={} idle={}; capped skipped={}",
        tally.callbacks[0],
        tally.callbacks[1],
        tally.callbacks[2],
        tally.wrapper_only,
        tally.words[0],
        tally.words[1],
        tally.words[2],
        tally.commits,
        tally.radius_changes,
        tally.orbit,
        tally.shift_scalar,
        tally.wheel,
        tally.idle,
        tally.skipped_capped,
    );
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn camera_manual_captures_match_every_callback() {
    let mut totals = Tally::default();
    for name in RUNS {
        let tally = replay(name).unwrap_or_else(|mismatch| panic!("{name}: first mismatch: {mismatch}"));
        report(name, &tally);
        totals.orbit += tally.orbit;
        totals.shift_scalar += tally.shift_scalar;
        totals.wheel += tally.wheel;
        totals.radius_changes += tally.radius_changes;
    }
    // The drag orbit, Shift scalar, and wheel paths must each be exercised by the captures.
    assert!(totals.orbit > 0, "no Manual orbit callback in the captures");
    assert!(totals.shift_scalar > 0, "no Shift scalar callback in the captures");
    assert!(totals.wheel > 0, "no wheel callback in the captures");
}
