//! The rules of a world as loaded: the declarations and the VM that holds the functions they carry.

use super::{
    AmbienceDef, ChoiceDef, Declared, DecorCondition, EventDef, ReactionDef, ReplaceDef, ScriptDef, WindDef,
    rule_function, script,
};
use crate::layer::{Layer, Layers};
use crate::read;
use crate::ruleset::{BUILTIN_FILES, FUNCTION_FILES};
use crate::stage::{DataStage, Operation, SourceFile, Touch};
use crate::vm::{RuleFunction, ScriptError, Vm};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// The name of the choice an actor with nothing queued picks its next script from.
pub const FALLBACK: &str = "fallback";
/// The name of the choice a sleeping actor's timed script comes from.
pub const SUPPLIER_ASLEEP: &str = "supplier_asleep";
/// The name of the choice an awake actor's timed script comes from.
pub const SUPPLIER_AWAKE: &str = "supplier_awake";
/// The name of the replacements applied to the timed script chosen.
pub const SECOND_SUPPLIER: &str = "second_supplier";
/// The name of the gate the first supplier compares its first draw with while a command is queued.
pub const SUPPLIER_GUARD: &str = "supplier_guard";
/// The choices the simulation always reads.
const REQUIRED_CHOICES: [&str; 3] = [FALLBACK, SUPPLIER_ASLEEP, SUPPLIER_AWAKE];

/// The words that follow `prefix` in `source` up to the first character an identifier does not have.
fn words_after<'a>(source: &'a str, prefix: &str) -> impl Iterator<Item = &'a str> {
    source.match_indices(prefix).map(move |(at, _)| {
        let name = &source[at + prefix.len()..];
        let end = name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(name.len());
        &name[..end]
    })
}

/// The gates the functions of the built-in rules read as `gates.<name>`. A function fails on the first read of a gate
/// that is gone, and the failure names no mod, so the rules refuse the removal of these gates.
fn gates_read_by_the_game() -> BTreeSet<&'static str> {
    BUILTIN_FILES
        .iter()
        .take(FUNCTION_FILES)
        .flat_map(|&(_, source)| words_after(source, "gates."))
        .filter(|name| !name.is_empty())
        .collect()
}

/// The rules of a world. Not `Sync`: the VM stays on the thread that built it.
#[derive(Debug)]
pub struct Rules {
    vm: Vm,
    declared: Declared,
    script_index: HashMap<Arc<str>, usize>,
    /// The scripts a mod removed: a history can be asked about them, and never holds them.
    removed_scripts: HashSet<String>,
    /// The items declared, and the ones a mod removed, which nobody owns.
    items: HashSet<String>,
    /// The accessories declared.
    accessories: HashSet<String>,
    /// The scene element of each prop declared, by the prop's name.
    props: HashMap<String, Arc<str>>,
    /// The speeches declared.
    speeches: HashSet<String>,
    /// The shader of each screen effect declared, by the effect's name.
    screen_effects: HashMap<String, Arc<str>>,
    /// The counters declared.
    counters: HashSet<String>,
    /// The options declared.
    options: HashSet<String>,
    /// The camera shots declared.
    camera_shots: HashSet<String>,
    /// The slot of each face by its name.
    faces: HashMap<String, u32>,
    actions: HashMap<String, Layer>,
    /// The events of each action that has some, with their frames, by the action's name.
    action_events: HashMap<String, Vec<(u32, EventDef)>>,
    manual_audio_events: HashSet<String>,
    /// The `when` of each `audio_event` that has one, by the event's name.
    sound_conditions: HashMap<String, RuleFunction>,
    supplier_guard: f64,
}

impl Rules {
    /// [`load_files`](Self::load_files) for the game's own files, which have no owner.
    pub fn load(files: &[(&str, &str)]) -> Result<Self, ScriptError> {
        let files: Vec<SourceFile<'_>> =
            files.iter().map(|&(name, source)| SourceFile::builtin(name, source)).collect();
        Self::load_files(&files)
    }

    /// The rules the data stage declares by running `files` in order, which must hold the choices and the gate the
    /// simulation always reads. The prototypes of the plain tables the files declare stay in the store and are left to
    /// [`tables`](crate::tables).
    pub fn load_files(files: &[SourceFile<'_>]) -> Result<Self, ScriptError> {
        let vm = Vm::new()?;
        let gates = Declared::install(&vm)?;
        let stage = DataStage::install(&vm)?;
        let prototypes = stage.run(&vm, files)?;
        let declared = Declared::read(&vm, &gates, &prototypes)?;
        for name in REQUIRED_CHOICES {
            if declared.choice(name).is_none() {
                return Err(ScriptError::invalid(format!("the choice `{name}` is missing")));
            }
        }
        let Some(supplier_guard) = declared.gate_bound(SUPPLIER_GUARD) else {
            return Err(ScriptError::invalid(format!("the gate `{SUPPLIER_GUARD}` is missing")));
        };
        let script_index: HashMap<Arc<str>, usize> =
            declared.scripts().iter().enumerate().map(|(index, script)| (Arc::clone(&script.name), index)).collect();
        declared.check_keys(|key| key.is_empty() || script_index.contains_key(key))?;
        let mut actions = HashMap::new();
        let mut action_events = HashMap::new();
        let mut manual_audio_events = HashSet::new();
        let mut sound_conditions = HashMap::new();
        let mut items = HashSet::new();
        let mut removed_scripts = HashSet::new();
        let mut accessories = HashSet::new();
        let mut counters = HashSet::new();
        let mut options = HashSet::new();
        let mut camera_shots = HashSet::new();
        let mut props = HashMap::new();
        let mut speeches = HashSet::new();
        let mut screen_effects = HashMap::new();
        for touch in prototypes.touches().iter().filter(|touch| touch.operation == Operation::Remove) {
            match touch.kind.as_str() {
                "item" => drop(items.insert(touch.name.clone())),
                "script" => drop(removed_scripts.insert(touch.name.clone())),
                _ => {}
            }
        }
        for prototype in prototypes.iter() {
            match prototype.kind.as_str() {
                "item" => drop(items.insert(prototype.name.clone())),
                "accessory" => drop(accessories.insert(prototype.name.clone())),
                "counter" => drop(counters.insert(prototype.name.clone())),
                "option" => drop(options.insert(prototype.name.clone())),
                "camera_shot" => drop(camera_shots.insert(prototype.name.clone())),
                "speech" => drop(speeches.insert(prototype.name.clone())),
                "screen_effect" => {
                    if let Some(shader) = read::text(&prototype.table, "shader", &prototype.name)? {
                        screen_effects.insert(prototype.name.clone(), shader.into());
                    }
                }
                "prop" => {
                    if let Some(element) = read::text(&prototype.table, "element", &prototype.name)? {
                        props.insert(prototype.name.clone(), element.into());
                    }
                }
                "action" => {
                    let layer = read::text(&prototype.table, "layer", &prototype.name)?
                        .as_deref()
                        .and_then(Layer::from_name)
                        .unwrap_or(Layer::Original);
                    actions.insert(prototype.name.clone(), layer);
                    let events = script::action_events(prototype)?;
                    if !events.is_empty() {
                        action_events.insert(prototype.name.clone(), events);
                    }
                }
                "audio_event" => {
                    if prototype.name.contains(':')
                        && read::text(&prototype.table, "trigger", &prototype.name)?.as_deref() == Some("manual")
                    {
                        manual_audio_events.insert(prototype.name.clone());
                    }
                    if let Some(when) = rule_function(prototype, "when", &format!("audio_event `{}`", prototype.name))?
                    {
                        sound_conditions.insert(prototype.name.clone(), when);
                    }
                }
                _ => {}
            }
        }
        for (action, events) in &action_events {
            for (frame, event) in events {
                if let EventDef::Sound(sound) = event
                    && !manual_audio_events.contains(&**sound)
                {
                    return Err(ScriptError::invalid(format!(
                        "action `{action}`: `events`: frame {frame} plays `{sound}`, which is no `audio_event` with \
                         `trigger = \"manual\"`"
                    )));
                }
            }
        }
        let faces = crate::tables::faces_of(&prototypes)?.into_iter().map(|face| (face.name, face.slot)).collect();
        // The prototypes and the files' chunks are garbage now, about a third of what the VM holds. A run stage that
        // allocates nothing never starts a collection, so they would stay for as long as the world.
        drop(prototypes);
        vm.lua().gc_collect().map_err(|error| ScriptError::lua("collecting the data stage", error))?;
        Ok(Self {
            vm,
            declared,
            script_index,
            removed_scripts,
            items,
            accessories,
            counters,
            options,
            camera_shots,
            props,
            speeches,
            screen_effects,
            faces,
            supplier_guard,
            actions,
            action_events,
            manual_audio_events,
            sound_conditions,
        })
    }

    /// The events of the action `name`, with their frames.
    pub fn action_events(&self, name: &str) -> &[(u32, EventDef)] {
        self.action_events.get(name).map_or(&[], Vec::as_slice)
    }

    /// The selector value of the face `name`, as a `face` command shows it.
    pub fn face_slot(&self, name: &str) -> Option<u32> {
        self.faces.get(name).copied()
    }

    /// The name of the face in `slot`, when the rules declare one there.
    pub fn face_name(&self, slot: u32) -> Option<&str> {
        self.faces.iter().find(|&(_, &held)| held == slot).map(|(name, _)| name.as_str())
    }

    /// Whether `key` names an item: one the rules declare, or one a mod removed.
    pub fn names_item(&self, key: &str) -> bool {
        self.items.contains(key)
    }

    /// Whether `key` names an accessory the rules declare.
    pub fn names_accessory(&self, key: &str) -> bool {
        self.accessories.contains(key)
    }

    /// The scene element of the prop `name`, or `None` when the rules declare no such prop.
    pub fn prop_element(&self, name: &str) -> Option<&Arc<str>> {
        self.props.get(name)
    }

    /// Whether `name` names a speech the rules declare.
    pub fn names_speech(&self, name: &str) -> bool {
        self.speeches.contains(name)
    }

    /// The shader of the screen effect `name`, or `None` when the rules declare no such effect.
    pub fn screen_shader(&self, name: &str) -> Option<&Arc<str>> {
        self.screen_effects.get(name)
    }

    /// Whether `key` names a camera shot the rules declare.
    pub fn names_camera_shot(&self, key: &str) -> bool {
        self.camera_shots.contains(key)
    }

    /// Whether `key` names an option the rules declare.
    pub fn names_option(&self, key: &str) -> bool {
        self.options.contains(key)
    }

    /// Whether `key` names a counter the rules declare.
    pub fn names_counter(&self, key: &str) -> bool {
        self.counters.contains(key)
    }

    /// Whether `key` names a script: one the rules declare, or one a mod removed.
    pub fn names_script(&self, key: &str) -> bool {
        self.script_index.contains_key(key) || self.removed_scripts.contains(key)
    }

    /// Fails when a gate that the functions of the built-in rules read is missing.
    pub(crate) fn check_gates_read_by_the_game(&self) -> Result<(), ScriptError> {
        match gates_read_by_the_game().into_iter().find(|name| self.gate(name).is_none()) {
            Some(name) => Err(ScriptError::invalid(format!(
                "the gate `{name}` is read by the game's own rules and cannot be removed; change its `chance` instead"
            ))),
            None => Ok(()),
        }
    }

    /// The choices a pick can reach: the ones the game picks from and those their records pick from.
    fn choices_read(&self) -> BTreeSet<&str> {
        let mut read: BTreeSet<&str> = REQUIRED_CHOICES.into_iter().collect();
        let mut next: Vec<&str> = REQUIRED_CHOICES.to_vec();
        while let Some(choice) = next.pop() {
            next.extend(self.declared.picks_from(choice).filter(|&nested| read.insert(nested)));
        }
        read
    }

    /// Refuses a choice a mod declared that no pick reaches.
    pub(crate) fn check_choices_are_read(&self, touches: &[Touch]) -> Result<(), ScriptError> {
        let read = self.choices_read();
        let unread = touches.iter().find(|touch| {
            touch.operation == Operation::Add
                && touch.kind == "choice"
                && self.choice(&touch.name).is_some()
                && !read.contains(touch.name.as_str())
        });
        match unread {
            Some(touch) => Err(ScriptError::invalid(format!(
                "choice `{}`: nothing picks from it; name it in `choice` of a `choice_record` of `{FALLBACK}`, \
                 `{SUPPLIER_ASLEEP}` or `{SUPPLIER_AWAKE}`, or of a choice they reach (declared in {})",
                touch.name, touch.file
            ))),
            None => Ok(()),
        }
    }

    /// Refuses removal of an action referenced by a retained command or by the built-in command producers.
    pub(crate) fn check_removed_actions(
        &self,
        tables: &crate::tables::TableDefs,
        touches: &[Touch],
    ) -> Result<(), ScriptError> {
        for touch in touches.iter().filter(|touch| touch.kind == "action" && touch.operation == Operation::Remove) {
            let name = touch.name.as_str();
            if !tables.actions.iter().any(|action| action.name == name)
                && (self.command(name).is_some()
                    || words_after(BUILTIN_FILES[4].1, "name = \"").any(|stock| stock == name)
                    || matches!(name, "walk" | "walkSleep00"))
            {
                return Err(ScriptError::invalid(format!("action `{name}` is still used by a command")));
            }
        }
        Ok(())
    }

    /// Whether an action of this name is registered in the layers the script can play.
    pub fn has_action(&self, name: &str, layers: Layers) -> bool {
        self.actions.get(name).is_some_and(|&layer| layers.includes(layer))
    }

    /// Whether the named presentation event accepts an explicit script emission.
    pub fn has_manual_audio_event(&self, name: &str) -> bool {
        self.manual_audio_events.contains(name)
    }

    /// The condition under which the `audio_event` of this name plays when its event happens, or `None` when it always
    /// does.
    pub fn sound_condition(&self, name: &str) -> Option<&RuleFunction> {
        self.sound_conditions.get(name)
    }

    /// The conditions of room decorations, in declaration order.
    pub fn decor_conditions(&self) -> &[DecorCondition] {
        self.declared.decor_conditions()
    }

    /// The loops of the mods, in declaration order.
    pub fn ambiences(&self) -> &[AmbienceDef] {
        self.declared.ambiences()
    }

    /// The winds of the mods, in declaration order.
    pub fn winds(&self) -> &[WindDef] {
        self.declared.winds()
    }

    /// The reactions, in declaration order.
    pub fn reactions(&self) -> &[ReactionDef] {
        self.declared.reactions()
    }

    /// The VM that runs the functions of the rules.
    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// The bound of the gate `name`, as a draw is compared with it.
    pub fn gate(&self, name: &str) -> Option<f64> {
        self.declared.gate_bound(name)
    }

    /// The name of every gate.
    pub fn gates(&self) -> impl Iterator<Item = &str> {
        self.declared.gate_names()
    }

    /// The choice `name`.
    pub fn choice(&self, name: &str) -> Option<&ChoiceDef> {
        self.declared.choice(name)
    }

    /// Every choice by name, in name order.
    pub fn choices(&self) -> impl Iterator<Item = (&str, &ChoiceDef)> {
        self.declared.choices()
    }

    #[expect(clippy::expect_used, reason = "`Rules::load` refuses rules without the choices it reads")]
    fn required(&self, name: &str) -> &ChoiceDef {
        self.choice(name).expect("`Rules::load` checked the required choices")
    }

    /// The choice an actor with nothing queued picks its next script from.
    pub fn fallback(&self) -> &ChoiceDef {
        self.required(FALLBACK)
    }

    /// The choice of a sleeping actor's timed script.
    pub fn supplier_asleep(&self) -> &ChoiceDef {
        self.required(SUPPLIER_ASLEEP)
    }

    /// The choice of an awake actor's timed script.
    pub fn supplier_awake(&self) -> &ChoiceDef {
        self.required(SUPPLIER_AWAKE)
    }

    /// The replacements applied to the timed script chosen; none when the rules state none.
    pub fn second_supplier(&self) -> &[ReplaceDef] {
        self.declared.replaces()
    }

    /// The bound the first supplier's first draw is compared with while a command is queued.
    pub fn supplier_guard(&self) -> f64 {
        self.supplier_guard
    }

    /// The script of the key `key`.
    pub fn script(&self, key: &str) -> Option<&ScriptDef> {
        self.script_index.get(key).map(|&index| &self.declared.scripts()[index])
    }

    /// The key of every script, in the order declared.
    pub fn script_names(&self) -> impl Iterator<Item = &str> {
        self.declared.scripts().iter().map(|script| &*script.name)
    }

    /// The key of the script named `name`, as the rules spell it.
    pub fn script_key(&self, name: &str) -> Option<Arc<str>> {
        self.script(name).map(|script| Arc::clone(&script.name))
    }

    /// How many keys have a script: the most distinct keys a history can count.
    pub fn script_count(&self) -> usize {
        self.declared.scripts().len()
    }

    /// The command name the rules declare as `text`, shared by every command queued under it: the names that are shared
    /// are the declared ones and no lookup adds one, so the set is bounded by the files of the rules.
    pub fn command(&self, text: &str) -> Option<&Arc<str>> {
        self.declared.command(text)
    }

    /// Every declared command name.
    #[cfg(test)]
    pub(crate) fn commands(&self) -> impl Iterator<Item = &str> {
        self.declared.commands()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gate nobody reads is dead data, and a gate nobody declared fails on its first read: the rules and the Luau they
    /// carry must agree on both.
    #[test]
    fn the_built_in_rules_declare_exactly_the_gates_they_read() {
        let rules = crate::ruleset::Ruleset::builtin().rules().expect("the built-in rules load");
        let declared: BTreeSet<&str> = rules.gates().collect();
        let mut read = gates_read_by_the_game();
        read.insert(SUPPLIER_GUARD);
        assert_eq!(declared, read);
    }

    /// A command a script queues without a declaration still plays, but each queueing allocates its name: the built-in
    /// scripts declare every name they queue, and none they never queue.
    #[test]
    fn the_built_in_rules_declare_exactly_the_commands_their_scripts_queue() {
        let rules = crate::ruleset::Ruleset::builtin().rules().expect("the built-in rules load");
        let mut queued = BTreeSet::new();
        for (_, source) in &BUILTIN_FILES[2..4] {
            for call in ["a.emit(\"", "a.cue(\"", "a.at_origin(\"", "a.rolled(\""] {
                queued.extend(words_after(source, call));
            }
        }
        let commands = BUILTIN_FILES[4].1;
        let declared: BTreeSet<&str> = words_after(commands, "name = \"").collect();
        assert_eq!(declared, queued);
        assert!(declared.iter().all(|name| rules.command(name).is_some_and(|shared| &**shared == *name)));
        assert!(rules.command("notDeclared").is_none());
    }
}
