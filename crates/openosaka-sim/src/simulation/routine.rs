//! Bounded, renderer-independent routine checkpoints.
use super::Simulation;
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
const MAX_IMAGE: usize = 4 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"OSROUT01";

pub(crate) struct Writer {
    bytes: Vec<u8>,
}
impl Writer {
    fn new() -> Self {
        Self { bytes: MAGIC.to_vec() }
    }
    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub(crate) fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }
    pub(crate) fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }
    pub(crate) fn len(&mut self, value: usize) -> Result<(), RoutineError> {
        self.u32(u32::try_from(value).map_err(|_| RoutineError::Invalid)?);
        Ok(())
    }
    pub(crate) fn text(&mut self, value: &str) -> Result<(), RoutineError> {
        self.len(value.len())?;
        self.bytes.extend_from_slice(value.as_bytes());
        Ok(())
    }
    fn finish(self) -> Result<Vec<u8>, RoutineError> {
        if self.bytes.len() > MAX_IMAGE { Err(RoutineError::Invalid) } else { Ok(self.bytes) }
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, RoutineError> {
        if bytes.len() > MAX_IMAGE || bytes.len() < MAGIC.len() {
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
    fn finish(&self) -> Result<(), RoutineError> {
        if self.offset == self.bytes.len() { Ok(()) } else { Err(RoutineError::Invalid) }
    }
}

impl Simulation<'_> {
    /// Encodes renderer-independent routine state, without the authoritative wallet or inventory.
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
        self.actor.pose.write_routine(&mut out)?;
        self.controller.write_routine(&self.objects, &mut out)?;
        out.finish()
    }

    /// Restores a routine from the same content and build, keeping the current durable progress.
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
            || self.clock.ratio != crate::world::WorldClock::default().ratio
        {
            return Err(RoutineError::Invalid);
        }
        self.lighting = self.clock.lighting();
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
        self.brain.history.read_routine(&mut input)?;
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
        self.clothing = crate::clothing::routine_clothing(input.text(256)?).ok_or(RoutineError::Invalid)?;
        self.appearance.read_routine(&mut input)?;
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
        input.finish()?;
        self.actor.accumulator = crate::root::RootAccumulator::default();
        self.actor.callbacks.clear();
        self.audio.clear();
        Ok(())
    }
}
