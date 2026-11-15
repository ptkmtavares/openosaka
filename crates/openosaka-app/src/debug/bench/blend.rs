//! `debug bench --blend`: the work the window's presenter does for each frame it takes, so that its allocations are
//! measured too (the bench has no renderer, so nothing else of the presenter is).
//!
//! `Session::frame` chains the frames the way the mailbox does (`Frame::previous`), so this is `App::redraw` of
//! `simulate/present.rs` driven headless: plan the blend from the previous frame to the new one, then write the state
//! half way between into the scene the presenter keeps.
use std::hint::black_box;

use openosaka_runtime::Frame;
use openosaka_scene::scene::{BlendPlan, PreparedScene};

/// How far between the two frames the bench blends: any `t` below 1 takes the whole path.
const BLEND_AT: f32 = 0.5;

/// What the presenter keeps between frames.
#[derive(Default)]
pub(super) struct Blend<'s> {
    plan: Option<BlendPlan>,
    blended: Option<PreparedScene<'s, 's>>,
}

impl<'s> Blend<'s> {
    /// The blend the presenter builds when it takes `frame`; nothing when there is no earlier frame to blend from.
    pub(super) fn present(&mut self, frame: &Frame<'s>) {
        let from = frame.previous.as_ref().map(|previous| &previous.scene);
        self.plan = from.filter(|_| !frame.cut).and_then(|from| BlendPlan::new(from, &frame.scene));
        if let (Some(from), Some(plan)) = (from, self.plan.as_ref()) {
            plan.apply(from, &frame.scene, BLEND_AT, self.blended.get_or_insert_with(|| frame.scene.clone()));
            black_box(&self.blended);
        }
    }
}
