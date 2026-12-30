//! Original action controller (`00402170`), queue selector (`00401eb0`) and clip object
//! (`00403040`/`004031f0`/`00403460`).
//! Arithmetic follows the sampled live x87 control word `007f`.
use crate::action::{Command, Name, Params, Token};
use crate::actor::ActorState;
use crate::callbacks::CallbackEvent;
use crate::registry::RegistryError;
use crate::tables::Tables;
use openosaka_content::{ClipGroup, ContentStore, ScalarTrack};
use openosaka_rules::tokens;
use std::collections::{HashMap, VecDeque};

/// Multiplier selected by the `infinit` timing token. Source: `004031f0`.
pub(crate) const INFINITE_MULTIPLIER: f32 = 1000.0;

/// Whether a game-controlled clip has tracks whose accumulated frame periods differ.
///
/// Action, shop and ending controllers require matching periods; other clips have their own playback rules.
pub fn has_inconsistent_game_clip_periods(tables: &Tables<'_>, clip: &ClipGroup) -> bool {
    let group = &clip.name;
    let required = tables
        .entries(crate::layer::Layers::ALL)
        .any(|entry| !entry.group.is_empty() && entry.group.eq_ignore_ascii_case(group))
        || {
            let (shop, ending) = (tables.shop, tables.ending);
            [&shop.normal_clip, &shop.ending_clip, &shop.animate_clip, &ending.roll_group]
                .iter()
                .any(|name| name.eq_ignore_ascii_case(group))
        };
    if !required {
        return false;
    }
    let mut periods = clip.tracks.iter().map(ScalarTrack::frame_count);
    let Some(first) = periods.next() else { return false };
    periods.any(|period| period.to_bits() != first.to_bits())
}

/// Period of a clip group read from `store` (`anims/<group>.glb`).
pub fn content_clip_period(store: &ContentStore, group: &str) -> Result<f32, RegistryError> {
    let clip = store.load_anim(group).map_err(|source| RegistryError::Clip { name: group.to_owned(), source })?;
    clip.controller_period().ok_or_else(|| RegistryError::InconsistentPeriod { group: group.to_owned() })
}

/// Renderer-independent observation of an active walk's motion contract.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkMotion {
    /// Walk target position `+94..+9c`.
    pub target: [f32; 3],
    /// Unit walk direction `+7c..+84`.
    pub direction: [f32; 3],
    /// Whether the walk is stopped `+78`.
    pub stopped: bool,
}
/// Presentation-only observations in controller execution order.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionWitness {
    /// A command passed the predicate and its setter succeeded.
    Dispatch {
        /// Index in the controller's object registry.
        index: usize,
    },
    /// Raw cursor span of a running clip, before and after its update.
    Frame {
        /// Index in the controller's object registry.
        index: usize,
        /// Cursor before the update, in animation frames.
        from: f32,
        /// Cursor after the update, in animation frames.
        to: f32,
    },
    /// A script requested a named presentation sound.
    Sound {
        /// Stable event name.
        name: Name,
    },
}

/// One registered action object (`map[name]+0x1c`) with its original virtual hooks.
pub trait Action {
    /// Setter `vt+08` with the queued command parameters.
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError>;
    /// Prepare `vt+10(blending)`.
    fn prepare(&mut self, _blending: bool, _actor: &mut ActorState<'_>) {}
    /// Update `vt+14(dt, additive, weight)`; returns whether the action keeps running.
    fn update(
        &mut self,
        dt: f32,
        additive: bool,
        weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError>;
    /// Finish `vt+18(blending)`.
    fn finish(&mut self, _blending: bool, _actor: &mut ActorState<'_>) {}
    /// Retire hook `vt+0c`: called on the previous action (`+0x10`) once the controller has finished the current one
    /// (`00402403`); a no-op for clips (`00475720`).
    fn retire(&mut self, _actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        Ok(())
    }
    /// Observable original words: cursor `+58`, position `+64..+6c`, yaw `+70`, stopped `+78`,
    /// projection `+88` (the last two are zero for clips).
    fn words(&self) -> [u32; 7];
    /// Walk motion contract, or `None` for non-walk actions.
    fn walk_motion(&self) -> Option<WalkMotion> {
        None
    }
    /// Writes over `pose` the pose this action has `ahead` frames from now when it runs alone; `false`, and nothing written,
    /// for an action without a pose. Read-only: the action does not advance.
    fn hold(&self, _ahead: f32, _pose: &mut crate::actor::PoseWords) -> bool {
        false
    }
    /// The transform this action gives another parent when it is retired ([`Self::retire`]).
    fn releases(&self) -> Option<usize> {
        None
    }
    /// Raw animation cursor when this action owns a clip.
    fn clip_cursor(&self) -> Option<f32> {
        None
    }
    /// Playback period of the clip owned by this action, in animation frames.
    fn clip_period(&self) -> Option<f32> {
        None
    }
    /// Mutable action state for a routine checkpoint, or `None` for unsupported custom objects.
    fn routine_state(&self) -> Option<[u32; 16]> {
        None
    }
    /// Restores a previously captured action state without invoking its setter or callbacks.
    fn restore_routine_state(&mut self, _state: [u32; 16]) -> bool {
        false
    }
}

/// Clip timing state: frame count, cursor and speed multiplier. Source: `00403040`, `004031f0`, `00403460`.
#[derive(Debug, Clone)]
pub struct Clip {
    frames: i32,
    cursor: f32,
    multiplier: f32,
}

impl Clip {
    /// Constructor `00403040`: `+5c = trunc(group period)`, cursor 0, multiplier 1.
    pub fn new(period: f32) -> Self {
        Self { frames: period.trunc() as i32, cursor: 0.0, multiplier: 1.0 }
    }
    /// Clip cursor `+58`.
    pub fn cursor(&self) -> f32 {
        self.cursor
    }
    /// Integer query time passed to group application (`00403507`).
    pub fn query_time(&self) -> f32 {
        self.cursor.trunc()
    }
    /// Resumes a clip from explicit original fields `+5c` frames, `+58` cursor, `+60` multiplier.
    pub fn with_state(frames: i32, cursor: f32, multiplier: f32) -> Self {
        Self { frames, cursor, multiplier }
    }
    /// Frame count `+5c`.
    pub fn frames(&self) -> i32 {
        self.frames
    }

    pub(crate) fn routine_words(&self) -> [u32; 3] {
        [self.frames as u32, self.cursor.to_bits(), self.multiplier.to_bits()]
    }

    fn valid_timing(&self, cursor: f32, multiplier: f32) -> bool {
        let product = self.frames as f32 * multiplier;
        self.frames > 0
            && cursor.is_finite()
            && multiplier.is_finite()
            && product > i32::MIN as f32
            && product < i32::MAX as f32
    }

    pub(crate) fn restore_routine_words(&mut self, words: [u32; 3]) -> bool {
        let cursor = f32::from_bits(words[1]);
        let multiplier = f32::from_bits(words[2]);
        if words[0] != self.frames as u32 || cursor.abs() > 100_000_000.0 || !self.valid_timing(cursor, multiplier) {
            return false;
        }
        self.cursor = cursor;
        self.multiplier = multiplier;
        true
    }
}

impl Clip {
    /// Setter `004031f0` timing part (instance-root capture is done by the owning action).
    ///
    /// # Errors
    /// Returns an error if the resulting cursor or frame bound cannot be represented safely.
    pub fn set_params(&mut self, params: &[Token]) -> Result<(), ControllerError> {
        let mut multiplier = 1.0;
        let mut start = 0.0;
        if let Some(first) = params.first() {
            if first.routine_float().is_some_and(|value| !value.is_finite()) {
                return Err(ControllerError::InvalidClipTiming);
            }
            match first.as_text() {
                Some(tokens::INFINITE) => multiplier = INFINITE_MULTIPLIER,
                Some(tokens::LAST) => start = self.frames as f32,
                _ => {
                    let value = first.number();
                    multiplier = value;
                    if first.is_ticks() {
                        multiplier = (crate::original::ANIMATION_DELTA_SCALE / self.frames as f32) * value;
                    }
                }
            }
        }
        if params.get(1).and_then(Token::as_text) == Some(tokens::CONTINUE) {
            start = self.cursor;
            multiplier += self.cursor / self.frames as f32;
        }
        if !self.valid_timing(start, multiplier) {
            return Err(ControllerError::InvalidClipTiming);
        }
        self.multiplier = multiplier;
        self.cursor = start;
        Ok(())
    }

    /// Cursor step of `00403460`: false on negative sum or at/after `trunc(frames*mult)-1`.
    pub fn advance(&mut self, dt: f32) -> bool {
        let sum = self.cursor + dt;
        self.cursor = sum;
        let bound = (((self.frames as f32) * self.multiplier).trunc() as i32 - 1) as f32;
        if sum < 0.0 {
            self.cursor = 0.0;
            false
        } else if sum < bound {
            true
        } else {
            self.cursor = bound;
            false
        }
    }
}

/// CRT `atof` prefix semantics for the original's ASCII decimal tokens.
pub(crate) fn parse_float_prefix(token: &str) -> f32 {
    let bytes = token.as_bytes();
    let mut i = 0;
    while bytes.get(i).is_some_and(|b| *b == b' ' || (b'\t'..=b'\r').contains(b)) {
        i += 1;
    }
    let start = i;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut digits = 0;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
        digits += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    let mut end = i;
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let exponent_start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i > exponent_start {
            end = i;
        }
    }
    token[start..end].parse::<f64>().map_or(0.0, |value| value as f32)
}

/// Result of the owner predicate `vt+0c` (`0044c330`) for one consumed command.
pub enum Predicate {
    /// Mode 0: dispatch the node to its object setter.
    Dispatch,
    /// Mode 1: replace the node and retry it.
    Replace(Command),
    /// Mode 2: insert before the node and restart there.
    Insert(Command),
}

/// Why the controller cannot run what it was given: the data the action objects or the queue were built from cannot
/// be executed. The world cannot continue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControllerError {
    /// A queued command names an action that is not in the registry.
    UnregisteredAction(String),
    /// An action's construction chain has no inverse, so its root cannot be captured.
    NonInvertibleRoot,
    /// An action could not restore its attachment hierarchy.
    Attach(crate::actor::AttachError),
    /// An angle cannot be safely folded into the animation range.
    InvalidAngle,
    /// A clip's cursor or frame bound cannot be represented safely.
    InvalidClipTiming,
    /// A wait timer cannot advance safely.
    InvalidWaitTiming,
    /// A face cue has a non-finite or unsupported duration.
    InvalidFaceTiming,
}

impl std::fmt::Display for ControllerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnregisteredAction(name) => write!(f, "queued command `{name}` has no registered action object"),
            Self::NonInvertibleRoot => {
                f.write_str("an action's construction chain is not invertible, so its root cannot be captured")
            }
            Self::Attach(source) => write!(f, "action attachment: {source}"),
            Self::InvalidAngle => f.write_str("an action produced an angle that cannot be normalized"),
            Self::InvalidClipTiming => f.write_str("clip timing is outside the supported frame range"),
            Self::InvalidWaitTiming => f.write_str("wait timing cannot advance safely"),
            Self::InvalidFaceTiming => f.write_str("face cue timing is outside the supported range"),
        }
    }
}

impl std::error::Error for ControllerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Attach(source) => Some(source),
            _ => None,
        }
    }
}

impl From<crate::actor::AttachError> for ControllerError {
    fn from(source: crate::actor::AttachError) -> Self {
        Self::Attach(source)
    }
}

/// Registered objects by original command name.
pub struct Objects<'a> {
    entries: Vec<(Name, Box<dyn Action + 'a>)>,
    indices: HashMap<&'a str, usize>,
}

impl<'a> Objects<'a> {
    /// Wraps the registered action objects in registry order.
    pub fn new(entries: Vec<(&'a str, Box<dyn Action + 'a>)>) -> Self {
        let mut indices = HashMap::with_capacity(entries.len());
        for (index, &(name, _)) in entries.iter().enumerate() {
            indices.entry(name).or_insert(index);
        }
        let entries = entries.into_iter().map(|(name, object)| (Name::shared(name), object)).collect();
        Self { entries, indices }
    }
    /// Index of the registered action object named `name`.
    fn index(&self, name: &str) -> Result<usize, ControllerError> {
        self.indices.get(name).copied().ok_or_else(|| ControllerError::UnregisteredAction(name.to_owned()))
    }
    /// Registry membership (`map[name]` lookup `00417720`).
    pub fn contains(&self, name: &str) -> bool {
        self.indices.contains_key(name)
    }
    /// Name of the registered object at `index`.
    pub fn name(&self, index: usize) -> &str {
        self.entries[index].0.as_str()
    }
    /// The registered name `name` as a command name, shared with the registry; `None` when no object has it.
    pub fn shared_name(&self, name: &str) -> Option<Name> {
        self.indices.get(name).map(|&index| self.command_name(index))
    }
    /// Name of the registered object at `index` as a command name; cloning it allocates nothing.
    pub fn command_name(&self, index: usize) -> Name {
        self.entries[index].0.clone()
    }
    /// Mutable access to the object at `index`.
    pub fn get_mut(&mut self, index: usize) -> &mut (dyn Action + 'a) {
        self.entries[index].1.as_mut()
    }
    /// Observable words of the object at `index`.
    pub fn snapshot(&self, index: usize) -> [u32; 7] {
        self.entries[index].1.words()
    }
    /// Walk motion of the object at `index`, if it is a walk.
    pub fn walk_motion(&self, index: usize) -> Option<WalkMotion> {
        self.entries[index].1.walk_motion()
    }
    pub(crate) fn hold(&self, index: usize, ahead: f32, pose: &mut crate::actor::PoseWords) -> bool {
        self.entries[index].1.hold(ahead, pose)
    }
    pub(crate) fn releases(&self, index: usize) -> Option<usize> {
        self.entries[index].1.releases()
    }
    pub(crate) fn clip_period(&self, index: usize) -> Option<f32> {
        self.entries[index].1.clip_period()
    }
}

/// Controller update phase (CONFIRMED). Source: controller update `00402170`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ControllerMode {
    /// Select the next queued action, if any. Source: controller update `00402170`, state 0.
    #[default]
    Idle,
    /// Update the current action. Source: controller update `00402170`, state 1.
    Running,
    /// Blend the current and pending actions. Source: controller update `00402170`, state 2.
    Blending,
}

impl ControllerMode {
    /// Original numeric state for external traces and diagnostics. Source: controller update `00402170`.
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Running => 1,
            Self::Blending => 2,
        }
    }
}

/// Controller owner state (`+10..+40` and queue `+24`).
#[derive(Debug, Default)]
pub struct Controller {
    queue: VecDeque<Command>,
    deferred: Option<usize>,
    current: Option<usize>,
    state: ControllerMode,
    pending: Option<usize>,
    pending_valid: bool,
    blend: bool,
    blend_start: f32,
    bound: f32,
    progress: f32,
}

/// Maximum number of queued commands accepted in a routine image.
const MAX_ROUTINE_QUEUE: usize = 4096;

impl Controller {
    /// A controller whose queue has the room for `commands` queued commands.
    pub fn with_queue_capacity(commands: usize) -> Self {
        Self { queue: VecDeque::with_capacity(commands), ..Self::default() }
    }

    /// Queue insertion `00401b60`: `blend` is enqueued without a lookup, and so is the hidden-content `face`; any other
    /// name absent from the registry is rejected (`AL=0`, `00401bb7`) and nothing is queued.
    pub fn push(&mut self, command: &Command, objects: &Objects<'_>) -> bool {
        if command.name != tokens::BLEND
            && command.name != tokens::FACE
            && !command.name.is_cue()
            && !objects.contains(&command.name)
        {
            return false;
        }
        self.queue.push_back(command.clone());
        true
    }
    /// Debug: abandons the running action and the queue, taking the transition an action that completes takes
    /// (the action is retired at the next update and the next queued command is consumed). The pose is not
    /// finished: the next action starts from wherever this one stopped.
    pub fn interrupt(&mut self) {
        self.queue.clear();
        self.pending = None;
        self.pending_valid = false;
        if let Some(current) = self.current.take() {
            self.deferred = Some(current);
        }
        self.state = ControllerMode::Idle;
        self.blend = false;
    }
    /// The queued gifts and counts.
    pub(crate) fn progression_cues(&self) -> impl Iterator<Item = &Command> {
        self.queue.iter().filter(|command| command.name.changes_progression())
    }
    /// Takes [`Self::progression_cues`] out of the queue.
    pub(crate) fn take_progression_cues(&mut self) -> Vec<Command> {
        let cues = self.progression_cues().cloned().collect();
        self.queue.retain(|command| !command.name.changes_progression());
        cues
    }
    /// Puts `cues` ahead of the queue, in their order.
    pub(crate) fn push_front(&mut self, cues: Vec<Command>) {
        for cue in cues.into_iter().rev() {
            self.queue.push_front(cue);
        }
    }
    /// True when no command is queued.
    pub fn queue_is_empty(&self) -> bool {
        self.queue.is_empty()
    }
    /// Number of queued commands.
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }
    /// Names of queued commands, in order.
    pub fn queue_names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.queue.iter().map(|node| node.name.as_str())
    }
    /// Index of the running action.
    pub fn current(&self) -> Option<usize> {
        self.current
    }
    /// Index of the pending action.
    pub fn pending(&self) -> Option<usize> {
        self.pending
    }
    /// Index of the action awaiting deferred release.
    pub fn deferred(&self) -> Option<usize> {
        self.deferred
    }
    /// Controller update phase. Source: controller update `00402170`.
    pub fn state(&self) -> ControllerMode {
        self.state
    }
    /// Blend bound for the current transition.
    pub fn bound(&self) -> f32 {
        self.bound
    }
    /// Blend progress for the current transition.
    pub fn progress(&self) -> f32 {
        self.progress
    }
    /// Blend start time for the current transition.
    pub fn blend_start(&self) -> f32 {
        self.blend_start
    }
    /// Whether a blend is in progress.
    pub fn blending(&self) -> bool {
        self.blend
    }

    fn valid_routine_blend(&self) -> bool {
        if self.state != ControllerMode::Blending {
            return true;
        }
        let mut bound = self.bound;
        if !self.pending_valid {
            for command in &self.queue {
                if command.name == tokens::BLEND {
                    bound = command.params.get(1).map_or(0.0, Token::number);
                } else if command.name != tokens::FACE && !command.name.is_cue() {
                    break;
                }
            }
        }
        bound.is_finite() && bound != 0.0 && (self.progress / bound).is_finite()
    }

    /// Peek mode of `00401eb0`: (preceding blend found, first mapped object).
    fn peek(&self, objects: &Objects<'_>) -> Result<(bool, Option<usize>), ControllerError> {
        let mut found = false;
        for node in &self.queue {
            if node.name == tokens::BLEND {
                found = true;
            } else if node.name != tokens::FACE && !node.name.is_cue() {
                return Ok((found, Some(objects.index(&node.name)?)));
            }
        }
        Ok((found, None))
    }

    /// Consume mode of `00401eb0`.
    fn consume(
        &mut self,
        objects: &mut Objects<'_>,
        actor: &mut ActorState<'_>,
        predicate: &mut dyn FnMut(&ActorState<'_>, &str, &Command) -> Predicate,
        witness: &mut Option<&mut dyn FnMut(ActionWitness)>,
    ) -> Result<Option<usize>, ControllerError> {
        let mut index = 0;
        let mut chosen = None;
        while index < self.queue.len() {
            if self.queue[index].name == tokens::BLEND {
                let params = &self.queue[index].params;
                self.blend_start = params.first().map_or(0.0, Token::number);
                self.bound = params.get(1).map_or(0.0, Token::number);
                self.blend = true;
                index += 1;
                continue;
            }
            if self.queue[index].name == tokens::FACE {
                // Not an action: its cues start with the action it precedes, and it never takes part in a blend.
                actor.show_face(self.queue[index].params)?;
                index += 1;
                continue;
            }
            if self.queue[index].name.is_audio_event() {
                if let Some(witness) = witness.as_mut() {
                    witness(ActionWitness::Sound { name: self.queue[index].name.clone() });
                }
                index += 1;
                continue;
            }
            if let Some(event) = CallbackEvent::of_cue(&self.queue[index]) {
                actor.callbacks.push(event);
                index += 1;
                continue;
            }
            let object = objects.index(&self.queue[index].name)?;
            let context = self.deferred.map_or("", |deferred| objects.name(deferred));
            let command = Command { name: objects.command_name(object), params: self.queue[index].params };
            match predicate(actor, context, &command) {
                Predicate::Replace(output) => {
                    self.queue[index] = output;
                }
                Predicate::Insert(output) => {
                    self.queue.insert(index, output);
                }
                Predicate::Dispatch => {
                    objects.get_mut(object).set(&self.queue[index].params, actor)?;
                    if let Some(witness) = witness.as_mut() {
                        witness(ActionWitness::Dispatch { index: object });
                    }
                    chosen = Some(object);
                    index += 1;
                    break;
                }
            }
        }
        self.queue.drain(..index);
        Ok(chosen)
    }

    /// One controller update `00402170(dt)`.
    ///
    /// # Errors
    /// A queued command names an action that is not registered, or an action's setter cannot capture its root.
    pub fn update(
        &mut self,
        dt: f32,
        objects: &mut Objects<'_>,
        actor: &mut ActorState<'_>,
        predicate: &mut dyn FnMut(&ActorState<'_>, &str, &Command) -> Predicate,
    ) -> Result<(), ControllerError> {
        self.update_with_witness(dt, objects, actor, predicate, None)
    }

    /// Runs one controller update, optionally observing accepted dispatches and running clip cursor spans.
    ///
    /// # Errors
    /// A queued command names an unregistered action, or its setter cannot capture its root.
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    pub fn update_with_witness(
        &mut self,
        dt: f32,
        objects: &mut Objects<'_>,
        actor: &mut ActorState<'_>,
        predicate: &mut dyn FnMut(&ActorState<'_>, &str, &Command) -> Predicate,
        mut witness: Option<&mut dyn FnMut(ActionWitness)>,
    ) -> Result<(), ControllerError> {
        let dt_animation = dt * crate::original::ANIMATION_DELTA_SCALE;
        if self.state == ControllerMode::Idle {
            if !self.pending_valid {
                self.pending = self.consume(objects, actor, predicate, &mut witness)?;
                self.pending_valid = self.pending.is_some();
            }
            self.current = self.pending.take();
            self.state = if self.pending_valid { ControllerMode::Running } else { ControllerMode::Idle };
            self.pending_valid = false;
        }
        // The original at 004021d7 returns before deferred release when selection leaves state zero.
        if self.state == ControllerMode::Idle {
            return Ok(());
        }
        let mut done = false;
        if self.state == ControllerMode::Blending {
            if !self.pending_valid {
                self.pending = self.consume(objects, actor, predicate, &mut witness)?;
                // The queue holds the non-blend command `peek` saw, so a consume finds an object; were it ever empty,
                // the flag must still say so, or the next idle update would enter state 1 with no current action.
                self.pending_valid = self.pending.is_some();
            }
            let ratio = self.progress / self.bound;
            // Proof: state 2 is entered only from state 1 (where `current` is Some) and left only together with
            // `current.take()` (end of this update) or `interrupt`, which also resets the state to 0.
            #[expect(
                clippy::expect_used,
                reason = "state 2 is entered only from state 1, which has a current action; see the proof above"
            )]
            let current = self.current.expect("blend state has a current action");
            objects.get_mut(current).prepare(true, actor);
            if let Some(pending) = self.pending {
                objects.get_mut(pending).prepare(true, actor);
            }
            actor.pose.begin_blend();
            objects.get_mut(current).update(0.0, true, 1.0 - ratio, actor)?;
            if let Some(pending) = self.pending {
                objects.get_mut(pending).update(0.0, true, ratio, actor)?;
            }
            actor.pose.end_blend();
            if let Some(pending) = self.pending {
                objects.get_mut(pending).finish(true, actor);
            }
            objects.get_mut(current).finish(true, actor);
            self.progress += dt_animation;
            done = !(self.progress < self.bound - 1.0);
        } else if self.state == ControllerMode::Running {
            // Proof: `state` becomes 1 only in the idle branch above, from `pending_valid`. `pending_valid` is set
            // only as `pending.is_some()` (both assignments) and cleared with `pending` (`interrupt`, the idle
            // `take`), so it implies `pending` is Some, and that branch moves it into `current`. `current` is
            // cleared only together with `state = 0` (end of this update and `interrupt`).
            #[expect(
                clippy::expect_used,
                reason = "state 1 is entered only with a consumed current action; see the proof above"
            )]
            let current = self.current.expect("running state has a current action");
            objects.get_mut(current).prepare(false, actor);
            let from = if witness.is_some() { objects.get_mut(current).clip_cursor() } else { None };
            let keep = objects.get_mut(current).update(dt_animation, false, 1.0, actor)?;
            if let Some(from) = from
                && let Some(to) = objects.get_mut(current).clip_cursor()
                && let Some(witness) = witness.as_mut()
            {
                witness(ActionWitness::Frame { index: current, from, to });
            }
            if !keep {
                match self.peek(objects)? {
                    (true, Some(next)) if objects.name(next) != objects.name(current) => {
                        self.progress = 1.0;
                        self.state = ControllerMode::Blending;
                    }
                    _ => done = true,
                }
            }
            objects.get_mut(current).finish(false, actor);
        }
        if let Some(retired) = self.deferred.take() {
            objects.get_mut(retired).retire(actor)?;
        }
        if done {
            self.deferred = self.current.take();
            self.state = ControllerMode::Idle;
            self.blend = false;
        }
        Ok(())
    }
}

impl Controller {
    pub(crate) fn write_routine(
        &self,
        objects: &Objects<'_>,
        out: &mut crate::simulation::routine::Writer,
    ) -> Result<(), crate::simulation::RoutineError> {
        use crate::simulation::RoutineError;
        if self.queue.len() > MAX_ROUTINE_QUEUE || !self.valid_routine_blend() {
            return Err(RoutineError::Invalid);
        }
        out.len(objects.entries.len())?;
        for (name, object) in &objects.entries {
            out.text(name)?;
            for word in object.routine_state().ok_or(RoutineError::Invalid)? {
                out.u32(word);
            }
        }
        for index in [self.deferred, self.current, self.pending] {
            match index {
                Some(index) => {
                    let name = objects.name(index);
                    if matches!(name, "japanet" | "ending" | "eaten") {
                        return Err(RoutineError::UnsafeChain);
                    }
                    out.bool(true);
                    out.text(name)?;
                }
                None => out.bool(false),
            }
        }
        out.u32(u32::from(self.state.as_u8()));
        out.bool(self.pending_valid);
        out.bool(self.blend);
        out.f32(self.blend_start);
        out.f32(self.bound);
        out.f32(self.progress);
        out.len(self.queue.len())?;
        for command in &self.queue {
            if matches!(command.name.as_str(), "japanet" | "ending" | "eaten") {
                return Err(RoutineError::UnsafeChain);
            }
            // No registered action has an empty name. Keep the stock routine layout for ordinary commands: a cue is an
            // empty name followed by its text, a wardrobe change with `+` or `-` before the accessory, a prop change with
            // `>` (show), `<` (hide) or `^` (play a clip) before the element, a speech balloon with `!` before the speech, a gift with `*`
            // before the item, a count with `#` before the counter, a camera shot with `@` before the shot, the room
            // light as `~`, the clock as `=`, a screen effect with `%` before its name.
            if let Some((key, wear)) = command.name.wardrobe() {
                out.text("")?;
                out.text(&format!("{}{key}", if wear { '+' } else { '-' }))?;
            } else if let Some((element, shown)) = command.name.prop() {
                out.text("")?;
                out.text(&format!("{}{element}", if shown { '>' } else { '<' }))?;
            } else if let Some(element) = command.name.played_prop() {
                out.text("")?;
                out.text(&format!("^{element}"))?;
            } else if let Some(speech) = command.name.speech() {
                out.text("")?;
                out.text(&format!("!{speech}"))?;
            } else if let Some(name) = command.name.camera_shot() {
                out.text("")?;
                out.text(&format!("@{name}"))?;
            } else if command.name.is_room_light() {
                out.text("")?;
                out.text("~")?;
            } else if command.name.is_clock() {
                out.text("")?;
                out.text("=")?;
            } else if let Some(name) = command.name.screen_effect() {
                out.text("")?;
                out.text(&format!("%{name}"))?;
            } else if let Some(key) = command.name.gift() {
                out.text("")?;
                out.text(&format!("*{key}"))?;
            } else if let Some(key) = command.name.counter() {
                out.text("")?;
                out.text(&format!("#{key}"))?;
            } else {
                if command.name.is_audio_event() {
                    out.text("")?;
                }
                out.text(&command.name)?;
            }
            out.params(&command.params)?;
        }
        Ok(())
    }

    pub(crate) fn read_routine(
        &mut self,
        objects: &mut Objects<'_>,
        input: &mut crate::simulation::routine::Reader<'_>,
    ) -> Result<(), crate::simulation::RoutineError> {
        use crate::simulation::RoutineError;
        let count = input.len(objects.entries.len())?;
        if count != objects.entries.len() {
            return Err(RoutineError::Invalid);
        }
        for (name, object) in &mut objects.entries {
            if *name != input.text(256)? {
                return Err(RoutineError::Invalid);
            }
            let mut state = [0; 16];
            for word in &mut state {
                *word = input.u32()?;
            }
            if !object.restore_routine_state(state) {
                return Err(RoutineError::Invalid);
            }
        }
        let mut indices = [None; 3];
        for slot in &mut indices {
            if input.bool()? {
                let name = input.text(256)?;
                if matches!(name, "japanet" | "ending" | "eaten") {
                    return Err(RoutineError::UnsafeChain);
                }
                *slot = Some(objects.index(name).map_err(|_| RoutineError::Invalid)?);
            }
        }
        let mode = match input.u32()? {
            0 => ControllerMode::Idle,
            1 => ControllerMode::Running,
            2 => ControllerMode::Blending,
            _ => return Err(RoutineError::Invalid),
        };
        let pending_valid = input.bool()?;
        let blend = input.bool()?;
        let blend_start = input.f32()?;
        let bound = input.f32()?;
        let progress = input.f32()?;
        if [blend_start, bound, progress].iter().any(|v| !v.is_finite())
            || (mode != ControllerMode::Idle && indices[1].is_none())
            || (pending_valid != indices[2].is_some())
        {
            return Err(RoutineError::Invalid);
        }
        let count = input.len(MAX_ROUTINE_QUEUE)?;
        let mut queue = VecDeque::with_capacity(count.max(64));
        for _ in 0..count {
            let name = input.text(256)?;
            if matches!(name, "japanet" | "ending" | "eaten") {
                return Err(RoutineError::UnsafeChain);
            }
            let name = match name {
                tokens::BLEND => Name::fixed(tokens::BLEND),
                tokens::FACE => Name::fixed(tokens::FACE),
                "" => {
                    let cue = input.text(256)?;
                    let change = cue.strip_prefix('+').map(|key| (key, true));
                    match change.or_else(|| cue.strip_prefix('-').map(|key| (key, false))) {
                        Some((key, wear)) if !key.is_empty() => Name::wardrobe_change(key, wear),
                        None if cue.len() > 1 && cue.starts_with('>') => Name::prop_change(&cue[1..], true),
                        None if cue.len() > 1 && cue.starts_with('<') => Name::prop_change(&cue[1..], false),
                        None if cue.len() > 1 && cue.starts_with('^') => Name::prop_play(&cue[1..]),
                        None if cue.len() > 1 && cue.starts_with('!') => Name::say(&cue[1..]),
                        None if cue.len() > 1 && cue.starts_with('@') => Name::shot(&cue[1..]),
                        None if cue.len() > 1 && cue.starts_with('*') => Name::give(&cue[1..]),
                        None if cue.len() > 1 && cue.starts_with('#') => Name::count(&cue[1..]),
                        None if cue == "~" => Name::room_light(),
                        None if cue == "=" => Name::clock(),
                        None if cue.len() > 1 && cue.starts_with('%') => Name::screen(&cue[1..]),
                        None if cue.split_once(':').is_some_and(|(owner, slug)| {
                            openosaka_content::is_valid_slug(owner) && openosaka_content::is_valid_slug(slug)
                        }) =>
                        {
                            Name::audio_event(cue)
                        }
                        _ => return Err(RoutineError::Invalid),
                    }
                }
                _ => objects.command_name(objects.index(name).map_err(|_| RoutineError::Invalid)?),
            };
            let params = input.params()?;
            queue.push_back(Command { name, params });
        }
        let restored = Self {
            queue,
            deferred: indices[0],
            current: indices[1],
            state: mode,
            pending: indices[2],
            pending_valid,
            blend,
            blend_start,
            bound,
            progress,
        };
        if !restored.valid_routine_blend() {
            return Err(RoutineError::Invalid);
        }
        *self = restored;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routine_blend_checks_the_bound_that_will_be_used() {
        let mut controller = Controller { state: ControllerMode::Blending, pending_valid: true, ..Default::default() };
        assert!(!controller.valid_routine_blend());
        controller.bound = 2.0;
        assert!(controller.valid_routine_blend());
        controller.pending_valid = false;
        controller.bound = 0.0;
        controller.queue.push_back(Command { name: "blend".into(), params: Params::words(&["0", "2"]) });
        controller.queue.push_back(Command { name: "wait".into(), params: Params::words(&["1"]) });
        assert!(controller.valid_routine_blend());
        controller.queue[0].params = Params::words(&["0", "0"]);
        assert!(!controller.valid_routine_blend());
    }

    #[test]
    fn decimal_prefixes_cover_sign_exponents_overflow_and_unicode_suffixes() {
        for (text, expected) in [
            ("\r\n +.125e2tail", 12.5),
            ("-3.e-2t", -0.03),
            ("1e+tail", 1.0),
            ("1e-0é", 1.0),
            (".e5", 0.0),
            ("+inf", 0.0),
            ("1e9999", f32::INFINITY),
            ("-1e9999", f32::NEG_INFINITY),
            ("1e-9999", 0.0),
        ] {
            assert_eq!(parse_float_prefix(text), expected, "{text:?}");
        }
        assert_eq!(parse_float_prefix("-0").to_bits(), (-0.0_f32).to_bits());
    }

    #[test]
    fn clip_timing_rejects_unrepresentable_bounds_and_invalid_restores() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2_147_483_648.0, -2_147_483_648.0] {
            let mut clip = Clip::new(1.0);
            assert_eq!(clip.set_params(&[Token::float(value)]), Err(ControllerError::InvalidClipTiming), "{value}");
            assert!(!clip.restore_routine_words([1, 0.0_f32.to_bits(), value.to_bits()]), "{value}");
        }
        for value in [2_147_483_520.0, -2_147_483_520.0, 0.0, 1.5] {
            let mut clip = Clip::new(1.0);
            assert!(clip.set_params(&[Token::float(value)]).is_ok(), "{value}");
            assert!(clip.restore_routine_words([1, 0.0_f32.to_bits(), value.to_bits()]), "{value}");
        }
        let mut clip = Clip::with_state(1, f32::INFINITY, 1.0);
        assert_eq!(
            clip.set_params(&[Token::text("1"), Token::text("continue")]),
            Err(ControllerError::InvalidClipTiming)
        );
    }
}
