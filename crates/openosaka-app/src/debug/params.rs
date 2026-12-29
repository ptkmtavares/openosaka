//! Tool parameters: the JSON schemas an agent sees, and their mapping to the world thread's [`Request`]s (one
//! `into_request` per tool, called by the MCP server and by the scenario dispatcher alike).
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use openosaka_runtime::{
    MenuCommand,
    session::{self, Canvas, Command, Date, FaceRef, Needs, PokeTarget, Setting, Timing, WorldState},
};
use openosaka_sim::{Tables, date::InvalidDate};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use super::{
    bundle::Bundle,
    engine::{ReplayStart, Request, StartRequest},
    view,
};

/// The canvas the world simulates at (clicks and the captured frame are in its pixels).
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum CanvasName {
    /// 640x480.
    Small,
    /// 800x600.
    Medium,
    /// 1280x1024.
    Big,
}

impl CanvasName {
    pub(super) fn window_config(self) -> u8 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
            Self::Big => 2,
        }
    }

    pub(super) fn canvas(self) -> Canvas {
        match self {
            Self::Small => Canvas::Small,
            Self::Medium => Canvas::Medium,
            Self::Big => Canvas::Big,
        }
    }
}

/// When a forced action runs.
#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum When {
    /// Abandon the running action and the queue; the new one starts at the next update (default).
    #[default]
    Now,
    /// Queue it behind the running action and whatever is queued.
    Next,
}

impl From<When> for Timing {
    fn from(when: When) -> Self {
        match when {
            When::Now => Self::Now,
            When::Next => Self::Next,
        }
    }
}

/// The arguments of a tool without parameters: an empty object, so that a stray field is refused like any other.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct NoParams {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WorldStart {
    /// Game RNG seed; the same seed and the same calls reproduce the same world.
    pub seed: u32,
    /// A saves directory whose `default` save (native save) to start from and publish progress to. Omit for the
    /// original's fresh start, which reads and writes nothing.
    pub profile: Option<String>,
    /// Canvas size; default medium (800x600).
    pub canvas: Option<CanvasName>,
    /// Seconds of the game day to start at, 0..86400; default 18:00.
    pub start_time: Option<f32>,
    /// The calendar date the rules read, `YYYY-MM-DD`; default 2001-06-04.
    pub date: Option<DateArg>,
}

/// A calendar date written `YYYY-MM-DD`.
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
pub(super) struct DateArg(#[schemars(with = "String")] pub Date);

impl TryFrom<String> for DateArg {
    type Error = InvalidDate;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse().map(Self)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WorldReplay {
    /// A recorded session folder, or the zip `openosaka report` made of one.
    pub bundle: String,
    /// Replay up to this update; default: the end of the recording.
    pub until: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WorldStep {
    /// Ticks to advance; one tick is one engine update at speed 1 (see `set_simulation`). At most 1000000.
    pub passes: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ForceAction {
    /// Registry action name (see `list_actions`).
    pub action: String,
    /// The action's command tokens: `"300t"` for a clip that runs 300 ticks, `"x"` `"z"` for a walk target.
    pub params: Option<Vec<String>>,
    /// Default `now`.
    pub timing: Option<When>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ForceScript {
    /// Script key: a built-in one or a mod's `<mod>:<slug>`; a wrong one is refused with every key listed.
    pub script: String,
    /// Default `now`.
    pub timing: Option<When>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ExplainChoices {
    /// `fallback`, `supplier_asleep`, `supplier_awake` or `second_supplier` (the replacements); left out, all four.
    pub choice: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PlayAnimation {
    /// Animation clip name (see `list_animations`).
    pub clip: String,
    /// Milliseconds of animation to play.
    pub duration_ms: u32,
    /// Default `now`.
    pub timing: Option<When>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WalkTo {
    /// Room position.
    pub x: f32,
    /// Room position.
    pub z: f32,
    /// Default `now`.
    pub timing: Option<When>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetAutonomy {
    /// `false`: the actor stops choosing its own actions; only forced ones run and it idles in between.
    pub enabled: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetActor {
    /// First need word (the supplier's `+50` float; the source does not name its meaning).
    pub need_50: Option<f32>,
    /// Second need word (`+54`).
    pub need_54: Option<f32>,
    /// Third need word (`+58`).
    pub need_58: Option<f32>,
    /// The sleeping flag only; it plays no transition (force `sleepIn` for that).
    pub sleeping: Option<bool>,
    /// The actor's money.
    pub money: Option<u32>,
    /// Room position `[x, z]` to put her at. Like `heading`, it abandons the running action and the queue, which would
    /// move her again; switch autonomy off to keep her there.
    pub position: Option<[f32; 2]>,
    /// Which way she faces, radians about the vertical axis, as `world_state`'s `heading`.
    pub heading: Option<f32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetTime {
    /// Seconds of the game day, 0..86400; the lighting follows at once.
    pub clock_seconds: Option<f32>,
    /// Game seconds per real second (the source's default is 120).
    pub time_ratio: Option<f32>,
    /// The calendar date the rules read from the next update, `YYYY-MM-DD`.
    pub date: Option<DateArg>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetSimulation {
    /// Engine updates per tick, above 0 and at most 64 (fractions allowed).
    pub speed: Option<f32>,
    /// A paused world advances no update.
    pub paused: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ItemKey {
    /// Receiver key (see `list_items`).
    pub key: String,
}

/// A face by its selector number or its rules name.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum FaceArg {
    /// The value of the face selector.
    Slot(u32),
    /// The name of its `face` rule; digits alone are a number.
    Name(String),
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetFace {
    /// A face of `list_faces`, held until it is released; left out or null releases it.
    pub face: Option<FaceArg>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RenderTune {
    /// Shader constant name to value, replacing every earlier tuning: `{}` restores every default. Left out, nothing
    /// changes and the answer lists the tunables with their defaults, ranges and values. The constants are those of the
    /// room shadow shader (`BIAS_FLOOR`, `FILTER_REACH`, `TERMINATOR_TO`, ...); a refused name lists them.
    pub values: Option<BTreeMap<String, f32>>,
}

impl RenderTune {
    /// The `render_tune` request.
    pub(super) fn into_request(self) -> Request {
        Request::Tune(self.values.map(|values| values.into_iter().collect()))
    }
}

/// One call to the live menu the menu tools drive.
#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "only a build with the window feature has a menu to give the arguments to")
)]
pub(super) enum MenuCall {
    /// Opens the menu on a page, replacing any open one.
    Open(crate::debug_args::MenuPage),
    /// One pointer event at a canvas pixel.
    Pointer(PointerKind, [f32; 2]),
    /// A press and a release at a canvas pixel.
    Click([f32; 2]),
    /// A sentence for the toast.
    Notice(String),
    /// What lies under a canvas pixel.
    HitTest([f32; 2]),
    /// Every widget the last frame laid out.
    Widgets,
    /// Every row of text the last frame drew with its baseline, and every widget.
    Dump,
    /// A PNG of the menu as it is, over the world.
    Frame,
    /// Closes the menu.
    Close,
}

/// What the pointer does.
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum PointerKind {
    /// Moves to the pixel.
    Move,
    /// The primary button goes down at the pixel.
    Press,
    /// The primary button comes up at the pixel.
    Release,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MenuOpen {
    /// The page: `settings`, `presets`, `saves`, `mods`, `shelf`, `sheet`, `toast`, `busy`, `peek`,
    /// `dialog:delete-save`, `dialog:new-save`, `setting:KEY`, `preset:NAME`, `save:NAME`, `shelf:NAME` (what the save
    /// holds on disk) or `mod:ID`. Default `settings`.
    pub page: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MenuPointer {
    /// Canvas pixel, as in a frame_capture or menu_frame image.
    pub x: f32,
    /// Canvas pixel.
    pub y: f32,
    /// `move`, `press` or `release`. Default `move`.
    pub event: Option<PointerKind>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MenuPoint {
    /// Canvas pixel, as in a frame_capture or menu_frame image.
    pub x: f32,
    /// Canvas pixel.
    pub y: f32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MenuNotice {
    /// The toast's sentence.
    pub text: String,
}

impl MenuOpen {
    /// The `menu_open` request.
    pub(super) fn into_request(self) -> Result<Request, String> {
        let page = self.page.as_deref().unwrap_or("settings").parse().map_err(|error| format!("page: {error}"))?;
        Ok(Request::Menu(MenuCall::Open(page)))
    }
}

/// A room shadow map.
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum ShadowMapName {
    /// The atlas of the views of the casters that stand still.
    Rigid,
    /// The atlas of the moving casters' views.
    Moving,
    /// The occlusion volume seen from above.
    Occlusion,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ShadowMapParams {
    /// Which map.
    pub map: ShadowMapName,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Poke {
    /// The scene node to click instead of the actor, one a rule waits for with the `poke` trigger and `node`.
    pub node: Option<String>,
}

impl Poke {
    pub(super) fn into_request(self) -> Request {
        just(Command::Poke(self.node.map_or(PokeTarget::Actor, PokeTarget::Node)))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ShopClick {
    /// Canvas pixel.
    pub x: i32,
    /// Canvas pixel.
    pub y: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfigSet {
    /// Quaternion transition layer over action boundaries.
    pub smooth_transitions: Option<bool>,
    /// Room-light transition.
    pub smooth_lighting: Option<bool>,
    /// Glide of the view after a drag or a zoom.
    pub smooth_camera: Option<bool>,
    /// The modern hair and dress (one solver over the analytic body and room volumes); switching it rebuilds the
    /// collider world and restarts the hair.
    pub secondary_physics: Option<bool>,
    /// Menu HirahiraMode.
    pub hirahira: Option<bool>,
    /// Menu CameraMode (the automatic camera).
    pub automatic_camera: Option<bool>,
    /// Menu Window&Clip: the square clipped canvas.
    pub window_clip: Option<bool>,
    /// Menu SoundMode. A debug world has no audio device, so this is refused.
    pub sound: Option<bool>,
    /// Menu Resolution: the canvas the world simulates at.
    pub canvas: Option<CanvasName>,
}

impl ConfigSet {
    pub(super) fn commands(&self) -> Vec<Command> {
        let mut commands = Vec::new();
        // A debug session has no audio device, so sound must be refused before applying any other option.
        commands.extend(self.sound.map(MenuCommand::Sound).map(Command::Menu));
        let options = [
            self.smooth_transitions.map(Setting::SmoothTransitions),
            self.smooth_lighting.map(Setting::SmoothLighting),
            self.smooth_camera.map(Setting::SmoothCamera),
            self.secondary_physics.map(Setting::SecondaryPhysics),
        ];
        commands.extend(options.into_iter().flatten().map(Command::SetOption));
        let rows = [
            self.hirahira.map(MenuCommand::Hirahira),
            self.automatic_camera.map(MenuCommand::Camera),
            self.window_clip.map(MenuCommand::Clip),
            self.canvas.map(|canvas| MenuCommand::Resolution(canvas.window_config())),
        ];
        commands.extend(rows.into_iter().flatten().map(Command::Menu));
        commands
    }
}

/// A list of commands computed from the world's current state (for partial updates).
pub(super) type Commands = Box<dyn FnOnce(&WorldState) -> Vec<Command> + Send>;

/// A request that applies `commands`, which are computed from the world's state when it runs.
fn commands(build: impl FnOnce(&WorldState) -> Vec<Command> + Send + 'static) -> Request {
    Request::Commands(Box::new(build))
}

/// A request that applies one command.
pub(super) fn just(command: Command) -> Request {
    commands(move |_| vec![command])
}

/// What a `list_*` tool lists.
#[derive(Clone, Copy)]
pub(super) enum Listing {
    Actions,
    Animations,
    Items,
    Faces,
}

impl Listing {
    /// The tool's answer from the names of `tables`.
    pub(super) fn answer(self, tables: &Tables<'_>) -> Value {
        match self {
            Self::Actions => view::actions(&session::actions(tables), false),
            Self::Animations => view::actions(&session::actions(tables), true),
            Self::Items => view::items(&session::items(tables)),
            Self::Faces => view::faces(&session::faces(tables)),
        }
    }
}

/// `list_actions`: every registry action. The lists name what the running world knows, mods included, and the built-in
/// rules' names while none runs.
pub(super) fn list_actions() -> Request {
    Request::List(Listing::Actions)
}

/// `list_animations`: the clip and wrapper actions, from the same rules as [`list_actions`].
pub(super) fn list_animations() -> Request {
    Request::List(Listing::Animations)
}

/// `list_items`: every receiver, from the same rules as [`list_actions`].
pub(super) fn list_items() -> Request {
    Request::List(Listing::Items)
}

/// `list_faces`: every declared face, from the same rules as [`list_actions`].
pub(super) fn list_faces() -> Request {
    Request::List(Listing::Faces)
}

impl WorldStart {
    /// The `world_start` request.
    pub(super) fn into_request(self) -> Request {
        Request::Start(StartRequest {
            seed: self.seed,
            profile: self.profile.map(PathBuf::from),
            canvas: self.canvas,
            start_time: self.start_time,
            date: self.date.map(|date| date.0),
            replay: None,
        })
    }
}

impl WorldReplay {
    /// The `world_replay` request: reads the recording (a file error is the refusal) and starts its world replayed up
    /// to `until`.
    pub(super) fn into_request(self) -> Result<Request, String> {
        let bundle = Bundle::open(Path::new(&self.bundle))?;
        Ok(Request::Start(StartRequest {
            seed: bundle.header.seed,
            profile: None,
            canvas: None,
            start_time: None,
            date: None,
            replay: Some(ReplayStart { bundle: Box::new(bundle), run: true, until: self.until }),
        }))
    }
}

impl WorldStep {
    /// The `world_step` request.
    pub(super) fn into_request(self) -> Request {
        Request::Step(self.passes)
    }
}

impl ForceAction {
    /// The `force_action` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::ForceAction {
            action: self.action,
            params: self.params.unwrap_or_default(),
            timing: self.timing.unwrap_or_default().into(),
        })
    }
}

impl ForceScript {
    /// The `force_script` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::ForceScript { script: self.script, timing: self.timing.unwrap_or_default().into() })
    }
}

impl ExplainChoices {
    /// The `explain_choices` request.
    pub(super) fn into_request(self) -> Request {
        Request::Explain(self.choice)
    }
}

impl PlayAnimation {
    /// The `play_animation` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::PlayClip {
            clip: self.clip,
            duration_ms: self.duration_ms,
            timing: self.timing.unwrap_or_default().into(),
        })
    }
}

impl WalkTo {
    /// The `walk_to` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::WalkTo { x: self.x, z: self.z, timing: self.timing.unwrap_or_default().into() })
    }
}

impl SetAutonomy {
    /// The `set_autonomy` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::SetAutonomy(self.enabled))
    }
}

impl SetActor {
    /// The `set_actor` request: a need word that is not given keeps its current value.
    pub(super) fn into_request(self) -> Request {
        commands(move |state| {
            let mut commands = Vec::new();
            if self.need_50.is_some() || self.need_54.is_some() || self.need_58.is_some() {
                let now = state.needs;
                commands.push(Command::SetNeeds(Needs {
                    sleepiness: self.need_50.unwrap_or(now.sleepiness),
                    hunger: self.need_54.unwrap_or(now.hunger),
                    restlessness: self.need_58.unwrap_or(now.restlessness),
                }));
            }
            commands.extend(self.sleeping.map(Command::SetSleeping));
            commands.extend(self.money.map(Command::SetMoney));
            if self.position.is_some() || self.heading.is_some() {
                commands.push(Command::PlaceActor { position: self.position, heading: self.heading });
            }
            commands
        })
    }
}

impl SetTime {
    /// The `set_time` request.
    pub(super) fn into_request(self) -> Request {
        commands(move |_| {
            let mut commands = Vec::new();
            commands.extend(self.time_ratio.map(Command::SetTimeRatio));
            commands.extend(self.clock_seconds.map(|seconds| Command::SetClock { seconds }));
            commands.extend(self.date.map(|date| Command::SetDate(date.0)));
            commands
        })
    }
}

impl SetSimulation {
    /// The `set_simulation` request.
    pub(super) fn into_request(self) -> Request {
        commands(move |_| {
            let mut commands = Vec::new();
            commands.extend(self.speed.map(Command::SetSpeed));
            commands.extend(self.paused.map(Command::SetPaused));
            commands
        })
    }
}

impl ItemKey {
    /// The request of an item tool: `command` builds the session command from the item key (`item_grant`:
    /// `Command::GrantItem`, `item_revoke`: `Command::RevokeItem`, `shop_offer`: `Command::ForceOffer`).
    pub(super) fn into_request(self, command: fn(String) -> Command) -> Request {
        just(command(self.key))
    }
}

impl SetFace {
    /// The `set_face` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::SetFace(self.face.map(|face| match face {
            FaceArg::Slot(slot) => FaceRef::Slot(slot),
            FaceArg::Name(name) => FaceRef::from(name.as_str()),
        })))
    }
}

impl ShopClick {
    /// The `shop_click` request.
    pub(super) fn into_request(self) -> Request {
        just(Command::Click { x: self.x, y: self.y })
    }
}

impl ConfigSet {
    /// The `config_set` request.
    pub(super) fn into_request(self) -> Request {
        commands(move |_| self.commands())
    }
}
