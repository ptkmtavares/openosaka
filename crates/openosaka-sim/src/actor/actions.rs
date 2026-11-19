use super::{
    Action, ActorState, Clip, ControllerError, GroupTracks, Mat4, Token, Walk, begin_root, commit_root, query_tail,
    setter_root,
};
use crate::action::Params;

/// The clip timing a walk sets: `infinit`, and `continue` when the walk carries on from the one before.
const TIMING: Params = Params::words(&["infinit"]);
const TIMING_CONTINUED: Params = Params::words(&["infinit", "continue"]);
fn words(cursor: f32, position: [f32; 3], yaw: f32, stopped: bool, remaining: f32) -> [u32; 7] {
    [
        cursor.to_bits(),
        position[0].to_bits(),
        position[1].to_bits(),
        position[2].to_bits(),
        yaw.to_bits(),
        u32::from(stopped),
        remaining.to_bits(),
    ]
}

/// Clip action object (vtable `004e3650`).
pub struct ClipAction<'a> {
    /// Clip playing this action.
    pub clip: Clip,
    tracks: GroupTracks<'a>,
    stored: Mat4,
    zero_root: bool,
    /// Position `[f32; 3]`.
    pub position: [f32; 3],
    /// Yaw.
    pub yaw: f32,
}

impl<'a> ClipAction<'a> {
    /// Constructor `00403040`; `stored` from [`ChainPose::construct`], `zero_root` is byte `+10`.
    pub fn new(tracks: GroupTracks<'a>, stored: Mat4, zero_root: bool) -> Self {
        Self { clip: Clip::new(tracks.period), tracks, stored, zero_root, position: [0.0; 3], yaw: 0.0 }
    }
}

impl Action for ClipAction<'_> {
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        self.clip.set_params(params);
        let continued = params.get(1).and_then(Token::as_text) == Some("continue");
        (self.position, self.yaw) = setter_root(continued, self.zero_root, &self.stored, actor)?;
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        begin_root(blending, actor);
    }
    fn update(&mut self, dt: f32, additive: bool, weight: f32, actor: &mut ActorState<'_>) -> bool {
        let keep = self.clip.advance(dt);
        query_tail(&self.clip, &self.tracks, self.position, self.yaw, additive, weight, actor);
        keep
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        commit_root(blending, actor);
    }
    fn words(&self) -> [u32; 7] {
        words(self.clip.cursor(), self.position, self.yaw, false, 0.0)
    }
}

/// Item wrapper action (`00403e90`, vtable `004e3698`): the clip path plus `AddChild(parent=+7c, child=+80)`
/// (`00462fe0`). Byte `+0x78` (argument 7) selects the moment: `0` re-parents in the setter (`00404060`), nonzero in
/// the retire hook `vt+0c` (`004040d0`), which the controller calls on the retired action (`00402403`). The
/// `+7c/+80` nodes are the constructor's resolved names (`registry::WRAPPERS`, observed live); `None` when a name
/// is not an HGM transform of the loaded scene (e.g. the instance element `osaka_mdl_root`): the child's TRS zeroing
/// still runs, the unmodelled parent only skips the list move.
pub struct WrapperAction<'a> {
    clip: ClipAction<'a>,
    bind: (Option<usize>, Option<usize>),
    at_set: bool,
}

impl<'a> WrapperAction<'a> {
    /// Constructs a wrapper around `clip` with its bind pair and set/retire flag.
    pub fn new(clip: ClipAction<'a>, bind: (Option<usize>, Option<usize>), at_set: bool) -> Self {
        Self { clip, bind, at_set }
    }

    fn reparent(&self, actor: &mut ActorState<'_>) {
        let (parent, child) = self.bind;
        if let (Some(parent), Some(child)) = (parent, child) {
            actor.pose.attach(parent, child);
        }
        if let Some(child) = child {
            actor.pose.zero_trs(child);
        }
    }
}

impl Action for WrapperAction<'_> {
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        self.clip.set(params, actor)?;
        if self.at_set {
            self.reparent(actor);
        }
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.clip.prepare(blending, actor);
    }
    fn update(&mut self, dt: f32, additive: bool, weight: f32, actor: &mut ActorState<'_>) -> bool {
        self.clip.update(dt, additive, weight, actor)
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.clip.finish(blending, actor);
    }
    fn retire(&mut self, actor: &mut ActorState<'_>) {
        if !self.at_set {
            self.reparent(actor);
        }
    }
    fn words(&self) -> [u32; 7] {
        self.clip.words()
    }
}

/// Walk action object (vtable `004e3674`).
pub struct WalkAction<'a> {
    /// Walk state.
    pub walk: Walk,
    tracks: GroupTracks<'a>,
    stored: Mat4,
}

impl<'a> WalkAction<'a> {
    /// Constructor `004037a0`; `stored` from [`ChainPose::construct`], `rate` is argument5 (`+8c`).
    pub fn new(tracks: GroupTracks<'a>, stored: Mat4, rate: f32) -> Self {
        let walk = Walk {
            clip: Clip::new(tracks.period),
            position: [0.0; 3],
            yaw: 0.0,
            stopped: false,
            direction: [0.0; 3],
            remaining: 0.0,
            rate,
            target: [0.0; 3],
        };
        Self { walk, tracks, stored }
    }
}

impl Action for WalkAction<'_> {
    /// Setter `004039b0`: target X/Z from tokens (Y 0), clip `infinit` (+`continue` from the
    /// third token), stopped cleared, then the clip setter's root capture.
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        let number = |index: usize| params.get(index).map_or(0.0, Token::number);
        self.walk.target = [number(0), 0.0, number(1)];
        let continued = params.get(2).and_then(Token::as_text) == Some("continue");
        self.walk.stopped = false;
        self.walk.clip.set_params(if continued { &TIMING_CONTINUED } else { &TIMING });
        (self.walk.position, self.walk.yaw) = setter_root(continued, false, &self.stored, actor)?;
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        let instance = actor.instance;
        let chain = actor.pose.root_chain();
        self.walk.prepare(chain.into_iter(), &instance);
        begin_root(blending, actor);
    }
    fn update(&mut self, dt: f32, additive: bool, weight: f32, actor: &mut ActorState<'_>) -> bool {
        let keep = self.walk.update(dt);
        query_tail(&self.walk.clip, &self.tracks, self.walk.position, self.walk.yaw, additive, weight, actor);
        keep
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        commit_root(blending, actor);
    }
    fn walk_motion(&self) -> Option<crate::controller::WalkMotion> {
        Some(crate::controller::WalkMotion {
            target: self.walk.target,
            direction: self.walk.direction,
            stopped: self.walk.stopped,
        })
    }
    fn words(&self) -> [u32; 7] {
        let walk = &self.walk;
        words(walk.clip.cursor(), walk.position, walk.yaw, walk.stopped, walk.remaining)
    }
}

/// `wait` object (ctor `00404130`, vtable `004e36bc`): a pose-free timer.
#[derive(Debug, Default)]
pub struct WaitAction {
    /// Elapsed `+58`.
    elapsed: f32,
    /// Limit `+5c` (integer).
    limit: i32,
}

impl Action for WaitAction {
    /// Setter `00404210`: no token leaves the state unchanged; otherwise
    /// `+5c = ftol(atof(token0))`, `+58 = 0`.
    fn set(&mut self, params: &Params, _actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        if let Some(first) = params.first() {
            self.limit = first.number() as i32;
            self.elapsed = 0.0;
        }
        Ok(())
    }
    /// Update `00404260`: `+58 += dt / 0.06f` (`[505300]`); negative resets to 0 and ends,
    /// below the limit keeps running, otherwise clamps to the limit and ends.
    fn update(&mut self, dt: f32, _additive: bool, _weight: f32, _actor: &mut ActorState<'_>) -> bool {
        let elapsed = self.elapsed + dt / crate::original::ANIMATION_DELTA_SCALE;
        let limit = self.limit as f32;
        if elapsed < 0.0 {
            self.elapsed = 0.0;
            false
        } else if elapsed < limit {
            self.elapsed = elapsed;
            true
        } else {
            self.elapsed = limit;
            false
        }
    }
    fn words(&self) -> [u32; 7] {
        [self.elapsed.to_bits(), 0, 0, 0, 0, 0, 0]
    }
}
