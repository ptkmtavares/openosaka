//! The run stage allocates nothing in steady state: after a pick or a script has run once, running it again does not
//! touch the heap (the Luau VM's own allocations count, as they go through the global allocator).
use crate::action_table::{KEYS, ORIGIN_NAMES};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, Command, expand_script_into};
use openosaka_sim::choice::{Facts, pick, replace};
use openosaka_sim::layer::Layers;
use openosaka_sim::supplier::{History, Needs};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Whether the calling thread's allocations are being counted.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    /// Allocations the calling thread made while counting.
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

/// The system allocator that counts the allocations of the thread that asked it to.
struct Counting;

fn note() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNT.try_with(|count| count.set(count.get() + 1));
    }
}

// SAFETY: every method forwards to `System` with the layout and pointer it was given, so the `GlobalAlloc` contract is
// `System`'s; the counters are thread-local `Cell`s of plain integers that never allocate, so counting cannot re-enter
// this allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller passes a pointer this allocator returned for `layout`, and every one came from `System`.
        unsafe { System.dealloc(pointer, layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: the caller passes a pointer this allocator returned for `layout` and a valid `new_size`.
        unsafe { System.realloc(pointer, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations the calling thread makes while `work` runs.
fn allocations(work: impl FnOnce()) -> u64 {
    COUNT.with(|count| count.set(0));
    COUNTING.with(|counting| counting.set(true));
    work();
    COUNTING.with(|counting| counting.set(false));
    COUNT.with(Cell::get)
}

/// The layer sets played: the original alone, and all of them (the default preset), whose records and branches only it runs.
const LAYERS: [Layers; 2] = [Layers::ORIGINAL, Layers::ALL];
/// The keys the histories of the pick test end in, besides an empty history: the ones the choices of the rules compare.
const LATEST_KEYS: [&str; 6] = ["sleeping", "chair", "hechyo", "hiji", "roll", "stand"];

/// Draws a script or a pick takes before the measured run: the first ones build the API tables and grow the stacks.
const WARM_RUNS: u64 = 3;
/// Runs after the warm-up, each with another seed, so the scripts take their different arms.
const MEASURED_RUNS: u64 = 400;

#[test]
fn a_script_allocates_nothing_once_the_vm_has_run_one() {
    let origins: Vec<ActionOrigin<'static>> = ORIGIN_NAMES
        .iter()
        .map(|&action_name| ActionOrigin { action_name, stored_origin: [1.0, 2.0, 3.0], clip_period: None })
        .collect();
    let rules = crate::support::rules();
    let mut out: Vec<Command> = Vec::with_capacity(64);
    for (layers, key) in LAYERS.into_iter().flat_map(|layers| KEYS.into_iter().map(move |key| (layers, key))) {
        for (sleeping, in_nightwear, kotatsu_active) in [(false, false, false), (true, true, true)] {
            let actor = Actor { sleeping, in_nightwear, kotatsu_active, layers, rules, action_origins: &origins };
            let mut run = |seed: u64| {
                out.clear();
                let mut rng = Rng::new(seed as u32);
                expand_script_into(key, &actor, &mut rng, &mut out).expect("the script runs");
            };
            for seed in 0..WARM_RUNS {
                run(seed);
            }
            let allocated = allocations(|| (WARM_RUNS..WARM_RUNS + MEASURED_RUNS).for_each(&mut run));
            assert_eq!(
                allocated, 0,
                "`{key}` allocated in {MEASURED_RUNS} warm runs ({layers:?} {sleeping} {kotatsu_active})"
            );
        }
    }
}

#[test]
fn a_pick_allocates_nothing_once_the_vm_has_run_one() {
    let rules = crate::support::rules();
    // One history per latest key, and an empty one: a run reads the one its seed selects, so `latest` varies between runs.
    let histories: Vec<History> = std::iter::once(History::default())
        .chain(LATEST_KEYS.iter().map(|key| {
            let mut history = History::with_capacity(8);
            history.append(*key);
            history
        }))
        .collect();
    for (layers, hour) in LAYERS.into_iter().flat_map(|layers| [3, 12, 22].map(move |hour| (layers, hour))) {
        let facts: Vec<Facts<'_>> = histories
            .iter()
            .map(|history| Facts {
                layers,
                offline: false,
                sleeping: false,
                in_nightwear: false,
                hour,
                needs: Needs::default(),
                context_flag: false,
                offers_suppressed: false,
                balance: 1000,
                candidate_registry: &[],
                chiyo_mimi: None,
                active: &|_| true,
                history,
            })
            .collect();
        let mut run = |seed: u64| {
            let facts = &facts[seed as usize % facts.len()];
            let mut rng = Rng::new(seed as u32);
            pick(rules, rules.fallback(), facts, &mut rng).expect("the fallback picks");
            pick(rules, rules.supplier_awake(), facts, &mut rng).expect("the awake supplier picks");
            pick(rules, rules.supplier_asleep(), facts, &mut rng).expect("the asleep supplier picks");
            replace(rules, rules.second_supplier(), "milk", facts, &mut rng).expect("the replacement runs");
        };
        for seed in 0..WARM_RUNS {
            run(seed);
        }
        let allocated = allocations(|| (WARM_RUNS..WARM_RUNS + MEASURED_RUNS).for_each(&mut run));
        assert_eq!(allocated, 0, "a pick allocated in {MEASURED_RUNS} warm runs at hour {hour} ({layers:?})");
    }
}
