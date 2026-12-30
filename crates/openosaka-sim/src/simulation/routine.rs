//! Bounded, renderer-independent routine checkpoints, and what she owes across the time the game is closed.
use super::Simulation;
use crate::action::{Command, Name};
use std::fmt;

/// Why a routine image cannot be captured or restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineError {
    /// The image is malformed, exceeds its bounds, or names an unavailable object.
    Invalid,
    /// The image uses a different checkpoint format version.
    Version,
    /// The simulation is in a shop, ending, or durable-consumption chain.
    UnsafeChain,
}

impl fmt::Display for RoutineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("invalid routine image"),
            Self::Version => f.write_str("unsupported routine image version"),
            Self::UnsafeChain => f.write_str("routine contains an unsafe progression chain"),
        }
    }
}
impl std::error::Error for RoutineError {}

/// Maximum encoded checkpoint size, independent of input lengths.
pub const MAX_ROUTINE_IMAGE_SIZE: usize = 4 * 1024 * 1024;
/// Format identifier for the checkpoint, including its active face cues.
const MAGIC: &[u8; 8] = b"OSROUT07";

pub(crate) const MAX_ROUTINE_CUES: usize = 4096;

/// What she owes from before the game closed: the gifts and counts still queued and the reactions still waiting. The
/// catch-up of the time in between runs without them, since it neither gives nor counts; the observed session gets them
/// back.
#[derive(Debug, Default)]
pub struct Owed {
    cues: Vec<Command>,
    reactions: Vec<usize>,
}

pub(crate) struct Writer {
    bytes: Vec<u8>,
    invalid: bool,
}
impl Writer {
    fn new() -> Self {
        Self { bytes: MAGIC.to_vec(), invalid: false }
    }
    fn append(&mut self, bytes: &[u8]) {
        if self.invalid || bytes.len() > MAX_ROUTINE_IMAGE_SIZE - self.bytes.len() {
            self.invalid = true;
            return;
        }
        if bytes.len() > self.bytes.capacity() - self.bytes.len() {
            let required = self.bytes.len() + bytes.len();
            let capacity = self.bytes.capacity().saturating_mul(2).max(required).min(MAX_ROUTINE_IMAGE_SIZE);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        self.bytes.extend_from_slice(bytes);
    }
    pub(crate) fn u32(&mut self, value: u32) {
        self.append(&value.to_le_bytes());
    }
    pub(crate) fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }
    pub(crate) fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }
    pub(crate) fn len(&mut self, value: usize) -> Result<(), RoutineError> {
        self.u32(u32::try_from(value).map_err(|_| RoutineError::Invalid)?);
        if self.invalid { Err(RoutineError::Invalid) } else { Ok(()) }
    }
    pub(crate) fn text(&mut self, value: &str) -> Result<(), RoutineError> {
        self.len(value.len())?;
        self.append(value.as_bytes());
        if self.invalid { Err(RoutineError::Invalid) } else { Ok(()) }
    }
    pub(crate) fn params(&mut self, params: &crate::action::Params) -> Result<(), RoutineError> {
        self.len(params.len())?;
        for token in params.iter() {
            if !token.number().is_finite() {
                return Err(RoutineError::Invalid);
            }
            if let Some(text) = token.as_text() {
                crate::action::Token::copy_of(text).map_err(|_| RoutineError::Invalid)?;
                self.bool(false);
                self.text(text)?;
            } else if let Some(value) = token.routine_float() {
                if !value.is_finite() {
                    return Err(RoutineError::Invalid);
                }
                self.bool(true);
                self.f32(value);
            } else {
                return Err(RoutineError::Invalid);
            }
        }
        Ok(())
    }
    fn finish(self) -> Result<Vec<u8>, RoutineError> {
        if self.invalid { Err(RoutineError::Invalid) } else { Ok(self.bytes) }
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, RoutineError> {
        if bytes.len() > MAX_ROUTINE_IMAGE_SIZE || bytes.len() < MAGIC.len() {
            return Err(RoutineError::Invalid);
        }
        if &bytes[..MAGIC.len()] != MAGIC {
            return Err(RoutineError::Version);
        }
        Ok(Self { bytes, offset: MAGIC.len() })
    }
    fn take(&mut self, len: usize) -> Result<&'a [u8], RoutineError> {
        let end = self.offset.checked_add(len).ok_or(RoutineError::Invalid)?;
        let value = self.bytes.get(self.offset..end).ok_or(RoutineError::Invalid)?;
        self.offset = end;
        Ok(value)
    }
    pub(crate) fn u32(&mut self) -> Result<u32, RoutineError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub(crate) fn f32(&mut self) -> Result<f32, RoutineError> {
        Ok(f32::from_bits(self.u32()?))
    }
    pub(crate) fn bool(&mut self) -> Result<bool, RoutineError> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RoutineError::Invalid),
        }
    }
    pub(crate) fn len(&mut self, max: usize) -> Result<usize, RoutineError> {
        let n = usize::try_from(self.u32()?).map_err(|_| RoutineError::Invalid)?;
        if n > max { Err(RoutineError::Invalid) } else { Ok(n) }
    }
    pub(crate) fn text(&mut self, max: usize) -> Result<&'a str, RoutineError> {
        let n = self.len(max)?;
        std::str::from_utf8(self.take(n)?).map_err(|_| RoutineError::Invalid)
    }
    pub(crate) fn params(&mut self) -> Result<crate::action::Params, RoutineError> {
        use crate::action::{MAX_PARAMS, Params, Token};
        let count = self.len(MAX_PARAMS)?;
        let mut tokens = [Token::text(""); MAX_PARAMS];
        for token in &mut tokens[..count] {
            *token = if self.bool()? {
                let value = self.f32()?;
                if !value.is_finite() {
                    return Err(RoutineError::Invalid);
                }
                Token::float(value)
            } else {
                Token::copy_of(self.text(MAX_ROUTINE_IMAGE_SIZE)?).map_err(|_| RoutineError::Invalid)?
            };
            let number = token.number();
            if !number.is_finite() {
                return Err(RoutineError::Invalid);
            }
        }
        Params::from_tokens(&tokens[..count]).map_err(|_| RoutineError::Invalid)
    }
    fn finish(&self) -> Result<(), RoutineError> {
        if self.offset == self.bytes.len() { Ok(()) } else { Err(RoutineError::Invalid) }
    }
}

impl<'a> Simulation<'a> {
    /// Takes what she owes out of the queue and the waiting reactions.
    pub fn take_owed(&mut self) -> Owed {
        // `split_off` leaves the queue of reactions the room it was given.
        Owed { cues: self.controller.take_progression_cues(), reactions: self.brain.pending.split_off(0) }
    }

    /// Encodes what she owes, which is kept apart from the routine image: it can be written when
    /// [`Self::routine_image`] cannot, and read by a run that does not resume the image.
    ///
    /// # Errors
    /// Returns [`RoutineError::Invalid`] if it cannot be represented.
    pub fn owed_image(&self) -> Result<Vec<u8>, RoutineError> {
        let mut out = Writer::new();
        out.len(self.brain.pending.len())?;
        for name in self.reaction_state().1 {
            out.text(name)?;
        }
        out.len(self.controller.progression_cues().count())?;
        for cue in self.controller.progression_cues() {
            let (gift, key) = match cue.name.gift() {
                Some(key) => (true, key),
                None => (false, cue.name.counter().ok_or(RoutineError::Invalid)?),
            };
            out.bool(gift);
            out.text(key)?;
            out.params(&cue.params)?;
        }
        out.finish()
    }

    /// Decodes [`Self::owed_image`] of the same content and build.
    ///
    /// # Errors
    /// Returns [`RoutineError`] for a malformed or incompatible image.
    pub fn read_owed(&self, bytes: &[u8]) -> Result<Owed, RoutineError> {
        let mut input = Reader::new(bytes)?;
        let mut owed = Owed::default();
        for _ in 0..input.len(self.rules.reactions().len())? {
            owed.reactions.push(self.read_reaction(&mut input)?);
        }
        for _ in 0..input.len(MAX_ROUTINE_CUES)? {
            let gift = input.bool()?;
            let key = input.text(256)?;
            let name = if gift { Name::give(key) } else { Name::count(key) };
            owed.cues.push(Command { name, params: input.params()? });
        }
        input.finish()?;
        Ok(owed)
    }

    /// The position of the reaction whose name comes next.
    fn read_reaction(&self, input: &mut Reader<'_>) -> Result<usize, RoutineError> {
        let name = input.text(256)?;
        self.rules.reactions().iter().position(|reaction| reaction.name == name).ok_or(RoutineError::Invalid)
    }

    /// Ends the catch-up: the observed session starts, with what she owes ahead of everything queued.
    pub fn begin_observed_routine(&mut self, owed: Owed) {
        self.updates = 0;
        self.brain.pending.extend(owed.reactions);
        self.controller.push_front(owed.cues);
        self.latch_reactions();
    }

    /// Encodes renderer-independent routine state, without the authoritative wallet or inventory. Of the durable
    /// progress it holds only the counters that reset when she wakes.
    ///
    /// # Errors
    /// Returns [`RoutineError::UnsafeChain`] when progression work is in flight, or
    /// [`RoutineError::Invalid`] if the state cannot be represented.
    pub fn routine_image(&self) -> Result<Vec<u8>, RoutineError> {
        if self.shop.is_open()
            || self.ending.is_some()
            || self.brain.shop_shown
            || self.brain.ending_started
            || !self.actor.callbacks.is_empty()
        {
            return Err(RoutineError::UnsafeChain);
        }
        let mut out = Writer::new();
        out.u32(self.rng.state());
        out.u32(u32::from(self.timing.updates()));
        out.f32(self.clock.seconds);
        out.f32(self.clock.ratio);
        out.bool(self.clock.flag);
        out.bool(self.context_flag);
        out.bool(self.hirahira);
        out.u32(self.updates as u32);
        out.u32((self.updates >> 32) as u32);
        out.f32(self.last_dt);
        for value in [self.brain.needs.sleepiness, self.brain.needs.hunger, self.brain.needs.restlessness] {
            out.f32(value);
        }
        self.brain.history.write_routine(&mut out)?;
        out.bool(self.brain.sleeping);
        out.bool(self.brain.in_nightwear);
        out.bool(self.brain.offers_suppressed);
        out.u32(match self.brain.world_flag_write {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        out.bool(self.brain.saved_seconds.is_some());
        if let Some(value) = self.brain.saved_seconds {
            out.f32(value);
        }
        let (reacting, pending) = self.reaction_state();
        out.bool(reacting.is_some());
        if let Some(name) = reacting {
            out.text(name)?;
        }
        out.len(self.brain.pending.len())?;
        for name in pending {
            out.text(name)?;
        }
        out.len(self.brain.counters.wake_values().count())?;
        for value in self.brain.counters.wake_values() {
            out.u32(value);
        }
        out.text(self.clothing)?;
        self.appearance.write_routine(&mut out)?;
        out.len(self.items.worn.len())?;
        for &worn in &self.items.worn {
            out.bool(worn);
        }
        for value in self.actor.instance {
            out.f32(value);
        }
        out.bool(self.actor.fade_color.is_some());
        if let Some(color) = self.actor.fade_color {
            for value in color {
                out.f32(value);
            }
        }
        out.bool(self.actor.room_flag.is_some());
        if let Some(value) = self.actor.room_flag {
            out.f32(value);
        }
        self.check_props_can_be_kept()?;
        self.actor.pose.write_routine(&mut out)?;
        self.controller.write_routine(&self.objects, &mut out)?;
        self.actor.write_face_routine(&mut out)?;
        self.write_speech(&mut out)?;
        self.write_shot(&mut out)?;
        self.write_room_light(&mut out)?;
        self.write_screen(&mut out)?;
        out.finish()
    }

    /// Restores a routine from the same content and build, keeping the current durable progress except the counters that
    /// reset when she wakes, which are as the image has them.
    ///
    /// A failed restore may have modified the simulation; the caller must discard and rebuild it.
    /// Content and build identity must be checked by the enclosing persistence format.
    ///
    /// # Errors
    /// Returns [`RoutineError`] for malformed, incompatible, or unsafe images.
    pub fn restore_routine(&mut self, bytes: &[u8]) -> Result<(), RoutineError> {
        if self.shop.is_open() || self.ending.is_some() {
            return Err(RoutineError::UnsafeChain);
        }
        let mut input = Reader::new(bytes)?;
        self.rng = crate::Rng::new(input.u32()?);
        let timing = u8::try_from(input.u32()?).map_err(|_| RoutineError::Invalid)?;
        self.timing = crate::StartupTiming::from_routine(timing).ok_or(RoutineError::Invalid)?;
        self.clock.seconds = input.f32()?;
        self.clock.ratio = input.f32()?;
        self.clock.flag = input.bool()?;
        if !self.clock.seconds.is_finite()
            || !(0.0..crate::original::DAY_SECONDS).contains(&self.clock.seconds)
            || self.clock.ratio != self.tables.world.start_ratio
        {
            return Err(RoutineError::Invalid);
        }
        self.lighting = self.clock.lighting(self.tables);
        if input.bool()? != self.context_flag || input.bool()? != self.hirahira {
            return Err(RoutineError::Invalid);
        }
        let low = u64::from(input.u32()?);
        let high = u64::from(input.u32()?);
        self.updates = low | (high << 32);
        if self.updates > i64::MAX as u64 {
            return Err(RoutineError::Invalid);
        }
        self.last_dt = input.f32()?;
        self.brain.needs.sleepiness = input.f32()?;
        self.brain.needs.hunger = input.f32()?;
        self.brain.needs.restlessness = input.f32()?;
        if [self.last_dt, self.brain.needs.sleepiness, self.brain.needs.hunger, self.brain.needs.restlessness]
            .iter()
            .any(|v| !v.is_finite())
        {
            return Err(RoutineError::Invalid);
        }
        self.brain.history.read_routine(&self.rules, &mut input)?;
        self.brain.sleeping = input.bool()?;
        self.brain.in_nightwear = input.bool()?;
        self.brain.offers_suppressed = input.bool()?;
        self.brain.world_flag_write = match input.u32()? {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => return Err(RoutineError::Invalid),
        };
        self.brain.saved_seconds = if input.bool()? {
            let value = input.f32()?;
            if !value.is_finite() || !(0.0..crate::original::DAY_SECONDS).contains(&value) {
                return Err(RoutineError::Invalid);
            }
            Some(value)
        } else {
            None
        };
        self.brain.shop_shown = false;
        self.brain.ending_started = false;
        self.brain.reacting = if input.bool()? { Some(self.read_reaction(&mut input)?) } else { None };
        self.brain.pending.clear();
        for _ in 0..input.len(self.rules.reactions().len())? {
            let index = self.read_reaction(&mut input)?;
            self.brain.pending.push(index);
        }
        let wake = self.brain.counters.wake_values().count();
        if input.len(wake)? != wake {
            return Err(RoutineError::Invalid);
        }
        for value in self.brain.counters.wake_values_mut() {
            *value = input.u32()?;
        }
        self.clothing = self.tables.clothing(input.text(256)?).ok_or(RoutineError::Invalid)?;
        self.appearance.read_routine(self.tables, &mut input)?;
        if input.len(self.items.worn.len())? != self.items.worn.len() {
            return Err(RoutineError::Invalid);
        }
        for (worn, candidate) in self.items.worn.iter_mut().zip(&self.items.candidates) {
            *worn = input.bool()?;
            if *worn && (!candidate.is_accessory || !candidate.owned) {
                return Err(RoutineError::Invalid);
            }
        }
        for value in &mut self.actor.instance {
            *value = input.f32()?;
            if !value.is_finite() || value.abs() > 10_000.0 {
                return Err(RoutineError::Invalid);
            }
        }
        self.actor.fade_color = if input.bool()? {
            let mut color = [0.0; 4];
            for value in &mut color {
                *value = input.f32()?;
                if !value.is_finite() {
                    return Err(RoutineError::Invalid);
                }
            }
            Some(color)
        } else {
            None
        };
        self.actor.room_flag = if input.bool()? {
            let value = input.f32()?;
            if value != 0.0 && value != 1.0 {
                return Err(RoutineError::Invalid);
            }
            Some(value)
        } else {
            None
        };
        self.actor.pose.read_routine(&mut input)?;
        self.controller.read_routine(&mut self.objects, &mut input)?;
        self.actor.read_face_routine(&mut input)?;
        self.read_speech(&mut input)?;
        self.read_shot(&mut input)?;
        self.read_room_light(&mut input)?;
        self.read_screen(&mut input)?;
        input.finish()?;
        self.actor.accumulator = crate::root::RootAccumulator::default();
        self.actor.callbacks.clear();
        self.audio.clear();
        self.latch_reactions();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Params;
    use crate::actor::{ActorState, ChainPose};
    use openosaka_content::{ModelAsset, TransformNode};

    fn model() -> ModelAsset {
        let transform = |name: &str| TransformNode {
            name: name.to_owned(),
            attribute: 1,
            scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            bind_tail: None,
        };
        ModelAsset {
            name: "OSAKA".to_owned(),
            nodes: Vec::new(),
            transforms: vec![transform("osakaRoot"), transform("koshi")],
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics: Default::default(),
            lights: Vec::new(),
        }
    }

    fn actor(model: &ModelAsset) -> ActorState<'_> {
        let mut pose = ChainPose::rest(model).unwrap();
        assert!(pose.seed_texture_selector("osaka_face", 2.0));
        ActorState::cold_start(pose)
    }

    #[test]
    fn writer_stops_before_exceeding_the_checkpoint_size_limit() {
        let mut writer = Writer::new();
        let payload = vec![0; MAX_ROUTINE_IMAGE_SIZE - MAGIC.len()];
        writer.append(&payload);
        assert_eq!(writer.bytes.len(), MAX_ROUTINE_IMAGE_SIZE);
        writer.u32(1);
        assert_eq!(writer.bytes.len(), MAX_ROUTINE_IMAGE_SIZE);
        assert!(matches!(writer.finish(), Err(RoutineError::Invalid)));

        let mut writer = Writer::new();
        let oversized = "x".repeat(MAX_ROUTINE_IMAGE_SIZE);
        assert!(writer.text(&oversized).is_err());
        assert_eq!(writer.bytes.len(), MAGIC.len() + 4);
        assert!(matches!(writer.finish(), Err(RoutineError::Invalid)));
    }

    #[test]
    fn restoring_reparented_roots_preserves_actor_classification() {
        use openosaka_content::{NodeReference, SceneNode};

        let mut model = model();
        model.nodes = vec![
            SceneNode {
                name: "osakaRoot".into(),
                attribute: 1,
                parent: None,
                children: vec![1],
                reference: NodeReference::Transform(0),
            },
            SceneNode {
                name: "koshi".into(),
                attribute: 1,
                parent: Some(0),
                children: vec![],
                reference: NodeReference::Transform(1),
            },
        ];
        model.roots = vec![0];
        let mut prop = model.clone();
        prop.name = "prop".into();
        prop.transforms.truncate(1);
        prop.transforms[0].name = "propRoot".into();
        prop.nodes = vec![SceneNode {
            name: "propRoot".into(),
            attribute: 1,
            parent: None,
            children: vec![],
            reference: NodeReference::Transform(0),
        }];
        prop.roots = vec![0];
        let make_pose = || ChainPose::rest(&model).unwrap().with_props(&[&prop]);
        let mut original = make_pose();
        original.attach(2, 0).unwrap();
        assert_eq!(original.roots(), (&[2][..], 0));
        let mut writer = Writer::new();
        original.write_routine(&mut writer).unwrap();
        let image = writer.finish().unwrap();
        let mut restored = make_pose();
        restored.read_routine(&mut Reader::new(&image).unwrap()).unwrap();
        assert_eq!(restored.roots(), (&[2][..], 0));
        assert_eq!(restored.parent(0), Some(2));
    }

    #[test]
    fn every_queued_cue_survives_a_routine_image() {
        use crate::action::{Command, Name};
        use crate::controller::{Controller, Objects};

        let mut objects = Objects::new(Vec::new());
        let mut original = Controller::default();
        for name in [
            Name::audio_event("tako:pop"),
            Name::wardrobe_change("greenCap", true),
            Name::wardrobe_change("greenCap", false),
            Name::prop_change("pick_root", true),
            Name::prop_change("pick_root", false),
            Name::say("TAKO_YUM"),
            Name::shot("tako:close"),
            Name::give("milk"),
            Name::count("tako:visits"),
        ] {
            assert!(original.push(&Command { name, params: Params::floats(&[2.0]) }, &objects));
        }
        let mut out = Writer::new();
        original.write_routine(&objects, &mut out).unwrap();
        let image = out.finish().unwrap();
        let mut restored = Controller::default();
        restored.read_routine(&mut objects, &mut Reader::new(&image).unwrap()).unwrap();
        // A cue read back as another kind, or without its parameters, is written differently.
        let mut out = Writer::new();
        restored.write_routine(&objects, &mut out).unwrap();
        assert_eq!(out.finish().unwrap(), image);
    }

    fn face(actor: &ActorState<'_>) -> f32 {
        actor.shown_texture_selectors().find(|(name, _)| *name == "osaka_face").unwrap().1
    }

    #[test]
    fn face_cues_survive_checkpoint_with_order_delay_and_elapsed_time() {
        let model = model();
        let mut original = actor(&model);
        original.show_face(Params::copy_of(&["0", "4", "100"]).unwrap()).unwrap();
        original.advance_face(20.0);
        original.show_face(Params::floats(&[30.0, 9.0, 40.0])).unwrap();
        let mut out = Writer::new();
        original.write_face_routine(&mut out).unwrap();
        let bytes = out.finish().unwrap();
        let mut restored = actor(&model);
        restored.show_face(Params::floats(&[0.0, 99.0, 1000.0])).unwrap();
        restored.read_face_routine(&mut Reader::new(&bytes).unwrap()).unwrap();
        for (advance, expected) in [(0.0, 4.0), (29.0, 4.0), (1.0, 9.0), (40.0, 4.0), (10.0, 2.0)] {
            restored.advance_face(advance);
            assert_eq!(face(&restored), expected);
        }
    }

    #[test]
    fn large_face_times_round_trip_and_advance() {
        let model = model();
        let mut original = actor(&model);
        original.show_face(Params::copy_of(&["0", "4", "2000000"]).unwrap()).unwrap();
        original.advance_face(1_500_000.0);
        let mut out = Writer::new();
        original.write_face_routine(&mut out).unwrap();
        let bytes = out.finish().unwrap();
        let mut restored = actor(&model);
        restored.read_face_routine(&mut Reader::new(&bytes).unwrap()).unwrap();
        assert_eq!(face(&restored), 4.0);
        restored.advance_face(500_000.0);
        assert_eq!(face(&restored), 2.0);

        let mut original = actor(&model);
        original.show_face(Params::floats(&[0.0, 4.0, 16_777_216.0])).unwrap();
        original.advance_face(16_777_200.0);
        let mut out = Writer::new();
        original.write_face_routine(&mut out).unwrap();
        let bytes = out.finish().unwrap();
        restored.read_face_routine(&mut Reader::new(&bytes).unwrap()).unwrap();
        restored.advance_face(crate::scheduler::INTERVAL_MS);
        assert_eq!(face(&restored), 2.0);
    }

    #[test]
    fn face_checkpoint_rejects_negative_elapsed_and_invalid_durations() {
        let model = model();
        for elapsed in [-f32::MAX, -1.0, 16_777_218.0, f32::NAN, f32::INFINITY] {
            let mut out = Writer::new();
            out.len(1).unwrap();
            out.f32(elapsed);
            out.params(&Params::floats(&[0.0, 4.0, 100.0])).unwrap();
            let bytes = out.finish().unwrap();
            assert!(actor(&model).read_face_routine(&mut Reader::new(&bytes).unwrap()).is_err(), "elapsed {elapsed}");
        }
        for params in [
            Params::floats(&[-1.0, 4.0, 100.0]),
            Params::floats(&[0.0, 4.0, -1.0]),
            Params::floats(&[0.0, 4.0, 16_777_218.0]),
            Params::floats(&[16_777_216.0, 4.0, 2.0]),
            Params::floats(&[f32::MAX, 4.0, f32::MAX]),
        ] {
            let mut original = actor(&model);
            assert!(matches!(original.show_face(params), Err(crate::controller::ControllerError::InvalidFaceTiming)));
            let mut out = Writer::new();
            out.len(1).unwrap();
            out.f32(0.0);
            out.params(&params).unwrap();
            let bytes = out.finish().unwrap();
            assert!(actor(&model).read_face_routine(&mut Reader::new(&bytes).unwrap()).is_err(), "{params:?}");
        }
        for params in [Params::floats(&[f32::NAN, 4.0, 100.0]), Params::floats(&[0.0, 4.0, f32::INFINITY])] {
            assert!(matches!(
                actor(&model).show_face(params),
                Err(crate::controller::ControllerError::InvalidFaceTiming)
            ));
        }
    }

    #[test]
    fn invalid_face_checkpoint_does_not_replace_active_cues() {
        let model = model();
        let mut restored = actor(&model);
        restored.show_face(Params::floats(&[0.0, 9.0, 100.0])).unwrap();
        let mut out = Writer::new();
        out.len(1).unwrap();
        out.f32(0.0);
        out.len(3).unwrap();
        for value in [0.0, 4.0, f32::NAN] {
            out.bool(true);
            out.f32(value);
        }
        let bytes = out.finish().unwrap();
        assert!(restored.read_face_routine(&mut Reader::new(&bytes).unwrap()).is_err());
        assert_eq!(face(&restored), 9.0);

        restored.advance_face(-1.0);
        assert!(restored.write_face_routine(&mut Writer::new()).is_err());
    }

    #[test]
    fn face_checkpoint_rejects_truncation_and_invalid_numbers() {
        let model = model();
        let mut original = actor(&model);
        original.show_face(Params::floats(&[0.0, 4.0, 100.0])).unwrap();
        let mut out = Writer::new();
        original.write_face_routine(&mut out).unwrap();
        let bytes = out.finish().unwrap();
        for end in MAGIC.len()..bytes.len() {
            let mut restored = actor(&model);
            assert!(restored.read_face_routine(&mut Reader::new(&bytes[..end]).unwrap()).is_err(), "length {end}");
        }
        for elapsed in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut damaged = bytes.clone();
            damaged[MAGIC.len() + 4..MAGIC.len() + 8].copy_from_slice(&elapsed.to_le_bytes());
            assert!(actor(&model).read_face_routine(&mut Reader::new(&damaged).unwrap()).is_err());
        }
    }
}
