//! Actor root preparation `00411210`: fallback/supplier selection, hourly needs, selection
//! callback `0044bf80`, command insertion and history append, before the controller update.
use crate::action::{ActionOrigin, Actor, Command, ExpansionError, Name, Params, expand_selection};
use crate::actor::ActorState;
use crate::audio_event::AudioEvent;
use crate::callbacks::{self, CallbackEvent, CallbackKind};
use crate::choice::{Facts, pick};
use crate::clothing::AppearanceState;
use crate::controller::{ActionWitness, Controller, ControllerError, Objects};
use crate::ending::{self, EndingScene, SceneStep};
use crate::layer::Layers;
use crate::registry::{self, RegistryError};
use crate::shop::{Shop, ShopInput, ShopView};
use crate::sound::SoundGraph;
use crate::supplier::{
    ChiyoMimiPredicates, History, Needs, RegistryCandidate, first_supplier, hour_of_day, second_supplier,
};
use crate::tables::Tables;
use crate::world::{Lighting, WorldClock};
use crate::{Rng, StartupTiming, choose_startup_clothing};
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_core::math::Vec3;
use openosaka_rules::declared::{Rules, Selection};

mod marker;
pub(crate) mod routine;
pub use routine::{MAX_ROUTINE_IMAGE_SIZE, RoutineError};

/// Actor `+80`: the Osaka constructor passes `[4e59a0]` = 600.0f (`0042da1f`) to `00410e20`.
const SUPPLIER_INTERVAL_SECONDS: f32 = 600.0;
/// Capacity the expansion scratch and the controller's queue start at: the commands of the longest script, with room to
/// spare.
const COMMANDS_HINT: usize = 64;

/// Actor-owned decision state read and written by root preparation.
#[derive(Debug, Clone, Default)]
pub struct Brain {
    /// Actor needs.
    pub needs: Needs,
    /// Past keys.
    pub history: History,
    /// Byte `+5c`.
    pub sleeping: bool,
    /// Whether the actor is wearing nightwear; change toggles it. Source: actor byte +5d.
    pub in_nightwear: bool,
    /// Blocks TV offers until wakeup clears it. Source: actor byte +14c.
    pub offers_suppressed: bool,
    /// Queues the TV shop for the next eligible update. Source: actor byte +14d, written at `0044dda0`.
    pub shop_shown: bool,
    /// Queues the ending for the next update. Source: actor byte +14e, written at `0044ddb0`.
    pub ending_started: bool,
    /// Balance credited on wakeup and debited on purchase. Source: actor dword +60, initialized at `0042dcb9`.
    pub balance: crate::Money,
    /// Pending `0045bc40` write to world byte `+14` (`wakeup` 1, `sleep` 0), applied to the
    /// world clock by [`Simulation::step`]; it selects the tick's night palette.
    pub world_flag_write: Option<bool>,
    /// Saved world seconds `+84`.
    saved_seconds: Option<f32>,
    /// Scratch of the script expansion: the commands of the script just selected.
    commands: Vec<Command>,
    /// The hidden `doorbell` script was just selected; the update rings the bell and clears it.
    doorbell_rung: bool,
}

/// Inputs that are part of the world/save state rather than the actor.
pub struct World<'a> {
    /// Seconds of day.
    pub seconds: f32,
    /// Provider byte `+14` read through context virtual `+80`.
    pub context_flag: bool,
    /// Registry activation `P(k)` (receiver virtual `+18`).
    pub active: &'a dyn Fn(&str) -> bool,
    /// Registry candidates.
    pub candidate_registry: &'a [RegistryCandidate<'a>],
    /// `chiyoMimi` predicates, if the lookup succeeds.
    pub chiyo_mimi: Option<ChiyoMimiPredicates>,
    /// Stored action origins.
    pub action_origins: &'a [ActionOrigin<'a>],
    /// The layers played.
    pub layers: Layers,
    /// The rules the scripts and choices read.
    pub rules: &'a Rules,
}

impl Brain {
    /// Construction state: `+60 = 50000`, scalars/bytes zero, history empty.
    pub fn new() -> Self {
        Self { balance: crate::Money::new(50_000), ..Self::default() }
    }

    /// Applies the selected script's effect without clamping. Source: `0044bf80`.
    fn selected(&mut self, selection: Selection, offline: bool) {
        match selection {
            Selection::Eat => {
                self.needs.sleepiness += 10.0;
                self.needs.hunger = 0.0;
            }
            Selection::Wakeup => {
                self.history.clear();
                if !offline {
                    self.balance = self.balance.wrapping_add(5000);
                }
                self.needs.restlessness = 0.0;
                self.needs.sleepiness = 0.0;
                self.sleeping = false;
                self.offers_suppressed = false;
                self.world_flag_write = Some(true);
            }
            Selection::Sleep => {
                self.sleeping = true;
                self.world_flag_write = Some(false);
            }
            Selection::Roll => self.needs.sleepiness -= 10.0,
            Selection::Relax => self.needs.sleepiness -= 20.0,
            Selection::Change => self.in_nightwear = !self.in_nightwear,
            Selection::Grooming => self.needs.restlessness -= 10.0,
            Selection::Teleporter => self.needs.sleepiness += 10.0,
            Selection::Doorbell => self.doorbell_rung = true,
            Selection::Other => {}
        }
    }

    /// Root preparation `00411210` up to (not including) the controller update.
    pub fn prepare(
        &mut self,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
    ) -> Result<(), ExpansionError> {
        self.prepare_with_policy(world, controller, objects, rng, false)
    }

    /// An error of the rules is a defect of the rules, not a state to recover from: the needs advanced and the draws
    /// taken before it stay applied, and a retry would advance them again.
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    fn prepare_with_policy(
        &mut self,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
        offline: bool,
    ) -> Result<(), ExpansionError> {
        let rules = world.rules;
        let hour = hour_of_day(world.seconds);
        let mut key = "";
        if controller.queue_is_empty() && controller.current().is_none() {
            key = pick(rules, rules.fallback(), &self.facts(world, hour, offline), rng)
                .map_err(ExpansionError::Script)?;
        }
        let saved = *self.saved_seconds.get_or_insert(world.seconds);
        if key.is_empty() {
            let elapsed = world.seconds - saved;
            if elapsed < 0.0 || !(elapsed < SUPPLIER_INTERVAL_SECONDS) {
                self.needs.advance(hour);
                let facts = self.facts(world, hour, offline);
                let first =
                    first_supplier(rules, &facts, controller.queue_len(), rng).map_err(ExpansionError::Script)?;
                key = second_supplier(rules, first, &facts, rng).map_err(ExpansionError::Script)?;
                self.saved_seconds = Some(world.seconds);
            }
        }
        if key.is_empty() {
            return Ok(());
        }
        self.select(key, world, controller, objects, rng, offline, false).map(drop)
    }

    /// Expands the script of `key` for the actor and queues its commands: the effect of selecting it applies and the
    /// history counts it. With `interrupt`, the running action and the queue are abandoned first, once the script has
    /// expanded. `false` when no script has the key or it queues nothing, which changes only the generator.
    fn select(
        &mut self,
        key: &str,
        world: &World<'_>,
        controller: &mut Controller,
        objects: &Objects<'_>,
        rng: &mut Rng,
        offline: bool,
        interrupt: bool,
    ) -> Result<bool, ExpansionError> {
        // The expansion works in a scratch the brain keeps, taken out so that the actor inputs can borrow the brain.
        let mut commands = std::mem::take(&mut self.commands);
        commands.clear();
        commands.reserve(COMMANDS_HINT);
        let expanded = expand_selection(key, &decision(self, world), rng, &mut commands);
        let result = expanded.map(|selected| {
            let Some((key, selection)) = selected.filter(|_| !commands.is_empty()) else { return false };
            if interrupt {
                controller.interrupt();
            }
            self.selected(selection, offline);
            for command in &commands {
                // `004114c6` ignores the insertion result; unregistered names are dropped there.
                controller.push(command, objects);
            }
            self.history.append(key);
            true
        });
        self.commands = commands;
        result
    }
}

impl Brain {
    /// What the rules read of the actor and the world at this moment.
    fn facts<'a>(&'a self, world: &'a World<'a>, hour: i32, offline: bool) -> Facts<'a> {
        Facts {
            layers: world.layers,
            offline,
            sleeping: self.sleeping,
            in_nightwear: self.in_nightwear,
            hour,
            needs: self.needs,
            context_flag: world.context_flag,
            offers_suppressed: self.offers_suppressed,
            balance: self.balance.get(),
            candidate_registry: world.candidate_registry,
            chiyo_mimi: world.chiyo_mimi,
            active: world.active,
            history: &self.history,
        }
    }
}

/// Actor inputs for script expansion at this moment.
fn decision<'a>(brain: &'a Brain, world: &'a World<'a>) -> Actor<'a> {
    Actor {
        sleeping: brain.sleeping,
        kotatsu_active: (world.active)("kotatsu"),
        action_origins: world.action_origins,
        in_nightwear: brain.in_nightwear,
        layers: world.layers,
        rules: world.rules,
    }
}

/// Immutable balance and item states captured at a source save request: the canonical receiver states in
/// registry order, plus the preserved unknown (mod) item records in key-byte order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SavedProgress<'r> {
    /// Money balance.
    pub balance: u32,
    /// Saved item records.
    pub items: Vec<SavedItem<'r>>,
    /// Preserved records for unknown keys.
    pub unknown: Vec<(String, u32)>,
}

impl SavedProgress<'_> {
    /// Every record the save writes: the receivers, then the preserved unknown items.
    pub fn all_items(&self) -> Vec<SavedItem<'_>> {
        let unknown =
            self.unknown.iter().map(|(key, status)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: *status });
        self.items.iter().map(|item| SavedItem { key: item.key, status: item.status }).chain(unknown).collect()
    }
}

/// Item-registry inputs of the suppliers: the actor `+9c` receivers (also `[supplier+4]`) in
/// map-key order. Built from a save by [`crate::items::from_save`].
pub struct Items<'a> {
    /// Registry candidates, in map-key order.
    pub candidates: Vec<RegistryCandidate<'a>>,
    /// Accessory presentation `[receiver+3c]+124` for `004e5440` receivers.
    pub worn: Vec<bool>,
    /// `004e550c` receiver scene-node `+134` gates changed by status setters.
    pub(crate) scene_gates: Vec<bool>,
    /// Unrecognized printable-ASCII item records preserved across save round-trips for mods.
    pub unknown_saved: Vec<(String, u32)>,
    /// Owned or bought records of unknown keys that the save has no room for, so the next write leaves them out.
    pub dropped_saved: usize,
}

impl<'a> Items<'a> {
    /// Canonical writer states (`00422ba0`), one per receiver in registry order: virtual `+20`
    /// false is 0, else `+18` true is 1 and false is 2. Only `004e550c` receivers hold a `+20`
    /// independent of `+18`; the other classes dispatch `+20` to `+18`.
    pub fn saved_items(&self) -> Vec<SavedItem<'_>> {
        let mut out: Vec<SavedItem<'_>> = self.known_saved_items();
        for (key, status) in &self.unknown_saved {
            out.push(SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: *status });
        }
        out.sort_by_key(|item| match item.key {
            ItemKey::Ansi(k) | ItemKey::Utf16Le(k) => k,
        });
        out
    }

    pub(crate) fn known_saved_items(&self) -> Vec<SavedItem<'a>> {
        self.known_saved_records().collect()
    }

    /// The writer state of every known receiver in registry order: what [`Self::known_saved_items`] collects.
    fn known_saved_records(&self) -> impl Iterator<Item = SavedItem<'a>> + '_ {
        self.candidates.iter().map(|candidate| {
            let present = if candidate.is_room_item() { candidate.present } else { candidate.owned };
            let status = if !present {
                0
            } else if candidate.owned {
                1
            } else {
                2
            };
            SavedItem { key: ItemKey::Ansi(candidate.key.as_bytes()), status }
        })
    }

    /// Receiver `vt+14(1)` for a known key: the item is owned, as after a purchase that costs nothing; `false` for an
    /// unknown key.
    pub fn grant(&mut self, key: &str) -> bool {
        let known = self.index(key).is_some();
        self.activate(key);
        known
    }

    /// Supplier activation `P(k)`: receiver virtual `+18` (byte `+28`); absent keys are false.
    pub fn active(&self, key: &str) -> bool {
        self.candidates.iter().any(|candidate| candidate.key == key && candidate.owned)
    }

    fn index(&self, key: &str) -> Option<usize> {
        self.candidates.iter().position(|candidate| candidate.key == key)
    }

    /// Whether the item is worn.
    pub fn is_worn(&self, key: &str) -> bool {
        self.index(key).is_some_and(|index| self.worn[index])
    }

    /// Wear/unwear through `vt+24`/`vt+28` after the map lookup `00422ea0`.
    pub fn set_worn(&mut self, key: &str, worn: bool) {
        if let Some(index) = self.index(key) {
            self.worn[index] = worn;
        }
    }
    /// Scene gate for the item.
    pub fn scene_gate(&self, key: &str) -> bool {
        self.index(key).is_some_and(|index| self.scene_gates[index])
    }

    /// `004e550c` receivers in map-key order with their element gate `[receiver+2c]+134 == 1.0`
    /// (`00422390`): status 1 from the save or a purchase. Other classes have no scene element.
    pub fn scene_element_gates(&self) -> impl Iterator<Item = (&str, bool)> + '_ {
        self.candidates
            .iter()
            .zip(&self.scene_gates)
            .filter(|(candidate, _)| !candidate.is_accessory && !candidate.is_clothing && !candidate.is_ending)
            .map(|(candidate, &gate)| (candidate.key, gate))
    }

    /// Receiver `vt+14(1)`; status is immediate, with the class-specific setter effects.
    pub(crate) fn activate(&mut self, key: &str) {
        if let Some(index) = self.index(key) {
            self.candidates[index].owned = true;
            self.candidates[index].present = true;
            if self.candidates[index].is_accessory {
                self.worn[index] = false;
            }
            if !self.candidates[index].is_accessory
                && !self.candidates[index].is_clothing
                && !self.candidates[index].is_ending
            {
                self.scene_gates[index] = true;
            }
        }
    }

    /// `chiyoMimi` receiver (`004e5440`): virtual `+04` is constant true (`00423e20`) and `+2c`
    /// (`00421760`) is its worn state.
    pub fn chiyo_mimi(&self) -> Option<ChiyoMimiPredicates> {
        self.index("chiyoMimi").map(|index| ChiyoMimiPredicates { is_accessory: true, v2c: self.worn[index] })
    }

    /// Registry `vt+14(0)` (`eaten`, `waste`): clears status `+28`. The `004e550c` class also
    /// clears its scene gate, but its `+29` getter is left unchanged because `vt+1c` is not called.
    pub fn deactivate(&mut self, key: &str) {
        if let Some(index) = self.index(key) {
            let candidate = &mut self.candidates[index];
            candidate.owned = false;
            if candidate.is_accessory || candidate.is_clothing || candidate.is_ending {
                candidate.present = false;
            } else {
                self.scene_gates[index] = false;
            }
            if candidate.is_accessory {
                self.worn[index] = false;
            }
        }
    }
}

/// Why a simulation step cannot run: the imported content or a queued script is not executable.
#[derive(Debug, Clone)]
pub enum SimulationError {
    /// A script key needs a source action object that the registry lacks.
    Expansion(ExpansionError),
    /// The controller cannot run a queued command or capture an action root.
    Controller(ControllerError),
}

impl std::fmt::Display for SimulationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Expansion(error) => write!(f, "expanding a script: {error}"),
            Self::Controller(error) => write!(f, "running the controller: {error}"),
        }
    }
}

impl std::error::Error for SimulationError {}

impl From<ExpansionError> for SimulationError {
    fn from(error: ExpansionError) -> Self {
        Self::Expansion(error)
    }
}

impl From<ControllerError> for SimulationError {
    fn from(error: ControllerError) -> Self {
        Self::Controller(error)
    }
}

/// What one [`Simulation::step`] did. A frozen frame ran the ending scene's freeze: no world tick,
/// shop, actor or camera update (`00459880`, `s == 1`); its draw passes still run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepOutcome {
    /// Whether this step was frozen.
    pub frozen: bool,
}

/// Initial conditions supplied by the frontend.
#[derive(Debug, Clone, Copy)]
pub struct Start {
    /// TLS RNG seed (original: startup calendar value from `004acd1f`).
    pub seed: u32,
    /// World clock (constructor `0045af90`: 64800f, ratio 120f, flag 1; ratio replaceable by
    /// the `timeratio` property parser `0045bd00`).
    pub clock: WorldClock,
    /// cfg `HirahiraMode` wardrobe filter.
    pub hirahira: bool,
    /// Provider byte `+14` (context virtual `+80`, `0045a0c0`); constructor value 0 (`0045a029`).
    pub context_flag: bool,
    /// The layers played: the OpenOsaka layer uses content the original stores and never reaches (`game.hidden_content`).
    pub layers: Layers,
}

/// Autonomous actor simulation: one [`step`](Self::step) per engine update callback.
pub struct Simulation<'a> {
    tables: &'a Tables<'a>,
    rng: Rng,
    timing: StartupTiming,
    clock: WorldClock,
    lighting: Lighting,
    context_flag: bool,
    layers: Layers,
    rules: Rules,
    brain: Brain,
    controller: Controller,
    objects: Objects<'a>,
    actor: ActorState<'a>,
    origins: Vec<ActionOrigin<'a>>,
    items: Items<'a>,
    shop: Shop<'a>,
    /// The accessories' positions in the item registry, in constructor order: the slots `worn` is read at.
    accessory_slots: Vec<Option<usize>>,
    /// Worn flags of the accessories before the update, in constructor order.
    worn_before: Vec<bool>,
    /// Number of `0045a2f0` save-writer calls observed at shop close (counted even when suppressed).
    save_writer_calls: u64,
    /// Progression captured at the latest source save request, awaiting the frontend's writer.
    pending_save: Option<SavedProgress<'a>>,
    /// Storage for the next capture while no request is pending, sized for every receiver when the world starts: the
    /// first shop close fills it, and a request nobody took is refilled in place.
    save_spare: SavedProgress<'a>,
    /// `endRoll` clip period read from the ENDROLL member once at startup.
    ending_roll_period: f32,
    /// Ending scene while it runs (`engine+0x230`); built by the actor update that consumed `ending`.
    ending: Option<EndingScene<'a>>,
    clothing: &'a str,
    appearance: AppearanceState<'a>,
    /// `cfg HirahiraMode` wardrobe filter, used by the `changeCloth` selector (`0044d510`).
    hirahira: bool,
    updates: u64,
    last_dt: f32,
    /// Ordered audio events not yet drained; output only, never read by simulation logic.
    audio: Vec<AudioEvent<'a>>,
    action_witnesses: Option<Vec<ActionWitness>>,
    marker_scripts: Option<marker::MarkerScripts>,
    /// Sound property nodes of the scene models (`props`), walked after every update callback.
    sound: SoundGraph<'a>,
    /// Audit hook: root preparation (the autonomous script chooser) is skipped; only queued commands run.
    scripted_only: bool,
}

impl<'a> Simulation<'a> {
    /// Startup: action registry and construction pose, startup clothing draw, actor constructor
    /// `stand(1t)` (`00444ab3`), the saved actor `+60` scalar (`00410db0`) and the item map, from `store`
    /// (clips) and the `model` (OSAKA) and `props`, the scene models whose transforms actor groups animate
    /// (CONGA, CHAIR, ...).
    pub fn new(
        tables: &'a Tables<'a>,
        store: &openosaka_content::ContentStore,
        model: &'a openosaka_content::ModelAsset,
        props: &[&'a openosaka_content::ModelAsset],
        progress: &ProgressView<'_>,
        start: Start,
    ) -> Result<Self, RegistryError> {
        let registry = registry::build(tables, store, model, props, start.layers)?;
        let shop = Shop::new(store, tables)?;
        let ending_roll_period = ending::roll_period(tables, store)?;
        let rules = tables.ruleset().rules().map_err(RegistryError::Rules)?;
        Ok(Self::from_parts(tables, registry, shop, ending_roll_period, rules, progress, start))
    }

    fn from_parts(
        tables: &'a Tables<'a>,
        mut registry: registry::Registry<'a>,
        shop: Shop<'a>,
        ending_roll_period: f32,
        rules: Rules,
        progress: &ProgressView<'_>,
        start: Start,
    ) -> Self {
        registry.construction_pose.clear_prop_gate_written();
        let mut rng = Rng::new(start.seed);
        let clothing = choose_startup_clothing(tables, progress.items, start.hirahira, &mut rng);
        let appearance = AppearanceState::new(tables, clothing);
        let mut controller = Controller::with_queue_capacity(COMMANDS_HINT);
        controller.push(&Command { name: Name::fixed("stand"), params: Params::words(&["1t"]) }, &registry.objects);
        let mut brain = Brain::new();
        brain.history = History::with_capacity(rules.script_count());
        brain.balance = crate::Money::new(progress.balance);
        let items = crate::items::from_save(tables, progress.items);
        let save_spare = SavedProgress {
            balance: 0,
            items: Vec::with_capacity(tables.receivers().len()),
            unknown: Vec::with_capacity(items.unknown_saved.len()),
        };
        let sound = SoundGraph::new(tables, &registry.construction_pose);
        let accessory_slots: Vec<Option<usize>> = tables
            .accessory_nodes()
            .iter()
            .map(|&(name, _)| tables.receivers().iter().position(|&(key, _, _)| key == name))
            .collect();
        let marker_scripts = marker::MarkerScripts::new(tables, &registry.objects, start.layers, &rules);
        let mut simulation = Self {
            tables,
            rng,
            timing: StartupTiming::new(),
            clock: start.clock,
            lighting: start.clock.lighting(tables),
            context_flag: start.context_flag,
            layers: start.layers,
            rules,
            brain,
            controller,
            objects: registry.objects,
            actor: ActorState::cold_start(registry.construction_pose),
            origins: registry.origins,
            items,
            shop,
            worn_before: Vec::with_capacity(accessory_slots.len()),
            accessory_slots,
            save_writer_calls: 0,
            pending_save: None,
            save_spare,
            ending_roll_period,
            ending: None,
            clothing,
            appearance,
            hirahira: start.hirahira,
            updates: 0,
            last_dt: 0.0,
            audio: Vec::with_capacity(crate::audio_event::AUDIO_EVENTS_HINT),
            action_witnesses: None,
            marker_scripts,
            sound,
            scripted_only: false,
        };
        simulation.apply_appearance_gates();
        // `004452a0(actor, owned)` at engine init: the CRT `Tv` and the LCD
        // `tv2003lcdvc` render gates are complementary on the ending status.
        let owned = simulation.items.active("ending");
        simulation.actor.pose.set_gate("Tv", if owned { 0.0 } else { 1.0 });
        simulation.actor.pose.set_gate("tv2003lcdvc", if owned { 1.0 } else { 0.0 });
        for (key, node) in tables.accessory_nodes() {
            simulation.actor.pose.set_gate(node, if simulation.items.is_worn(key) { 1.0 } else { 0.0 });
        }
        simulation
    }

    /// Install gates (`004219d0` alternatives, `+3c`) of OSAKA-owned nodes go to the pose, which
    /// owns those transforms' gates; garment-model roots are applied by the scene from
    /// [`Self::appearance`]. Written only at installs, as in the original.
    fn apply_appearance_gates(&mut self) {
        for gate in self.appearance.node_gates() {
            self.actor.pose.set_gate(gate.node, gate.gate);
        }
    }

    /// Whether the accessory at `index` in constructor order is worn. Candidates are built in receiver order, so a receiver
    /// position indexes `worn`.
    fn accessory_worn(&self, index: usize) -> bool {
        self.accessory_slots[index].is_some_and(|slot| self.items.worn[slot])
    }

    /// Enables or disables presentation-only action observations.
    pub fn enable_action_witnesses(&mut self, enabled: bool) {
        if enabled {
            self.action_witnesses.get_or_insert_with(Vec::new);
        } else {
            self.action_witnesses = None;
        }
    }

    /// Drains observations from the most recent update, retaining the buffer for reuse.
    pub fn take_action_witnesses(&mut self) -> impl Iterator<Item = ActionWitness> + '_ {
        self.action_witnesses.iter_mut().flat_map(|events| events.drain(..))
    }

    /// Takes the item key charged by the shop during the most recent update.
    pub fn take_shop_charge(&mut self) -> Option<&'a str> {
        self.shop.charged.take()
    }

    /// One `00459880` callback: the update (`Self::update`), then the draw passes' Sound visit of the
    /// same callback, which also runs for a frozen update (`00459958 je 00459b34` reaches `00459b45`).
    ///
    /// # Errors
    /// The imported content or a queued script cannot be executed ([`SimulationError`]); the simulation state is
    /// unspecified afterwards and the world cannot continue.
    pub fn step(&mut self, callback_ms: f32, input: ShopInput) -> Result<StepOutcome, SimulationError> {
        let outcome = self.update(callback_ms, input, false)?;
        self.sound.append_fires(&self.actor.pose, &self.items, self.actor.room_flag, &mut self.audio);
        Ok(outcome)
    }

    /// Advance the ordinary routine without shops, durable item use, wake income, audio, or the ending.
    /// Only drive this on a new or restored routine, not on a live shop or ending scene.
    pub fn step_routine(&mut self, callback_ms: f32) -> Result<(), SimulationError> {
        self.update(callback_ms, ShopInput::default(), true)?;
        self.audio.clear();
        Ok(())
    }

    /// The offline updates precede the observed session; online input and journal indices start at zero.
    pub fn begin_observed_routine(&mut self) {
        self.updates = 0;
    }

    /// The update half of `00459880`. The ending scene updates first; a frozen frame stops there, skipping the
    /// world tick, shop, actor and camera updates. Otherwise world time advances, the shop update gates
    /// actor dt (`00445630`), then root preparation and the controller update run.
    fn update(&mut self, callback_ms: f32, input: ShopInput, offline: bool) -> Result<StepOutcome, SimulationError> {
        if let Some(events) = &mut self.action_witnesses {
            events.clear();
        }
        self.shop.charged = None;
        let dt = self.timing.effective_dt_ms(callback_ms);
        self.last_dt = dt;
        // `00459bf0` is class 0 while the camera override is set (decided before this update's scene update).
        let input = if self.camera_override().is_some() { ShopInput { click: None, ..input } } else { input };
        let scene_step = if offline {
            None
        } else {
            self.ending.as_mut().map(|scene| scene.update(dt, &mut self.rng, &mut self.audio))
        };
        match scene_step {
            Some(SceneStep::Frozen) => {
                self.updates += 1;
                return Ok(StepOutcome { frozen: true });
            }
            Some(SceneStep::Finished) => self.ending = None,
            Some(SceneStep::Running) | None => {}
        }
        self.lighting = self.clock.tick(self.tables, dt);
        let mut worn_before = std::mem::take(&mut self.worn_before);
        worn_before.clear();
        worn_before.extend((0..self.accessory_slots.len()).map(|index| self.accessory_worn(index)));

        let was_open = self.shop.is_open();
        let shop_al = !offline
            && self.shop.update(dt, input, &mut self.brain.balance, &mut self.items) == crate::shop::ShopTick::Active;
        if !offline {
            self.audio.append(&mut self.shop.audio);
        }
        if !offline && was_open && !shop_al {
            self.save_writer_calls += 1;
            self.request_save();
        }
        let actor_dt = if shop_al { 0.0 } else { dt };
        if offline {
            self.brain.shop_shown = false;
        } else if !shop_al && self.ending.is_none() && self.brain.shop_shown {
            let candidate =
                crate::supplier::pick_candidate(&self.items.candidates, self.brain.balance.get(), &mut self.rng);
            self.brain.shop_shown = false;
            self.brain.offers_suppressed = true;
            if let Some(candidate) = candidate {
                self.shop.open(candidate.key, candidate.price, candidate.is_ending, self.brain.balance.get());
            }
        }
        // The shop and the ending are never shown together, which the scene cannot present: the one asked for second
        // waits for the first to close. No script of the game asks for one while the other is up; a mod's can.
        let ending_requested = !self.shop.is_open() && std::mem::take(&mut self.brain.ending_started);

        let items = &self.items;
        let active = |key: &str| items.active(key);
        let world = World {
            seconds: self.clock.seconds,
            context_flag: self.context_flag,
            active: &active,
            candidate_registry: &self.items.candidates,
            chiyo_mimi: self.items.chiyo_mimi(),
            action_origins: &self.origins,
            layers: self.layers,
            rules: &self.rules,
        };
        if !self.scripted_only {
            self.brain.prepare_with_policy(&world, &mut self.controller, &self.objects, &mut self.rng, offline)?;
        }
        if std::mem::take(&mut self.brain.doorbell_rung) && !offline {
            self.audio.push(AudioEvent::Cue(self.tables.cues.doorbell));
        }
        if let Some(flag) = self.brain.world_flag_write.take() {
            self.clock.flag = flag;
        }
        self.actor.advance_face(actor_dt);
        let kotatsu = active("kotatsu");
        self.update_actor_and_markers(actor_dt, kotatsu, offline)?;
        // The bodies queue nothing, so the events are read in place and the queue keeps its room.
        for index in 0..self.actor.callbacks.len() {
            let event = self.actor.callbacks[index];
            if !offline || !matches!(event.kind, CallbackKind::Japanet | CallbackKind::Ending | CallbackKind::Eaten) {
                self.apply_callback(&event);
            }
        }
        self.actor.callbacks.clear();
        for (index, &before) in worn_before.iter().enumerate() {
            let worn = self.accessory_worn(index);
            if worn != before {
                self.actor.pose.set_gate(self.tables.accessory_nodes()[index].1, if worn { 1.0 } else { 0.0 });
            }
        }
        self.worn_before = worn_before;
        if !offline && ending_requested {
            self.ending = Some(EndingScene::new(self.tables, self.ending_roll_period));
        }
        self.updates += 1;
        Ok(StepOutcome { frozen: false })
    }

    /// Applies one callback body queued by `CallbackAction::set` after the controller update.
    /// See the `callbacks` module doc for why this matches the original call point.
    fn apply_callback(&mut self, event: &CallbackEvent) {
        match event.kind {
            CallbackKind::Japanet => callbacks::japanet(&mut self.brain),
            CallbackKind::Ending => callbacks::ending(&mut self.brain),
            CallbackKind::Eaten => callbacks::eaten(&mut self.items, &event.params),
            CallbackKind::RoomOut => callbacks::room_out(&mut self.actor, &event.params),
            CallbackKind::ChangeCloth => {
                self.clothing =
                    callbacks::change_cloth(self.tables, &self.items, self.hirahira, &event.params, &mut self.rng);
                self.appearance.install(self.tables, self.clothing);
                self.apply_appearance_gates();
            }
            CallbackKind::ChangeAcce => {
                callbacks::change_acce(self.tables, &mut self.items, &event.params, &mut self.rng)
            }
        }
    }

    /// Menu `HirahiraMode` setter `0045a750`: stores the flag; turning it off at once runs the
    /// `changeCloth` selector (`0044d8c0` -> `0044d510`) with the `pajama` token (`0050d15c`) while the
    /// actor sleeps (`actor+5c`), consuming the same RNG draws as a scripted `change`.
    pub fn set_hirahira(&mut self, on: bool) {
        self.hirahira = on;
        if !on {
            let params = if self.brain.sleeping { Params::words(&["pajama"]) } else { Params::NONE };
            self.apply_callback(&CallbackEvent { kind: CallbackKind::ChangeCloth, params });
        }
    }

    /// Audio calls made by the callbacks since the previous [`Self::clear_audio_events`], in source order. Presentation
    /// output only: draining never affects simulation state or digests.
    pub fn audio_events(&self) -> &[AudioEvent<'a>] {
        &self.audio
    }

    /// Forgets the audio calls read through [`Self::audio_events`], keeping the room for the next ones.
    pub fn clear_audio_events(&mut self) {
        self.audio.clear();
    }

    /// Actor state.
    pub fn actor(&self) -> &ActorState<'a> {
        &self.actor
    }
    /// Controller state.
    pub fn controller(&self) -> &Controller {
        &self.controller
    }
    /// Action object registry.
    pub fn objects(&self) -> &Objects<'a> {
        &self.objects
    }
    /// Audit/test hook: queue `command` on the controller exactly as root preparation does (queue insertion
    /// `00401b60`; unregistered names are rejected).
    pub fn push_command(&mut self, command: &Command) -> bool {
        self.controller.push(command, &self.objects)
    }
    /// The key of every script of the rules, in the order declared.
    pub fn script_names(&self) -> impl Iterator<Item = &str> {
        self.rules.script_names()
    }
    /// Debug hook: runs the script `key` as a drawn key runs. It reads the actor as she is, its draws come from the
    /// game's generator, its effect on her applies, the history counts it and its commands join the queue. With
    /// `interrupt`, the running action and the queue are abandoned first. `false` when the script queues nothing now,
    /// or no script has the key.
    ///
    /// # Errors
    /// The script failed, or asked for an action object the actor has no origin for.
    pub fn run_script(&mut self, key: &str, interrupt: bool) -> Result<bool, ExpansionError> {
        let items = &self.items;
        let active = |key: &str| items.active(key);
        let world = World {
            seconds: self.clock.seconds,
            context_flag: self.context_flag,
            active: &active,
            candidate_registry: &self.items.candidates,
            chiyo_mimi: self.items.chiyo_mimi(),
            action_origins: &self.origins,
            layers: self.layers,
            rules: &self.rules,
        };
        self.brain.select(key, &world, &mut self.controller, &self.objects, &mut self.rng, false, interrupt)
    }
    /// Audit hook: with `true`, root preparation no longer chooses scripts, so the queue holds only commands from
    /// [`Self::push_command`].
    pub fn set_scripted_only(&mut self, scripted_only: bool) {
        self.scripted_only = scripted_only;
    }
    /// Whether root preparation is off ([`Self::set_scripted_only`]).
    pub fn scripted_only(&self) -> bool {
        self.scripted_only
    }
    /// Audit hook: the stored action origins the script builders read ([`World::action_origins`]).
    pub fn action_origins(&self) -> &[ActionOrigin<'a>] {
        &self.origins
    }
    /// Menu `HirahiraMode` as last set ([`Self::set_hirahira`]).
    pub fn hirahira(&self) -> bool {
        self.hirahira
    }
    /// The layers this world started with.
    pub fn layers(&self) -> Layers {
        self.layers
    }

    // Debug mutators. Each goes through a mechanism the simulation already has (the controller queue, the item
    // setters, the shop open, the `ending` callback's flag), so a changed state evolves by the normal rules.

    /// Abandons the running action and the queue ([`Controller::interrupt`]); with root preparation on, the actor then
    /// chooses its next action as usual.
    pub fn interrupt_action(&mut self) {
        self.controller.interrupt();
    }
    /// Actor money (`+60`).
    pub fn set_balance(&mut self, money: u32) {
        self.brain.balance = crate::Money::new(money);
    }
    /// The need words the supplier reads (`+50`, `+54`, `+58`).
    pub fn set_needs(&mut self, needs: crate::supplier::Needs) {
        self.brain.needs = needs;
    }
    /// Actor byte `+5c`. Only the flag: it plays no sleep transition (queue `sleepIn` for that).
    pub fn set_sleeping(&mut self, sleeping: bool) {
        self.brain.sleeping = sleeping;
    }
    /// Seconds of the game day (wrapped into one day); the lighting follows at once.
    pub fn set_world_seconds(&mut self, seconds: f32) {
        self.clock.seconds = seconds.rem_euclid(crate::original::DAY_SECONDS);
        self.lighting = self.clock.lighting(self.tables);
    }
    /// Game seconds per real second (the clock's ratio, constructor default 120).
    pub fn set_time_ratio(&mut self, ratio: f32) {
        self.clock.ratio = ratio;
    }
    /// [`Items::grant`] on the running progression.
    pub fn grant_item(&mut self, key: &str) -> bool {
        self.items.grant(key)
    }
    /// Receiver `vt+14(0)` for a known key; `false` for an unknown one.
    pub fn revoke_item(&mut self, key: &str) -> bool {
        let known = self.items.candidates.iter().any(|candidate| candidate.key == key);
        if known {
            self.items.deactivate(key);
        }
        known
    }
    /// Opens the TV shop on receiver `key` at its catalogue price (`004257a0`), replacing an open offer; `false` for
    /// an unknown key.
    pub fn force_offer(&mut self, key: &str) -> bool {
        let Some(candidate) = self.items.candidates.iter().find(|candidate| candidate.key == key) else { return false };
        self.shop.open(candidate.key, candidate.price, candidate.is_ending, self.brain.balance.get());
        true
    }
    /// Lets a waiting offer run out ([`Shop::expire`]); `false` when none is waiting.
    pub fn expire_offer(&mut self) -> bool {
        self.shop.expire()
    }
    /// Requests the ending scene as the `ending` callback does; it starts in the next update.
    pub fn start_ending(&mut self) {
        callbacks::ending(&mut self.brain);
    }
    /// Brain state.
    pub fn brain(&self) -> &Brain {
        &self.brain
    }
    /// Read-only renderer-independent shop presentation state.
    pub fn shop(&self) -> ShopView<'_> {
        self.shop.view()
    }
    /// Ending scene while it runs (`engine+0x230`).
    pub fn ending(&self) -> Option<&EndingScene<'a>> {
        self.ending.as_ref()
    }
    /// Camera override written by the ending scene (`cam+0x37c`): forced vector and scalar.
    pub fn camera_override(&self) -> Option<(Vec3, f32)> {
        self.ending.as_ref().and_then(EndingScene::camera_override)
    }
    /// Item registry.
    pub fn items(&self) -> &Items<'a> {
        &self.items
    }
    /// Number of close-path save-writer calls observed, including those suppressed by `context_flag`.
    pub fn save_writer_calls(&self) -> u64 {
        self.save_writer_calls
    }
    /// The immutable progression captured by the latest source save request (`0045a2f0` after a
    /// shop close), if not yet taken. Never captured while `context_flag` suppresses saves
    /// (`0045a30b..0045a310`); a newer request replaces an untaken older one.
    pub fn take_save_request(&mut self) -> Option<SavedProgress<'a>> {
        self.pending_save.take()
    }
    /// Gives back a snapshot taken by [`take_save_request`](Self::take_save_request) once it is written, so that the next
    /// close refills its storage instead of allocating.
    pub fn recycle_save_request(&mut self, snapshot: SavedProgress<'a>) {
        self.save_spare = snapshot;
    }
    /// Captures the progression for the frontend's writer at a shop close, in the storage of the request it replaces (or
    /// the spare), so that a close allocates nothing while nobody takes the requests. A suppressed save (`context_flag`)
    /// leaves no request.
    fn request_save(&mut self) {
        let previous = self.pending_save.take();
        if self.context_flag {
            if let Some(previous) = previous {
                self.save_spare = previous;
            }
            return;
        }
        let mut snapshot = previous.unwrap_or_else(|| std::mem::take(&mut self.save_spare));
        snapshot.balance = self.brain.balance.get();
        snapshot.items.clear();
        snapshot.items.extend(self.items.known_saved_records());
        snapshot.unknown.clone_from(&self.items.unknown_saved);
        self.pending_save = Some(snapshot);
    }
    /// Current progression for the graceful-shutdown save; `None` while `context_flag` suppresses saves.
    pub fn saved_progress(&self) -> Option<SavedProgress<'a>> {
        (!self.context_flag).then(|| SavedProgress {
            balance: self.brain.balance.get(),
            items: self.items.known_saved_items(),
            unknown: self.items.unknown_saved.clone(),
        })
    }
    /// How many owned or bought items of mods that are off the next save leaves out, for lack of room.
    pub fn dropped_saved(&self) -> usize {
        self.items.dropped_saved
    }
    /// Current item records (known receivers plus preserved unknown mod items) in canonical key order.
    pub fn saved_items(&self) -> Vec<SavedItem<'_>> {
        self.items.saved_items()
    }
    /// Money shown by the menu: actor `+60`, the balance the save writer persists.
    pub fn balance(&self) -> u32 {
        self.brain.balance.get()
    }
    /// Menu completion ratio (`0044da30`): receivers with a nonzero price (`receiver+04`) whose virtual `+20`
    /// is true over all priced receivers, both counted as integers and divided in f32. The caller scales by 100.
    pub fn completion_ratio(&self) -> f32 {
        let (mut owned, mut priced) = (0_i32, 0_i32);
        for candidate in &self.items.candidates {
            if candidate.price == 0 {
                continue;
            }
            owned += i32::from(if candidate.is_room_item() { candidate.present } else { candidate.owned });
            priced += 1;
        }
        owned as f32 / priced as f32
    }
    /// Seconds of day.
    pub fn world_seconds(&self) -> f32 {
        self.clock.seconds
    }
    /// World clock.
    pub fn clock(&self) -> &WorldClock {
        &self.clock
    }
    /// Render inputs written by the latest world tick.
    pub fn lighting(&self) -> &Lighting {
        &self.lighting
    }
    /// Installed clothing name.
    pub fn clothing(&self) -> &'a str {
        self.clothing
    }
    /// Installed actor node gates and material texture names for the autonomous scene.
    pub fn appearance(&self) -> &AppearanceState<'a> {
        &self.appearance
    }
    /// RNG state word.
    pub fn rng_state(&self) -> u32 {
        self.rng.state()
    }
    /// Number of updates run.
    pub fn updates(&self) -> u64 {
        self.updates
    }
    /// Effective dt (ms) of the latest update callback, after the startup override.
    pub fn last_dt(&self) -> f32 {
        self.last_dt
    }
    /// Marks the pose's TRS writes as consumed by the frontend (scene override rule).
    pub fn clear_pose_written(&mut self) {
        self.actor.pose.clear_written();
    }

    /// Scene prop re-parents (`(parent, child)` names) made by wrapper actions since the last call.
    pub fn take_pose_reparented(&mut self) -> Vec<(&'a str, &'a str)> {
        self.actor.pose.take_reparented()
    }
}
