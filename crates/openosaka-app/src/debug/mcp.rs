//! `openosaka debug mcp`: the debug server. An MCP client (an AI agent, an inspector) starts the process and speaks
//! JSON-RPC over its stdin/stdout; the tools drive a [`Session`](openosaka_runtime::session::Session): start a seeded
//! world, step it, force actions and animations, change needs, time, items, shop and options, and read the state, the
//! events and a rendered frame.
//!
//! The session lives on one thread (`engine`); the async protocol side only forwards each call over a channel and
//! waits for the answer. Stdout carries the protocol and nothing else: the session is quiet, and every diagnostic of
//! this module goes to stderr. The tool surface is also the vocabulary of `debug tools` and `debug run`: `params`
//! builds every tool into its [`Request`] the same way for all three.
use std::error::Error;

use openosaka_config::cli::SettingsArgs;
use openosaka_runtime::session::Command;
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig, Tool},
    tool, tool_handler, tool_router,
};
use serde_json::Value;
use tokio::sync::oneshot;

use super::{
    engine::{self, Job, Jobs, Output, Request, Setup},
    params::{self, MenuCall, PointerKind},
};

const INSTRUCTIONS: &str = "Debug server for the Osaka simulation. Call world_start first. Time only advances in world_step; \
every command (force_action, force_script, play_animation, walk_to, poke, set_*, item_*, shop_*, trigger_ending, config_set) takes effect at the \
next world_step, so step a few ticks and then read world_state (or events_drain). Names for actions, animations, items and faces come \
from list_actions, list_animations, list_items and list_faces; a wrong name is refused with the valid ones listed.";

/// Runs the MCP server on stdio until the client closes it.
pub(crate) fn run(args: &SettingsArgs) -> Result<(), Box<dyn Error>> {
    let settings = args.load(Some(openosaka_config::Mode::Window))?;
    openosaka_runtime::diagnostics::configure(&settings);
    let (jobs, requests) = std::sync::mpsc::channel();
    let world = engine::spawn(Setup::new(&settings, args.config.clone()), requests)?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let served = runtime.block_on(async {
        let running = Server::new(jobs).serve(rmcp::transport::stdio()).await?;
        running.waiting().await?;
        Ok::<(), Box<dyn Error>>(())
    });
    // The server (and with it the last sender) is gone: the world thread ends its world and returns.
    drop(runtime);
    if world.join().is_err() {
        return Err("the world thread panicked".into());
    }
    served
}

/// The tools of the debug suite as the MCP server lists them: the one source of their names, descriptions and
/// parameter schemas.
pub(super) fn tools() -> Vec<Tool> {
    Server::tool_router().list_all()
}

#[derive(Clone)]
struct Server {
    jobs: Jobs,
    tool_router: ToolRouter<Self>,
}

impl Server {
    fn new(jobs: Jobs) -> Self {
        Self { jobs, tool_router: Self::tool_router() }
    }

    /// Sends `request` to the world thread and waits for its answer. A refusal is a tool error the agent can read.
    async fn call(&self, request: Request) -> Result<CallToolResult, ErrorData> {
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(Job { request, reply })
            .map_err(|_| ErrorData::internal_error("the world thread has ended", None))?;
        match answer.await {
            Ok(Ok(Output::Json(value))) => Ok(text(&value)),
            Ok(Ok(Output::Image { png, info })) => Ok(CallToolResult::success(vec![
                ContentBlock::image(base64(&png), "image/png"),
                ContentBlock::text(info.to_string()),
            ])),
            Ok(Err(message)) => Ok(CallToolResult::error(vec![ContentBlock::text(message)])),
            Err(_) => Err(ErrorData::internal_error("the world thread ended before answering", None)),
        }
    }
}

fn text(value: &Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value.to_string())])
}

/// Standard base64 (RFC 4648, padded) of `bytes`, the encoding of MCP image content.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word =
            chunk.iter().enumerate().fold(0u32, |word, (index, byte)| word | (u32::from(*byte) << (16 - 8 * index)));
        for index in 0..4usize {
            if index <= chunk.len() {
                out.push(char::from(ALPHABET[((word >> (18 - 6 * index)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[tool_router]
impl Server {
    #[tool(
        description = "Builds a world from a seed (ending the running one) and returns its state and `mods`: those applied and, for each one left out, why (a stale build, a broken rule). The mods are read again at each start. The same seed and the same calls give the same world. Needs the imported content (--content or the settings file)."
    )]
    async fn world_start(&self, Parameters(p): Parameters<params::WorldStart>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Rebuilds the world a user recorded (a session directory or an openosaka report zip) and replays its inputs up to an update (default: the end), checking the recorded digests; the world then stays for inspection."
    )]
    async fn world_replay(&self, Parameters(p): Parameters<params::WorldReplay>) -> Result<CallToolResult, ErrorData> {
        let request = tokio::task::spawn_blocking(move || p.into_request())
            .await
            .map_err(|error| ErrorData::internal_error(format!("replay preparation failed: {error}"), None))?;
        match request {
            Ok(request) => self.call(request).await,
            Err(message) => Ok(CallToolResult::error(vec![ContentBlock::text(message)])),
        }
    }

    #[tool(description = "Ends the running world, publishing its profile when it has one.")]
    async fn world_stop(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Stop).await
    }

    #[tool(
        description = "Advances the world by `passes` ticks (one engine update each at speed 1) and returns the state and the events of those ticks."
    )]
    async fn world_step(&self, Parameters(p): Parameters<params::WorldStep>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "The world as it is now: action and queue, clock, money, needs, items, shop offer, ending, options, her script and face, the facts the rules read, the mods applied and left out, and the physics summary (per-garment reach, presented-body deviation, contact counters)."
    )]
    async fn world_state(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::State).await
    }

    #[tool(
        description = "Everything that happened since the last drain (actions started, shop, items, money, ending, sound events), each with the update it happened at. world_step already returns the events of its ticks, so this only has what a step did not hand back."
    )]
    async fn events_drain(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Drain).await
    }

    #[tool(
        description = "Every action the actor can be forced to run (force_action), with its kind (clip, wrapper, walk, wait, fade, callback) and animation group. Names what the running world knows, mods included; the built-in names before world_start, as list_animations and list_items do."
    )]
    async fn list_actions(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::list_actions()).await
    }

    #[tool(
        description = "The animation clips play_animation accepts (clip and wrapper actions) with their animation group."
    )]
    async fn list_animations(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::list_animations()).await
    }

    #[tool(description = "Every item (receiver) with its price, whether it is wearable and whether it is the ending.")]
    async fn list_items(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::list_items()).await
    }

    #[tool(description = "Every face of the rules, mods included, with its selector number and name.")]
    async fn list_faces(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::list_faces()).await
    }

    #[tool(
        description = "Shows a face (list_faces) by its number or name over whatever her clips and face cues select, until a call without `face` releases it. It draws nothing from the generator and changes nothing the rules read."
    )]
    async fn set_face(&self, Parameters(p): Parameters<params::SetFace>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "The server's content and mods directories, the settings file, the effective settings (every key), the build, and the running world's runtime options."
    )]
    async fn config_get(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::ConfigGet).await
    }

    #[tool(
        description = "Changes the provided runtime options: smooth_transitions, smooth_lighting, smooth_camera, secondary_physics (changing it restarts the hair), hirahira, automatic_camera, window_clip and canvas. Sound is unavailable in debug worlds."
    )]
    async fn config_set(&self, Parameters(p): Parameters<params::ConfigSet>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Forces a registry action (list_actions) with its command tokens, now (abandoning the running action and the queue) or behind the queue."
    )]
    async fn force_action(&self, Parameters(p): Parameters<params::ForceAction>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Runs a script of the rules by key (a built-in one or a mod's <mod>:<slug>) as if it had been drawn: its walks, clips, sounds and effect on the actor, drawing from the game's generator as a real run does. Now (abandoning the running action and the queue) or behind the queue."
    )]
    async fn force_script(&self, Parameters(p): Parameters<params::ForceScript>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Why a script would or would not be picked now: every stage of each choice with whether its condition held, every record with the mods that declared or changed it, its verdict (candidate, when_false, other_layer, other_key for a replacement of another key, not_reached) and weight and share, and what would be picked; then each replacement's condition. Uses the facts as they are (world_state shows them) and copies of the generator, so the game is not touched. The picks really made are in `openosaka debug trace --with choices`."
    )]
    async fn explain_choices(
        &self,
        Parameters(p): Parameters<params::ExplainChoices>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Plays an animation clip (list_animations) for a number of milliseconds, now or behind the queue."
    )]
    async fn play_animation(
        &self,
        Parameters(p): Parameters<params::PlayAnimation>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(description = "Walks the actor to a room position (x, z).")]
    async fn walk_to(&self, Parameters(p): Parameters<params::WalkTo>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(description = "Switches the actor's own decisions off (only forced actions run) or back on.")]
    async fn set_autonomy(&self, Parameters(p): Parameters<params::SetAutonomy>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Sets the actor's need words, sleeping flag, money, room position and heading; only the given fields change."
    )]
    async fn set_actor(&self, Parameters(p): Parameters<params::SetActor>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Sets the time of the game day (seconds), how fast it runs (game seconds per real second) and the calendar date the rules read; the lighting follows."
    )]
    async fn set_time(&self, Parameters(p): Parameters<params::SetTime>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "Sets the simulation speed (engine updates per tick, up to 64) and pauses or resumes the world."
    )]
    async fn set_simulation(
        &self,
        Parameters(p): Parameters<params::SetSimulation>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(description = "Gives the actor an item as a purchase does (it is worn if it is an accessory).")]
    async fn item_grant(&self, Parameters(p): Parameters<params::ItemKey>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request(Command::GrantItem)).await
    }

    #[tool(description = "Gives the actor an accessory and puts it on her, taking the others off.")]
    async fn item_wear(&self, Parameters(p): Parameters<params::ItemKey>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request(Command::WearItem)).await
    }

    #[tool(description = "Takes an item away from the actor.")]
    async fn item_revoke(&self, Parameters(p): Parameters<params::ItemKey>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request(Command::RevokeItem)).await
    }

    #[tool(description = "Opens the TV shop on an item at its catalogue price, replacing an open offer.")]
    async fn shop_offer(&self, Parameters(p): Parameters<params::ItemKey>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request(Command::ForceOffer)).await
    }

    #[tool(description = "Lets the waiting shop offer run out unbought.")]
    async fn shop_expire(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::just(Command::ExpireOffer)).await
    }

    #[tool(
        description = "Buys the open shop offer (a click at its centre); refused when none is waiting or the money is short."
    )]
    async fn shop_buy(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::just(Command::BuyOffer)).await
    }

    #[tool(
        description = "Clicks the actor, or the scene node `node`, as a click without a drag on it does in the window: the reactions and sounds with the `poke` trigger hear it. A node no rule waits for is refused with those one waits for."
    )]
    async fn poke(&self, Parameters(p): Parameters<params::Poke>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "A left click at a canvas pixel: the open shop offer takes it, and one that falls on the actor or on a scene node the rules name pokes it."
    )]
    async fn shop_click(&self, Parameters(p): Parameters<params::ShopClick>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(description = "Starts the ending scene as the `ending` action does.")]
    async fn trigger_ending(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(params::just(Command::TriggerEnding)).await
    }

    #[tool(
        description = "A PNG of the world as it is now, rendered offscreen at the canvas size (800x600 by default), with the pixel rectangles [x, y, width, height] of the actor's joints (`actor`), of her drawn head (`head`) and of her drawn feet (`feet`), null while she is hidden. Nothing advances. Needs a GPU adapter (a software one is used when there is no other) and a build with the `window` feature."
    )]
    async fn frame_capture(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Capture).await
    }

    #[tool(
        description = "Changes shader constants of the offscreen renderer without a rebuild: the room shadow shader's biases, filter width, terminator and the softer shade on Osaka (call with no values to list them with their defaults and ranges). `values` replaces every earlier tuning, `{}` restores the defaults. It applies from the next frame_capture, in this world and the next ones; only the debug tools see it, never the window."
    )]
    async fn render_tune(&self, Parameters(p): Parameters<params::RenderTune>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request()).await
    }

    #[tool(
        description = "How the room shadows are laid out in the frame as it is now (it draws one): the light, the vertices each map draws, how many times the rigid atlas was drawn, each view's tile in the rigid and the moving atlas and the texels it spends per unit of tangent, and the bytes of every map. Needs graphics.room_shadows on."
    )]
    async fn shadow_stats(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::ShadowStats).await
    }

    #[tool(
        description = "One room shadow map as a grey PNG, after drawing the current frame: `rigid` (the atlas of the views of the casters that stand still), `moving` (the atlas of the views of the moving ones; each view is white at the near side of its casters and black at the far side or undrawn) or `occlusion` (the ambient occlusion volume from above, white fully occluded). Needs graphics.room_shadows on."
    )]
    async fn shadow_map(
        &self,
        Parameters(p): Parameters<params::ShadowMapParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(Request::ShadowMap(p.map)).await
    }

    #[tool(
        description = "Opens the OpenOsaka menu on a page (default settings) and draws it headlessly at the canvas size until it settles, with the saves, mods and presets read from disk. The menu stays open for the other menu_* tools; they answer with the requests the menu made of the host. Needs a world and a build with the `window` feature."
    )]
    async fn menu_open(&self, Parameters(p): Parameters<params::MenuOpen>) -> Result<CallToolResult, ErrorData> {
        self.call(p.into_request().map_err(|message| ErrorData::invalid_params(message, None))?).await
    }

    #[tool(
        description = "One pointer event on the open menu at a canvas pixel (`move`, `press` or `release`), then a few frames. A press and a release are separate calls; menu_click does both."
    )]
    async fn menu_pointer(&self, Parameters(p): Parameters<params::MenuPointer>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Pointer(p.event.unwrap_or(PointerKind::Move), [p.x, p.y]))).await
    }

    #[tool(description = "A press and a release at a canvas pixel on the open menu, then frames until it settles.")]
    async fn menu_click(&self, Parameters(p): Parameters<params::MenuPoint>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Click([p.x, p.y]))).await
    }

    #[tool(description = "Raises a toast with this sentence on the open menu, as the application does for a notice.")]
    async fn menu_notice(&self, Parameters(p): Parameters<params::MenuNotice>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Notice(p.text))).await
    }

    #[tool(
        description = "What lies under a canvas pixel of the open menu: the topmost layer (`Background`, `Middle`, `Foreground`, `Tooltip`) and every widget whose interactive rectangle holds it, topmost first, with whether it senses a click or a drag. Explains a press that does not reach a control. Rectangles are in menu points; `scale` converts pixels to points."
    )]
    async fn menu_hit_test(&self, Parameters(p): Parameters<params::MenuPoint>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::HitTest([p.x, p.y]))).await
    }

    #[tool(
        description = "Every widget the open menu's last frame laid out, topmost layer first, with its layer, rectangle, interactive rectangle and whether it senses a click or a drag (rectangles in menu points; `scale` converts pixels to points)."
    )]
    async fn menu_widgets(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Widgets)).await
    }

    #[tool(
        description = "The layout of the open menu's last frame as numbers: every row of text with its characters, left edge, top, height, baseline and font height, and every widget as in menu_widgets (all in menu points; `scale` converts pixels to points). Use it to check that texts stand on one baseline or inside their controls."
    )]
    async fn menu_dump(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Dump)).await
    }

    #[tool(description = "A PNG of the open menu as it is now, over the world, at the canvas size.")]
    async fn menu_frame(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Frame)).await
    }

    #[tool(description = "Closes the open menu.")]
    async fn menu_close(&self, Parameters(_): Parameters<params::NoParams>) -> Result<CallToolResult, ErrorData> {
        self.call(Request::Menu(MenuCall::Close)).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("openosaka", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_matches_the_rfc_4648_vectors() {
        for (input, encoded) in [
            ("".as_bytes(), ""),
            ("f".as_bytes(), "Zg=="),
            ("fo".as_bytes(), "Zm8="),
            ("foo".as_bytes(), "Zm9v"),
            ("foob".as_bytes(), "Zm9vYg=="),
            ("fooba".as_bytes(), "Zm9vYmE="),
            ("foobar".as_bytes(), "Zm9vYmFy"),
            (&[0xfb, 0xff, 0xbf], "+/+/"),
            (&[0xff], "/w=="),
            (&[0xff, 0xff], "//8="),
            (&[0xff, 0xff, 0xff], "////"),
            (b"\x89PNG\r\n\x1a\n", "iVBORw0KGgo="),
        ] {
            assert_eq!(base64(input), encoded);
        }
    }
}
