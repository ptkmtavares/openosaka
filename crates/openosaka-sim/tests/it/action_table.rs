//! The action scripts of `expand_script` are data (`action/table.rs`) run by one small interpreter. This module is the
//! regression gate of that table: a fixed sweep of every script key over seeded pseudo-random states (flags, origin
//! tables with missing, duplicate, shuffled and non-finite entries, RNG seeds) plus the draws on both sides of every
//! threshold at each draw position, digested to one FNV-1a value per key. The recorded digests come from the
//! hand-expanded `match` the table replaced (it was compared with the table interpreter on 6.6 million states and
//! every draw at every position before it was deleted).
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, Command, ExpansionError, expand_script};

/// Every key of `SCRIPTS` (`action/table.rs`): the keys of the original's dispatch `00445990`.
pub(crate) const KEYS: [&str; 37] = [
    "stand",
    "wash",
    "hiji",
    "hechyo",
    "senti",
    "dance",
    "box",
    "roll",
    "chair",
    "eat",
    "furo",
    "punchingBag",
    "bodyBlade",
    "lightSaber",
    "bodyVibrator",
    "bodyVac",
    "domohornWinkle",
    "teleporter",
    "senpuki",
    "milk",
    "iceCream",
    "otama",
    "segway",
    "kotatsu",
    "papaMakura",
    "japanet",
    "japanet_ed",
    "change",
    "sleep",
    "resleep",
    "wakeup",
    "sleeping",
    "sleepingmove",
    "osageChiyo",
    "halfsleeping",
    "houchou",
    "conga",
];

/// Keys outside the dispatch: they expand to nothing and consume no draw.
const OTHER_KEYS: [&str; 4] = ["", "not-a-source-script", "Stand", "stand "];

/// Every action object a script looks up (`Target::Origin` and `Step::AtOrigin` in `action/table.rs`).
const ORIGIN_NAMES: [&str; 33] = [
    "roll00",
    "chairDown00",
    "chairRideOn00",
    "doorOut00",
    "punchingBagP03",
    "punchingBag04",
    "bodyBladeHandleP01",
    "bodyBladeReleaseP00",
    "lightSaberHandle00",
    "lightSaberReleaseP00",
    "bodyVibratorOn00",
    "bodyVacHandle00",
    "bodyVac00",
    "bodyVacReleaseP00",
    "domohornHandle00",
    "domohornReleaseP00",
    "teleporterHandle00",
    "teleporter01",
    "teleporter00",
    "teleporter02",
    "teleporterReleaseP00",
    "senpukiOn00",
    "reizoukoOn00",
    "eatDown00",
    "segwayOn01",
    "segwayOn00",
    "segwayOffPP02",
    "kotatsuIn00",
    "tvDown00",
    "sleepIn",
    "osageChiyoOff00",
    "sleepInSleep00",
    "congaOn00",
];

/// Origin names a state can carry besides the ones a script looks up: they must never be used.
const UNUSED_ORIGIN_NAMES: [&str; 2] = ["unused00", "doorOut01"];

/// Histories of the actor's selected-key list: `expand_script` does not read it, a state still varies it.
const HISTORIES: [&str; 3] = ["chair", "roll", "stand"];

/// Origin coordinates that formatting and comparing treat specially.
const SPECIAL_COORDINATES: [f32; 8] =
    [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN_POSITIVE, 1.0e-45];

/// The most draws one script makes (`houchou`: two destinations of two draws each; `furo`: four tests).
const POSITIONS: usize = 4;

/// RNG seeds per key and flag combination of the origin-name search: enough to reach every branch of every script.
const ORIGIN_SEARCH_SEEDS: u32 = 500;

/// Inverse of the LCG multiplier modulo 2^32, and the LCG increment: the seed that makes the draw at a position known.
const LCG_MULTIPLIER_INVERSE: u32 = 0xb9b3_3155;
const LCG_INCREMENT: u32 = 0x0026_9ec3;

/// The binary32 reciprocal that normalizes a 15-bit draw (`RNG_SCALE`).
const NORMALIZE: f32 = f32::from_bits(0x3800_0100);

/// Largest 15-bit draw.
const MAX_DRAW: u16 = 0x7fff;

/// SplitMix64: a fixed, seeded stream of pseudo-random numbers.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn coordinate(&mut self) -> f32 {
        if self.below(8) == 0 {
            SPECIAL_COORDINATES[self.below(SPECIAL_COORDINATES.len())]
        } else {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32 * 2000.0 - 1000.0
        }
    }
}

/// Every input `expand_script` reads (the key, the actor's flags and origin table, the RNG state) and the ones it
/// does not (`sleepiness`, the history), which the sweep varies as well.
#[derive(Debug)]
struct State {
    key_index: usize,
    key: &'static str,
    sleeping: bool,
    sleepiness: f32,
    in_nightwear: bool,
    latest_history: Option<&'static str>,
    kotatsu_active: bool,
    origins: Vec<ActionOrigin<'static>>,
    seed: u32,
}

impl State {
    fn random(stream: &mut Stream, key_index: usize, key: &'static str) -> Self {
        let mut origins = Vec::new();
        // One state in 32 has no origin at all, the others miss each script origin one time in 16: both the error
        // path and the full path are common.
        let none = stream.below(32) == 0;
        for name in ORIGIN_NAMES.iter().chain(&UNUSED_ORIGIN_NAMES) {
            if none || stream.below(16) == 0 {
                continue;
            }
            let copies = 1 + usize::from(stream.below(16) == 0);
            // A duplicate carries other values: the first entry of a name wins.
            for _ in 0..copies {
                let stored_origin = [stream.coordinate(), stream.coordinate(), stream.coordinate()];
                origins.push(ActionOrigin { action_name: name, stored_origin });
            }
        }
        // The lookup is by name, not by position.
        for index in (1..origins.len()).rev() {
            origins.swap(index, stream.below(index + 1));
        }
        let history = stream.below(HISTORIES.len() + 1);
        Self {
            key_index,
            key,
            sleeping: stream.below(2) == 0,
            sleepiness: stream.coordinate(),
            in_nightwear: stream.below(2) == 0,
            latest_history: HISTORIES.get(history).copied(),
            kotatsu_active: stream.below(2) == 0,
            origins,
            seed: stream.next() as u32,
        }
    }

    /// The same state with the draw at `position` fixed to `draw` (the 16 low state bits stay random).
    fn with_draw(mut self, stream: &mut Stream, position: usize, draw: u16) -> Self {
        let mut seed = (u32::from(draw) << 16) | (stream.next() as u32 & 0xffff);
        for _ in 0..=position {
            seed = seed.wrapping_sub(LCG_INCREMENT).wrapping_mul(LCG_MULTIPLIER_INVERSE);
        }
        self.seed = seed;
        let mut rng = Rng::new(seed);
        for _ in 0..position {
            rng.next_u15();
        }
        assert_eq!(rng.next_u15(), draw, "seed construction");
        self
    }

    fn actor(&self) -> Actor<'_> {
        Actor {
            sleeping: self.sleeping,
            sleepiness: self.sleepiness,
            in_nightwear: self.in_nightwear,
            latest_history: self.latest_history,
            kotatsu_active: self.kotatsu_active,
            hidden_content: false,
            action_origins: &self.origins,
        }
    }
}

/// Visits, for every key: `random` seeded random states, then every draw of `draws` at every position of a script
/// (the draw of that position is fixed, the rest of the state is random).
fn sweep(stream_seed: u64, random: usize, draws: &[u16], mut visit: impl FnMut(&State)) {
    for (key_index, key) in KEYS.iter().chain(&OTHER_KEYS).enumerate() {
        let mut stream = Stream(stream_seed.wrapping_add((key_index as u64) << 32));
        for _ in 0..random {
            visit(&State::random(&mut stream, key_index, key));
        }
        for position in 0..POSITIONS {
            for &draw in draws {
                let state = State::random(&mut stream, key_index, key).with_draw(&mut stream, position, draw);
                visit(&state);
            }
        }
    }
}

fn normalized(draw: u16) -> f32 {
    f32::from(draw) * NORMALIZE
}

/// The draws on both sides of every threshold a script tests, and the ends of the range: where a wrong bound shows.
fn boundary_draws() -> Vec<u16> {
    let single = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9];
    let mut draws = vec![0, 1, MAX_DRAW - 1, MAX_DRAW];
    let mut edges = Vec::new();
    for bound in single {
        edges.push((0..=MAX_DRAW).find(|&draw| normalized(draw) >= bound).unwrap());
    }
    // The conga branch compares the widened draw with a double literal.
    edges.push((0..=MAX_DRAW).find(|&draw| f64::from(normalized(draw)) >= 0.6f64).unwrap());
    for edge in edges {
        draws.extend([edge - 1, edge, edge + 1]);
    }
    draws.sort_unstable();
    draws.dedup();
    draws
}

type Expansion = Result<Vec<Command>, ExpansionError>;

/// FNV-1a over bytes: a compact digest of outputs.
#[derive(Clone)]
struct Fnv(u64);

impl Fnv {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(Self::PRIME);
        }
    }

    /// One expansion and the RNG state it leaves.
    fn expansion(&mut self, result: &Expansion, rng_state: u32) {
        match result {
            Ok(commands) => {
                self.bytes(&[1]);
                for command in commands {
                    self.bytes(command.name.as_bytes());
                    self.bytes(&[0]);
                    for param in command.params.iter() {
                        self.bytes(param.to_string().as_bytes());
                        self.bytes(&[0]);
                    }
                    self.bytes(&[1]);
                }
            }
            Err(ExpansionError::MissingActionOrigin(name)) => {
                self.bytes(&[2]);
                self.bytes(name.as_bytes());
            }
        }
        self.bytes(&rng_state.to_le_bytes());
    }
}

fn first_origin<'a>(origins: &[ActionOrigin<'a>], name: &str) -> Option<ActionOrigin<'a>> {
    origins.iter().find(|origin| origin.action_name == name).copied()
}

/// The origin names the scripts look up, found by running them: start with no origin, add whatever is reported
/// missing, run again. Every name found must be in `ORIGIN_NAMES`, or the sweep would not cover the lookup.
#[test]
fn the_origin_names_of_the_sweep_are_the_ones_the_scripts_look_up() {
    let mut found = std::collections::BTreeSet::new();
    for key in KEYS {
        for seed in 0..ORIGIN_SEARCH_SEEDS {
            for flags in 0..8u8 {
                let mut origins: Vec<ActionOrigin<'static>> = Vec::new();
                loop {
                    let actor = Actor {
                        sleeping: flags & 1 != 0,
                        sleepiness: 0.0,
                        in_nightwear: flags & 2 != 0,
                        latest_history: None,
                        kotatsu_active: flags & 4 != 0,
                        hidden_content: false,
                        action_origins: &origins,
                    };
                    let mut rng = Rng::new(seed.wrapping_mul(0x9e37_79b9));
                    match expand_script(key, &actor, &mut rng) {
                        Ok(commands) => {
                            assert!(!commands.is_empty(), "{key} expands to nothing");
                            break;
                        }
                        Err(ExpansionError::MissingActionOrigin(name)) => {
                            assert!(first_origin(&origins, name).is_none(), "{name} reported though present");
                            found.insert(name);
                            origins.push(ActionOrigin { action_name: name, stored_origin: [1.0, 2.0, 3.0] });
                        }
                    }
                }
            }
        }
    }
    let known: std::collections::BTreeSet<&str> = ORIGIN_NAMES.into_iter().collect();
    assert_eq!(found, known);
}

/// Every key of the dispatch expands to commands when all its origins exist; every other key to nothing, without a draw.
#[test]
fn every_dispatch_key_expands_and_every_other_key_does_not() {
    let origins: Vec<ActionOrigin<'static>> =
        ORIGIN_NAMES.iter().map(|&action_name| ActionOrigin { action_name, stored_origin: [1.0, 2.0, 3.0] }).collect();
    let actor = Actor {
        sleeping: false,
        sleepiness: 0.0,
        in_nightwear: true,
        latest_history: None,
        kotatsu_active: false,
        hidden_content: false,
        action_origins: &origins,
    };
    for key in KEYS {
        let mut rng = Rng::new(42);
        assert!(!expand_script(key, &actor, &mut rng).unwrap().is_empty(), "{key} expands to nothing");
    }
    for key in OTHER_KEYS {
        let mut rng = Rng::new(42);
        assert!(expand_script(key, &actor, &mut rng).unwrap().is_empty(), "{key:?} is not a script");
        assert_eq!(rng.state(), 42, "{key:?} drew");
    }
}

/// The digest of every script over the fixed sweep: one value per key (`KEYS`, then `OTHER_KEYS`).
fn digests() -> Vec<(&'static str, u64)> {
    let mut hashes = vec![Fnv(Fnv::OFFSET_BASIS); KEYS.len() + OTHER_KEYS.len()];
    sweep(DIGEST_STREAM, DIGEST_RANDOM_STATES, &boundary_draws(), |state| {
        let mut rng = Rng::new(state.seed);
        let result = expand_script(state.key, &state.actor(), &mut rng);
        hashes[state.key_index].expansion(&result, rng.state());
    });
    KEYS.into_iter().chain(OTHER_KEYS).zip(hashes).map(|(key, hash)| (key, hash.0)).collect()
}

/// Seed of the digest sweep's random stream.
const DIGEST_STREAM: u64 = 0xd5_d165;
/// Random states per key in the digest sweep (the boundary draws come on top).
const DIGEST_RANDOM_STATES: usize = 2_000;

/// FNV-1a digests of the commands, errors and RNG states of the fixed sweep, recorded from the hand-expanded `match`
/// before it became a table. A change to one of them is a change of an action script's gameplay.
const DIGESTS: [(&str, u64); 41] = [
    ("stand", 0x9b73_b3ae_0533_3787),
    ("wash", 0x12f6_78dc_3a91_8eab),
    ("hiji", 0xebd8_4ddd_e4b6_90d2),
    ("hechyo", 0x7e0a_0696_4215_7197),
    ("senti", 0xe303_b5c5_adc2_5722),
    ("dance", 0xe2d5_3ed0_1d67_edb6),
    ("box", 0x7087_d383_0449_85db),
    ("roll", 0xe03b_c153_a889_eb8d),
    ("chair", 0x1d49_b56b_24d7_72c3),
    ("eat", 0x9470_efcf_67f6_58d2),
    ("furo", 0xe523_fb1f_0f84_8535),
    ("punchingBag", 0x97fc_f652_753d_daac),
    ("bodyBlade", 0x8290_454b_8d21_5ee0),
    ("lightSaber", 0x9a90_c4f8_857c_e786),
    ("bodyVibrator", 0x649d_26b9_9249_f2a6),
    ("bodyVac", 0x17fa_c977_25b4_3fdb),
    ("domohornWinkle", 0x913e_b803_b87d_1620),
    ("teleporter", 0x0d77_408a_d40b_5866),
    ("senpuki", 0x5734_1d17_8f62_950b),
    ("milk", 0xf077_288b_39a9_2467),
    ("iceCream", 0xf792_c1ec_6c3b_9810),
    ("otama", 0xa9f2_64e2_6e76_b3f5),
    ("segway", 0xebc2_e1ba_f231_8614),
    ("kotatsu", 0xb7fa_61c1_34b1_ac20),
    ("papaMakura", 0x411f_465f_7c8b_5fe9),
    ("japanet", 0xb506_5be3_0435_a6a0),
    ("japanet_ed", 0x8a6e_54b8_35a8_eaa1),
    ("change", 0xd025_7692_1a91_0b45),
    ("sleep", 0xf118_0f2f_a576_35b1),
    ("resleep", 0xea1b_e6aa_e36d_f7f5),
    ("wakeup", 0xb13c_1335_1d68_8ff0),
    ("sleeping", 0x63fb_1328_221e_e3fc),
    ("sleepingmove", 0x1ac4_f5f2_7390_e11e),
    ("osageChiyo", 0x687a_99ab_ca3c_f333),
    ("halfsleeping", 0x139b_2bb9_ec65_9271),
    ("houchou", 0x31b2_9559_7741_7716),
    ("conga", 0x5d01_c87f_6ae9_5074),
    ("", 0x9a25_856d_0465_a2da),
    ("not-a-source-script", 0x2329_3438_ddc2_3cff),
    ("Stand", 0x6a73_ca22_267b_5388),
    ("stand ", 0xb4a1_10ad_8b23_c332),
];

/// The digests of the sweep equal the recorded ones, key by key.
#[test]
fn the_script_digests_match_the_recorded_ones() {
    let digests = digests();
    assert_eq!(digests.len(), DIGESTS.len());
    for ((key, got), (recorded_key, recorded)) in digests.iter().zip(&DIGESTS) {
        assert_eq!(key, recorded_key);
        assert_eq!(got, recorded, "the {key:?} script no longer expands as recorded: digest {got:#018x}");
    }
}
