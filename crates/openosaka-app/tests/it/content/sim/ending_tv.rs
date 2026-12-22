//! The `ending` status sets the TV gates at engine init (`004452a0`):
//! the CRT `Tv` and the LCD `tv2003lcdvc` render gates are complementary on `ending` ownership.
use crate::support::sim::{Progression, model, osaka, store, tables};
use openosaka_sim::layer::Layers;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ending_status_sets_the_tv_gates_at_startup() {
    let tv = model("TV");
    let start = Start {
        seed: 1,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    for (owned, crt, lcd) in [(false, 1.0, 0.0), (true, 0.0, 1.0)] {
        let progression = Progression::reference().with_status("ending", u32::from(owned));
        let sim = Simulation::new(tables(), store(), osaka(), &[&tv], &progression.view(), start).unwrap();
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
