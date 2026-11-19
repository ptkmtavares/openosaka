use openosaka_sim::world::WorldClock;
use openosaka_testkit::runtime;

fn words(raw: &str) -> [u32; 4] {
    let words: Vec<u32> = raw.split(',').map(|word| word.parse().unwrap()).collect();
    words.try_into().unwrap()
}

/// `SceneSetup` no longer carries the captured ambient/point owners: the constructor clock (18:00,
/// wakeup flag) must reproduce every `00474890`/`00474b30` callback value of both captures.
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn constructor_clock_lighting_equals_every_captured_light_callback() {
    let lighting = WorldClock::default().lighting();
    for profile in ["queue-v34", "queue-v35"] {
        let path = runtime().join("source-fixtures").join(profile).join("light-inputs.tsv");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut rows = 0;
        for row in text.lines().map(|line| line.split('\t').collect::<Vec<_>>()) {
            assert_eq!(words(row[0]), lighting.vectors[1].map(f32::to_bits), "{profile} ambient");
            assert_eq!(words(row[1]), lighting.vectors[0].map(f32::to_bits), "{profile} point");
            rows += 1;
        }
        assert_eq!(rows, 128, "{profile}");
    }
}
