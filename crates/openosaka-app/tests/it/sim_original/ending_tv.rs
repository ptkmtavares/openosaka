//! The `ending` status sets the TV gates at engine init (`004452a0`):
//! the CRT `Tv` and the LCD `tv2003lcdvc` render gates are complementary on `ending` ownership.

use super::common::{legacy_save, model, osaka, store};
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_import::original::save::{SaveFile, parse_save};
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

/// The pristine save with only `ending`'s status changed.
fn with_ending<'a>(save: &SaveFile<'a>, owned: bool) -> SaveFile<'a> {
    let items = save
        .items
        .iter()
        .map(|item| SavedItem {
            key: item.key,
            status: if matches!(item.key, ItemKey::Ansi(name) if name == "ending".as_bytes()) {
                u32::from(owned)
            } else {
                item.status
            },
        })
        .collect();
    SaveFile {
        preamble: save.preamble,
        outer_state_words: save.outer_state_words,
        actor_scalar_word: save.actor_scalar_word,
        items,
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn ending_status_sets_the_tv_gates_at_startup() {
    let tv = model("TV");
    let save_bytes = legacy_save();
    let base = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false };
    for (owned, crt, lcd) in [(false, 1.0, 0.0), (true, 0.0, 1.0)] {
        let save = with_ending(&base, owned);
        let sim = Simulation::new(store(), osaka(), &[&tv], &save.progress(), start).unwrap();
        // `(render gate, published)`: a startup gate is published to the scene by the first pass.
        let gate = |name: &str| {
            sim.actor()
                .pose
                .props()
                .find(|(prop, _, _)| prop.name() == name)
                .map(|(prop, _, gate_written)| (prop.render_gate(), gate_written))
        };
        assert_eq!(gate("Tv"), Some((crt, true)), "owned {owned}: CRT gate");
        assert_eq!(gate("tv2003lcdvc"), Some((lcd, true)), "owned {owned}: LCD gate");
    }
}
