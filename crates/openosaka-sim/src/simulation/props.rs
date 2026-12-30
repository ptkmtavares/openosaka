//! The clips the mods' props play by themselves: what `clip`, `leave` and `moves` of a `prop` say and `a.play` asks for.
//! Which clip a prop is at, and since when, is kept here, because a prop that leaves is hidden when its clip ends. The
//! scene poses it. Not in the original.

use super::Simulation;
use super::routine::RoutineError;
use crate::actor::ChainPose;
use crate::registry::RegistryError;
use crate::tables::Tables;
use openosaka_content::ContentStore;
use std::sync::Arc;

/// What a prop is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    /// It plays its own `clip`, or rests without one.
    Own,
    /// It plays one of its `moves`, by its place among the clips of the prop.
    Move(usize),
    /// It plays its `leave`, by its place, and is hidden at the end.
    Leaving(usize),
}

/// A prop with clips of its own.
#[derive(Debug)]
struct Life {
    /// Its place among the props the rules declare.
    prop: usize,
    element: Arc<str>,
    /// The transform of the pose that holds the element's gate, by index: a search by name costs too much at every update.
    gate: usize,
    /// The frames of each of its clips, in the order of `PropDef::clips`.
    periods: Vec<f32>,
    /// Whether the first of them is its `clip`.
    has_clip: bool,
    loop_from: Option<f32>,
    leave: Option<usize>,
    doing: Doing,
    /// The update it has shown since; `None` while it is hidden.
    shown_at: Option<u64>,
    /// The update it began what it is doing at.
    since: u64,
}

/// What a prop that shows plays now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropClip {
    /// Its place among the props the rules declare.
    pub prop: usize,
    /// The clip's place among those of the prop, `None` when the prop rests.
    pub clip: Option<usize>,
    /// The frame of the clip.
    pub frame: f32,
    /// How many updates it has shown for.
    pub shown_for: u64,
    /// How many updates it has been at this clip for: as many as `shown_for` when it began with it.
    pub clip_for: u64,
}

impl Life {
    /// The frame of its own clip `ticks` updates after it showed.
    fn own_frame(&self, ticks: u64) -> f32 {
        let (period, at) = (self.periods[0], ticks as f32);
        match self.loop_from {
            _ if at < period => at,
            Some(from) => from + (ticks as f64 - f64::from(from)).rem_euclid(f64::from(period - from)) as f32,
            None => period,
        }
    }

    fn playing(&self, now: u64) -> Option<PropClip> {
        let shown_for = now.saturating_sub(self.shown_at?);
        let clip_for = now.saturating_sub(self.since);
        let (clip, frame) = match self.doing {
            Doing::Own => (self.has_clip.then_some(0), if self.has_clip { self.own_frame(shown_for) } else { 0.0 }),
            Doing::Move(clip) | Doing::Leaving(clip) => (Some(clip), clip_for as f32),
        };
        Some(PropClip { prop: self.prop, clip, frame, shown_for, clip_for })
    }
}

/// The props that have clips of their own.
#[derive(Debug, Default)]
pub(super) struct Props {
    lives: Vec<Life>,
}

impl Props {
    /// Those the rules declare, with clips read from `store`; `pose` holds their elements.
    pub(super) fn new(tables: &Tables<'_>, store: &ContentStore, pose: &ChainPose<'_>) -> Result<Self, RegistryError> {
        let mut lives = Vec::new();
        for (prop, declared) in tables.ruleset().tables().catalog.props.iter().enumerate() {
            let periods = declared
                .clips()
                .map(|group| match store.load_anim(group) {
                    Ok(clip) => Ok(clip.period),
                    Err(source) => Err(RegistryError::Clip { name: group.to_owned(), source }),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let gate = pose.transforms().iter().position(|transform| transform.name() == declared.element);
            let Some(gate) = gate.filter(|_| !periods.is_empty()) else { continue };
            lives.push(Life {
                prop,
                element: declared.element.as_str().into(),
                gate,
                has_clip: declared.clip.is_some(),
                // A loop has at least one frame, whatever the clip that is installed now has.
                loop_from: declared.loop_from.map(|from| from as f32).filter(|&from| from + 1.0 <= periods[0]),
                periods,
                leave: declared.leave_place(),
                doing: Doing::Own,
                shown_at: None,
                since: 0,
            });
        }
        Ok(Self { lives })
    }
}

/// Whether the render gate of the transform `index` is open.
fn shows(pose: &ChainPose<'_>, index: usize) -> bool {
    pose.transform(index).is_some_and(|transform| transform.render_gate() != 0.0)
}

impl Simulation<'_> {
    /// What each prop that shows and has clips of its own plays now.
    pub fn prop_clips(&self) -> impl Iterator<Item = PropClip> {
        let now = self.updates.saturating_sub(1);
        self.props.lives.iter().filter_map(move |life| life.playing(now))
    }

    fn life(&mut self, element: &str) -> Option<&mut Life> {
        self.props.lives.iter_mut().find(|life| *life.element == *element)
    }

    /// `a.show` and `a.hide`. One that was leaving comes in again.
    pub(super) fn show_prop(&mut self, element: &str, shown: bool) {
        let now = self.updates;
        if let Some(life) = self.life(element) {
            match (shown, life.doing, life.leave) {
                (true, Doing::Leaving(_), _) => {
                    life.doing = Doing::Own;
                    life.shown_at = Some(now);
                    life.since = now;
                }
                (false, Doing::Leaving(_), _) => return,
                (false, _, Some(clip)) if life.shown_at.is_some() => {
                    life.doing = Doing::Leaving(clip);
                    life.since = now;
                    return;
                }
                _ => {}
            }
        }
        self.actor.pose.set_gate(element, if shown { 1.0 } else { 0.0 });
    }

    /// `a.play`: the clip at `clip` among those of the prop, once.
    pub(super) fn play_prop(&mut self, element: &str, clip: usize) {
        let now = self.updates;
        let pose = &self.actor.pose;
        if let Some(life) = self.props.lives.iter_mut().find(|life| *life.element == *element)
            && shows(pose, life.gate)
            && clip < life.periods.len()
            && !matches!(life.doing, Doing::Leaving(_))
        {
            life.doing = Doing::Move(clip);
            life.since = now;
        }
    }

    /// Starts the clips of the props that have shown, returns the ones whose move has ended to their own clip and hides
    /// the ones that have left. A clip of hers can show and hide a prop too, so the gate is what says.
    pub(super) fn advance_props(&mut self) {
        let now = self.updates;
        for life in &mut self.props.lives {
            if !shows(&self.actor.pose, life.gate) {
                life.shown_at = None;
                life.doing = Doing::Own;
                continue;
            }
            if life.shown_at.is_none() {
                life.shown_at = Some(now);
                life.since = now;
            }
            let over = |clip: usize| now.saturating_sub(life.since) as f32 >= life.periods[clip];
            match life.doing {
                Doing::Move(clip) if over(clip) => {
                    life.doing = Doing::Own;
                    life.since = now;
                }
                Doing::Leaving(clip) if over(clip) => {
                    self.actor.pose.set_gate(&life.element, 0.0);
                    life.shown_at = None;
                    life.doing = Doing::Own;
                }
                _ => {}
            }
        }
    }

    /// A routine image holds which props show and not what they play, so one that is leaving would stay.
    pub(super) fn check_props_can_be_kept(&self) -> Result<(), RoutineError> {
        let leaving = self.props.lives.iter().any(|life| matches!(life.doing, Doing::Leaving(_)));
        if leaving { Err(RoutineError::UnsafeChain) } else { Ok(()) }
    }
}
