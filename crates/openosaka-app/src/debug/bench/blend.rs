//! `debug bench --blend`: the work the window's presenter does for each frame it takes, so that its allocations are
//! measured too (the bench has no renderer unless `--render` adds one, so nothing else of the presenter is).
//!
//! `Session::frame` chains the frames the way the mailbox does (`Frame::previous`), so this is `App::redraw` of
//! `simulate/present.rs` driven headless: plan the blend from the previous frame to the new one, then write the state
//! half way between into the scene the presenter keeps.
use openosaka_runtime::Frame;
use openosaka_scene::animation::BlendPlan;
use openosaka_scene::scene::{PreparedScene, SceneAssets};

/// How far between the two frames the bench blends: any `t` below 1 takes the whole path.
const BLEND_AT: f32 = 0.5;

/// What the presenter keeps between frames.
pub(super) struct Blend<'s> {
    plan: BlendPlan,
    blended: Option<PreparedScene<'s, 's>>,
}

impl<'s> Blend<'s> {
    /// A presenter of frames of `assets`, its plan sized for them as the window's is.
    pub(super) fn new(assets: &SceneAssets) -> Self {
        Self { plan: BlendPlan::for_assets(assets), blended: None }
    }

    /// The scene the presenter draws when it takes `frame`: the blend from the previous frame to `frame`, or `frame`'s
    /// own scene when there is no earlier frame to blend from or the two cannot blend.
    pub(super) fn present<'a>(&'a mut self, frame: &'a Frame<'s>) -> &'a PreparedScene<'s, 's> {
        let from = frame.previous.as_ref().map(|previous| &previous.scene);
        if let Some(from) = from.filter(|_| !frame.cut)
            && self.plan.fit(from, &frame.scene)
        {
            let blended = self.blended.get_or_insert_with(|| frame.scene.clone());
            self.plan.apply(from, &frame.scene, BLEND_AT, blended);
            return blended;
        }
        &frame.scene
    }
}
