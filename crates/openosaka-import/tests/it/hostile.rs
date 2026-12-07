//! Hostile inputs for the mod readers. A mod's files are untrusted: a reader refuses what is broken with its typed
//! error and never panics (the release profile aborts). Allocation checks count Rust allocations on the calling thread
//! only; native allocations and other threads are not measured.
//!
//! Each reader's test builds a valid file, damages it with the generators here (a cut, a flipped bit, a header field
//! that lies, a repeated or removed run of bytes, an edited glTF value) and checks that the result is either accepted
//! or refused. A case is generated from a fixed seed, so a run is reproducible and a failure prints the damage that
//! caused it (shrunk to the smallest), ready to become a hand-written regression case. `PROPTEST_CASES` overrides the
//! number of cases of every property, for a longer local run.
use crate::support::modpack::{Scratch, stored, tree_of, write_zip};
use openosaka_content::texture::MAX_DECODED_BYTES;
use openosaka_import::modpack;
use proptest::prelude::{BoxedStrategy, Just, Strategy, TestCaseError, any, prop, prop_assert, prop_oneof};
use proptest::sample::select;
use proptest::strategy::Union;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Debug;
use zip::CompressionMethod;

/// The ceiling for measured Rust allocations on the calling thread, equal to the runtime's decode budget.
pub(crate) const CEILING: usize = 512 << 20;
const _: () = assert!(CEILING as u64 == MAX_DECODED_BYTES);

/// Runs `property` on `cases` inputs of `strategy` (or `PROPTEST_CASES`), from a fixed seed and without a regression
/// file, and fails with the shrunk input on the first panic or error.
pub(crate) fn check<S: Strategy>(cases: u32, strategy: S, property: impl Fn(S::Value) -> Result<(), TestCaseError>)
where
    S::Value: Debug,
{
    let cases = if std::env::var_os("PROPTEST_CASES").is_some() { Config::default().cases } else { cases };
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let mut runner = TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    if let Err(failure) = runner.run(&strategy, property) {
        panic!("{failure}");
    }
}

/// One way of breaking a file. Positions are absolute and clamp to the file as it is when the damage is applied.
#[derive(Clone, Debug)]
pub(crate) enum Damage {
    /// Keep only the bytes before the position.
    Cut(usize),
    /// Flip one bit of a byte.
    Flip(usize, u8),
    /// Replace a byte.
    Set(usize, u8),
    /// Overwrite two bytes (little endian) with a value that is often a boundary.
    Put16(usize, u16),
    /// Overwrite four bytes with a value that is often a boundary; a length or count that lies, in either byte order.
    Put32 { at: usize, value: u32, big_endian: bool },
    /// Insert bytes.
    Insert(usize, Vec<u8>),
    /// Remove a run of bytes.
    Remove(usize, usize),
    /// Repeat a run of bytes right after itself (a repeated chunk or entry).
    Repeat(usize, usize),
    /// Add bytes at the end.
    Append(Vec<u8>),
}

/// A position in a file of `len` bytes: anywhere, near the start (where headers are) or near the end (footers).
fn position(len: usize) -> impl Strategy<Value = usize> {
    prop_oneof![
        2 => 0..len,
        2 => 0..len.min(48),
        1 => len.saturating_sub(32)..len,
    ]
}

fn edge16() -> impl Strategy<Value = u16> {
    prop_oneof![Just(0), Just(1), Just(u16::MAX), Just(1 << 15), 2u16..=64, any::<u16>()]
}

pub(crate) fn edge32() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(u32::MAX),
        Just(u32::MAX - 1),
        Just(1 << 31),
        Just((1 << 31) - 1),
        2u32..=64,
        any::<u32>()
    ]
}

fn damage(len: usize) -> impl Strategy<Value = Damage> {
    prop_oneof![
        2 => position(len).prop_map(Damage::Cut),
        2 => (position(len), 0u8..8).prop_map(|(at, bit)| Damage::Flip(at, bit)),
        2 => (position(len), any::<u8>()).prop_map(|(at, byte)| Damage::Set(at, byte)),
        2 => (position(len), edge16()).prop_map(|(at, value)| Damage::Put16(at, value)),
        4 => (position(len), edge32(), any::<bool>())
            .prop_map(|(at, value, big_endian)| Damage::Put32 { at, value, big_endian }),
        1 => (position(len), prop::collection::vec(any::<u8>(), 1..8)).prop_map(|(at, bytes)| Damage::Insert(at, bytes)),
        1 => (position(len), 1usize..16).prop_map(|(at, run)| Damage::Remove(at, run)),
        1 => (position(len), 1usize..64).prop_map(|(at, run)| Damage::Repeat(at, run)),
        1 => prop::collection::vec(any::<u8>(), 1..16).prop_map(Damage::Append),
    ]
}

/// One of `seeds` (its index) with one to four damages; see [`damaged`].
pub(crate) fn damages(seeds: &[Vec<u8>]) -> BoxedStrategy<(usize, Vec<Damage>)> {
    Union::new(
        seeds
            .iter()
            .enumerate()
            .map(|(index, seed)| (Just(index), prop::collection::vec(damage(seed.len()), 1..=4)).boxed()),
    )
    .boxed()
}

/// One of `seeds` (its index) and a length shorter than the seed: a prefix of the file.
pub(crate) fn cuts(seeds: &[Vec<u8>]) -> BoxedStrategy<(usize, usize)> {
    Union::new(seeds.iter().enumerate().map(|(index, seed)| (Just(index), 0..seed.len()).boxed())).boxed()
}

/// The seed of the case with its damages applied in order.
pub(crate) fn damaged(seeds: &[Vec<u8>], (index, damages): &(usize, Vec<Damage>)) -> Vec<u8> {
    let mut bytes = seeds[*index].clone();
    for damage in damages {
        let len = bytes.len();
        if len == 0 {
            if let Damage::Append(extra) = damage {
                bytes.extend_from_slice(extra);
            }
            continue;
        }
        let last = len - 1;
        match damage {
            Damage::Cut(at) => bytes.truncate((*at).min(last)),
            Damage::Flip(at, bit) => bytes[(*at).min(last)] ^= 1 << (bit % 8),
            Damage::Set(at, byte) => bytes[(*at).min(last)] = *byte,
            Damage::Put16(at, value) => overwrite(&mut bytes, *at, &value.to_le_bytes()),
            Damage::Put32 { at, value, big_endian } => {
                let raw = if *big_endian { value.to_be_bytes() } else { value.to_le_bytes() };
                overwrite(&mut bytes, *at, &raw);
            }
            Damage::Insert(at, extra) => {
                bytes.splice((*at).min(last)..(*at).min(last), extra.iter().copied());
            }
            Damage::Remove(at, run) => {
                let at = (*at).min(last);
                bytes.drain(at..(at + run).min(len));
            }
            Damage::Repeat(at, run) => {
                let at = (*at).min(last);
                let again = bytes[at..(at + run).min(len)].to_vec();
                bytes.splice(at..at, again);
            }
            Damage::Append(extra) => bytes.extend_from_slice(extra),
        }
    }
    bytes
}

/// `raw` written at `at` (cut short at the end of the file).
fn overwrite(bytes: &mut [u8], at: usize, raw: &[u8]) {
    let at = at.min(bytes.len() - 1);
    let end = (at + raw.len()).min(bytes.len());
    bytes[at..end].copy_from_slice(&raw[..end - at]);
}

/// One edit of a glTF document: a value replaced, or a key or element removed, at a JSON pointer.
#[derive(Clone, Debug)]
pub(crate) enum Edit {
    /// The value at the pointer becomes this.
    Set(String, Value),
    /// The key or array element at the pointer goes away.
    Remove(String),
}

/// The JSON pointer of every value under `value` (the root excluded).
fn pointers(value: &Value) -> Vec<String> {
    fn walk(value: &Value, at: &str, found: &mut Vec<String>) {
        let children: Vec<(String, &Value)> = match value {
            Value::Object(map) => {
                map.iter().map(|(key, child)| (key.replace('~', "~0").replace('/', "~1"), child)).collect()
            }
            Value::Array(items) => items.iter().enumerate().map(|(index, child)| (index.to_string(), child)).collect(),
            _ => return,
        };
        for (token, child) in children {
            let pointer = format!("{at}/{token}");
            found.push(pointer.clone());
            walk(child, &pointer, found);
        }
    }
    let mut found = Vec::new();
    walk(value, "", &mut found);
    found
}

/// A value to put where another was: the degenerate numbers of a count, offset or index, and the wrong types.
fn replacement() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => select(vec![
            json!(null),
            json!(true),
            json!(0),
            json!(1),
            json!(-1),
            json!(2),
            json!(3),
            json!(u64::MAX),
            json!(1u64 << 40),
            json!(i64::MIN),
            json!(65_536),
            json!(1e300),
            json!(-0.5),
            json!(""),
            json!("x"),
            json!([]),
            json!({}),
            json!([0]),
            json!([u64::MAX]),
        ]),
        2 => (0u64..130).prop_map(Value::from),
        1 => (-1e9f64..1e9).prop_map(|number| json!(number)),
    ]
}

/// One of `docs` (its index) with one to three edits at pointers of it; see [`edited`].
pub(crate) fn edit_cases(docs: &[Value]) -> BoxedStrategy<(usize, Vec<Edit>)> {
    Union::new(docs.iter().enumerate().map(|(index, doc)| {
        let pointers = pointers(doc);
        let edit = prop_oneof![
            3 => (select(pointers.clone()), replacement()).prop_map(|(pointer, value)| Edit::Set(pointer, value)),
            1 => select(pointers).prop_map(Edit::Remove),
        ];
        (Just(index), prop::collection::vec(edit, 1..=3)).boxed()
    }))
    .boxed()
}

/// The document of the case with its edits applied in order; an edit whose pointer an earlier one removed does nothing.
pub(crate) fn edited(docs: &[Value], (index, edits): &(usize, Vec<Edit>)) -> Value {
    let mut json = docs[*index].clone();
    for edit in edits {
        match edit {
            Edit::Set(pointer, value) => {
                if let Some(slot) = json.pointer_mut(pointer) {
                    *slot = value.clone();
                }
            }
            Edit::Remove(pointer) => {
                let Some((parent, token)) = pointer.rsplit_once('/') else { continue };
                match json.pointer_mut(parent) {
                    Some(Value::Object(map)) => {
                        map.remove(&token.replace("~1", "/").replace("~0", "~"));
                    }
                    Some(Value::Array(items)) => {
                        if let Ok(index) = token.parse::<usize>()
                            && index < items.len()
                        {
                            items.remove(index);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    json
}

thread_local! {
    /// Bytes this thread holds live, relative to the start of the current [`peak_bytes`] measurement. Signed: a block
    /// freed here but allocated before the measurement goes below zero. Const-initialised cells with no destructor
    /// never allocate, which is what lets the allocator below use them.
    static LIVE: Cell<isize> = const { Cell::new(0) };
    /// The highest [`LIVE`] reached.
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn grow(size: usize) {
    let size = isize::try_from(size).unwrap_or(isize::MAX);
    LIVE.with(|live| {
        let now = live.get().saturating_add(size);
        live.set(now);
        PEAK.with(|peak| peak.set(peak.get().max(now)));
    });
}

fn shrink(size: usize) {
    let size = isize::try_from(size).unwrap_or(isize::MAX);
    LIVE.with(|live| live.set(live.get().saturating_sub(size)));
}

/// The system allocator, counting each thread's live bytes for [`peak_bytes`].
struct Counting;

// SAFETY: every method forwards to `System` with the layout and pointer it was given, so the `GlobalAlloc` contract
// is `System`'s; the counters are const thread-local cells that never allocate, so counting cannot re-enter this
// allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`, which `System` shares.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            grow(layout.size());
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`, which `System` shares.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            grow(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller passes a pointer this allocator returned for `layout`, and every one came from `System`.
        unsafe { System.dealloc(pointer, layout) };
        shrink(layout.size());
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller passes a pointer this allocator returned for `layout` and a valid `new_size`.
        let moved = unsafe { System.realloc(pointer, layout, new_size) };
        if !moved.is_null() {
            shrink(layout.size());
            grow(new_size);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// `work`'s result and peak live bytes allocated through Rust's global allocator on the calling thread.
pub(crate) fn peak_bytes<R>(work: impl FnOnce() -> R) -> (R, usize) {
    LIVE.with(|live| live.set(0));
    PEAK.with(|peak| peak.set(0));
    let result = work();
    (result, usize::try_from(PEAK.with(Cell::get)).unwrap_or(0))
}

/// Fails the case when measured calling-thread Rust allocations exceed [`CEILING`].
pub(crate) fn within_ceiling(peak: usize) -> Result<(), TestCaseError> {
    prop_assert!(
        peak <= CEILING,
        "the reader held {peak} Rust-allocated bytes on this thread, past the {CEILING}-byte ceiling"
    );
    Ok(())
}

/// A stored zip and a deflated one of a mod: a manifest, a sound and a texture of the same repeated bytes.
fn zip_seeds(scratch: &Scratch) -> Vec<Vec<u8>> {
    let path = scratch.root.join("seed.zip");
    let manifest = crate::support::modpack::mod_toml("hostile");
    let filler = [7u8; 600];
    let entries: [(&str, &[u8]); 3] =
        [("mod.toml", manifest.as_bytes()), ("sounds/beep.wav", &filler), ("textures/wall.png", &filler)];
    stored(&path, &entries);
    let plain = std::fs::read(&path).expect("read stored zip");
    write_zip(&path, &entries, CompressionMethod::Deflated);
    vec![plain, std::fs::read(&path).expect("read deflated zip")]
}

#[test]
fn a_damaged_zip_is_refused_or_installed_without_panicking() {
    let scratch = Scratch::new("zip-hostile");
    let seeds = zip_seeds(&scratch);
    let archive = scratch.src("hostile.zip");
    // The content directory does not exist: an archive that gets past the source checks is refused when it is built,
    // which is all the readers under test need.
    let content = scratch.root.join("no-content");
    let add = |bytes: &[u8]| {
        let _ = std::fs::remove_dir_all(scratch.mods());
        std::fs::create_dir_all(archive.parent().expect("parent")).expect("create dirs");
        std::fs::write(&archive, bytes).expect("write archive");
        peak_bytes(|| modpack::add(&content, &scratch.mods(), &archive))
    };
    for seed in &seeds {
        let message = add(seed).0.expect_err("there is no content to build against").to_string();
        assert!(message.contains("base content"), "the seed must pass the source checks: {message}");
    }
    check(512, damages(&seeds), |case| {
        let (result, peak) = add(&damaged(&seeds, &case));
        within_ceiling(peak)?;
        if result.is_err() {
            // `.lock` is the writer's lock file; it stays by design.
            let mut left = tree_of(&scratch.mods());
            left.remove(".lock");
            prop_assert!(left.is_empty(), "a refused mod left {:?} behind", left.keys().collect::<Vec<_>>());
        }
        Ok(())
    });
}
