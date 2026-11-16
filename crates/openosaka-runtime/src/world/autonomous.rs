use std::sync::Arc;

use openosaka_content::{native_save::encode_native_save, save::ProgressView};
use openosaka_scene::camera::CameraInput;
use openosaka_scene::scene::{
    AutonomousScene, EndingOverlay, PoseWrite, PreparedScene, Reprojection, SceneSetup, ShopOverlay, SmokePuff,
    UiLayout, candidate_display, tv_item_texture,
};
use openosaka_sim::{
    items::ACCESSORY_NODES,
    scheduler::INTERVAL_MS,
    shop::{ShopRoots, ShopView},
    simulation::{Items, SavedProgress, Simulation},
};

use super::canvas::{projection, window_size_for};
use super::console::Console;
use super::diagnostics::{DIGEST_EVERY, pose_digest, state_line};
use super::error::WorldError;
use super::input::CameraPointer;
use super::passes::interaction;
use super::presentation::{LampTransition, PoseBoundary, Step, Transition};
use super::profile::{self, ProfileError};
use super::shared::{Frame, MenuCommand, MenuValues};
use crate::journal::{EntryKind, Journal, MenuEntry, PointerInput};
use crate::persistence::ProfileStore;
use openosaka_config::{Pacing, VisualOptions};

/// Scale from a unit ratio to a percent (the menu's completion value, [`super::session::WorldState::completion_percent`]).
pub(super) const PERCENT: f32 = 100.0;

/// Shop presentation for one update: `None` while the TV shop is closed.
pub(super) fn shop_overlay(
    shop: ShopView<'_>,
    items: &Items<'_>,
    viewport: (u32, u32),
    roots: &ShopRoots,
) -> Option<ShopOverlay> {
    if !shop.open {
        return None;
    }
    let candidate = shop.candidate?;
    let receiver = items.candidates.iter().find(|item| item.key == candidate.key);
    let clothing = receiver.is_some_and(|item| item.v08);
    let accessory_node = ACCESSORY_NODES.iter().find(|(key, _)| *key == candidate.key).map(|(_, node)| *node);
    Some(ShopOverlay {
        viewport,
        tv_root: roots.tv(shop.updates),
        balloon_root: roots.balloon(shop.updates),
        card: tv_item_texture(candidate.key),
        ending_offer: candidate.v0c,
        display: candidate_display(candidate.key, clothing, accessory_node),
        dial_positions: shop.dial_positions,
        updates: shop.updates,
        spin: shop.spin,
        tv_query: shop.tv_clip_time.trunc(),
        animate_query: shop.animate_clip_time.trunc(),
    })
}
/// Current ending state for the next scene pass; `None` before the scene exists.
fn ending_overlay(sim: &Simulation<'_>, viewport: (u32, u32), mut smoke: Vec<SmokePuff>) -> Option<EndingOverlay> {
    let scene = sim.ending()?;
    let gates = scene.gates();
    smoke.extend(scene.presented_smoke().iter().map(|particle| SmokePuff {
        translation: particle.translation,
        size: particle.size,
        angle: particle.angle,
        alpha: particle.alpha,
    }));
    Some(EndingOverlay {
        viewport,
        root: gates.root,
        credits: gates.credits,
        mask: gates.mask,
        mask_alpha: scene.mask_alpha(),
        roll_cursor: scene.roll_alpha_cursor(),
        roll_pose_cursor: scene.roll_cursor(),
        smoke,
    })
}

/// Simulation, scene and the engine pass they share.
pub struct Autonomous<'s> {
    /// The game simulation: actor, brain, shop, items, ending and clock.
    pub sim: Simulation<'s>,
    pub(super) scene: AutonomousScene<'s>,
    /// The colliders a mod's models lost when the collider world was last built (the `warning:` lines; see
    /// `AutonomousScene::set_secondary_physics`).
    pub(super) skipped: Vec<String>,
    pub(super) held: Vec<(&'s str, f32)>,
    /// Camera input read at each camera update.
    pub(super) pointer: &'s CameraPointer,
    /// Scripted clicks not yet fed to a step, sorted by update.
    pub(super) clicks: Vec<(u64, i32, i32)>,
    /// Client size from `WindowConfig` (`window_size`): the shop and ending overlays and the click viewport.
    pub(super) viewport: (u32, u32),
    /// Open and live TV roots of `viewport`, derived once.
    pub(super) shop_roots: ShopRoots,
    /// The logical 2D-interface viewport (`VisualOptions::ui_viewport` of `viewport`): shop roots, overlays,
    /// ending credits and shop clicks use it; the projection and simulation use `viewport`.
    pub(super) ui_viewport: (u32, u32),
    /// Current `WindowConfig` and `Window&Clip` state (the menu's Resolution and Shape rows).
    pub(super) window_config: i32,
    pub(super) clip: bool,
    /// Draw data of the last callback of the last engine pass.
    pub(super) presentation: Option<PreparedScene<'s, 's>>,
    /// Metadata belongs to `presentation`, not the simulation state after catch-up callbacks.
    pub(super) presentation_updates: u64,
    pub(super) presentation_state: Option<String>,
    /// Whether `capture_presentation` builds the frame; the simulation and cloth advance either way.
    pub(super) prepare_presentation: bool,
    /// Audio output for the source cues; opened on the thread that runs the passes (not `Send`).
    #[cfg(feature = "audio")]
    pub(super) audio: Option<openosaka_audio::Audio>,
    /// Where the ending track is decoded from when the ending starts; `Some` exactly with `audio`.
    #[cfg(feature = "audio")]
    pub(super) audio_content: Option<&'s openosaka_content::ContentStore>,
    /// `audio.mute_when_hidden`: the pass thread mutes the engine while the game is hidden (see [`Self::set_hidden`]).
    #[cfg(feature = "audio")]
    pub(super) mute_when_hidden: bool,
    /// The ending's `LoadMusic` has happened and its `UnloadMusic` has not: a sound switched on now still needs the
    /// track.
    #[cfg(feature = "audio")]
    pub(super) ending_music: bool,
    /// Session-long profile writer; `None` is stateless. Moved here once, on the owner thread.
    pub(super) store: Option<ProfileStore>,
    pub(super) setup: &'s SceneSetup,
    pub(super) visual: VisualOptions,
    /// The presented pose and its blends (see [`Transition`]).
    pub(super) transition: Transition,
    pub(super) room_gate: Option<u32>,
    pub(super) lamp: LampTransition,
    pub(super) pacing: Pacing,
    /// Autobuy windup in shop updates; `None` = off.
    pub(super) autobuy_updates: Option<u32>,
    /// A pose reset, room gate change or camera override toggle happened since the last published frame.
    pub(super) cut: bool,
    pub(super) manual_camera_seen: bool,
    /// Audio events of the passes so far, kept for a [`super::session::Session`]; `None` (the frontends) keeps none.
    pub(super) recorded_audio: Option<Vec<openosaka_sim::AudioEvent>>,
    /// The session journal this world records its inputs and state checks into; `None` records nothing. Recording
    /// only reads the world.
    pub(super) journal: Option<Arc<Journal>>,
    /// Where the console lines of this world go (the `seed` and `camera` lines, the headless digests, the update rate).
    pub(super) console: Console<'s>,
}

/// Starts the decode of the ending track on its own thread unless a device is closed (nothing would play it) or the
/// track is loaded or already decoding. The pass thread only reads the track file here.
#[cfg(feature = "audio")]
fn request_music(audio: &mut openosaka_audio::Audio, content: Option<&openosaka_content::ContentStore>) {
    let Some(content) = content else { return };
    if audio.enabled() && !audio.music_requested() {
        audio.load_music(openosaka_audio::MusicSource::from_store(content));
    }
}

impl Autonomous<'_> {
    #[cfg(feature = "audio")]
    /// Pauses or resumes the audio engine, if one is open; applied with every pause request.
    pub fn set_audio_paused(&self, paused: bool) {
        if let Some(audio) = &self.audio {
            audio.set_paused(paused, std::time::Instant::now());
        }
    }

    /// Whether a sound this world plays can be heard: a device is open and the volume is not zero.
    #[cfg(feature = "audio")]
    pub(super) fn audible(&self) -> bool {
        self.audio.as_ref().is_some_and(openosaka_audio::Audio::audible)
    }

    /// Whether a sound this world plays can be heard: without the `audio` feature nothing plays.
    #[cfg(not(feature = "audio"))]
    pub(super) fn audible(&self) -> bool {
        false
    }

    /// Tells the world whether anybody sees the game (the pass thread asks before every pass). A hidden game with
    /// `audio.mute_when_hidden` is silenced: voices stop and the cues that come due meanwhile are not played later, so
    /// the sound after a show is that of a muted-then-unmuted game. The simulation produces its audio events the same
    /// way either way; only the engine that plays them differs.
    #[cfg(feature = "audio")]
    pub(super) fn set_hidden(&self, hidden: bool) {
        if let (true, Some(audio)) = (self.mute_when_hidden, &self.audio) {
            audio.set_muted(hidden, std::time::Instant::now());
        }
    }

    /// Without the `audio` feature there is nothing to mute.
    #[cfg(not(feature = "audio"))]
    pub(super) fn set_hidden(&self, _hidden: bool) {}

    /// Lets the audio engine wind its output down once nothing has played for a while (it pauses its stream, then closes
    /// its device); called after every pass, and while the game is paused for as long as the answer says. Returns how
    /// long from now a call can change something, `None` when nothing will until a voice starts.
    #[cfg(feature = "audio")]
    pub(super) fn settle_audio(&self) -> Option<std::time::Duration> {
        self.audio.as_ref().and_then(|audio| audio.idle(std::time::Instant::now()))
    }

    /// Without the `audio` feature there is no engine to settle.
    #[cfg(not(feature = "audio"))]
    pub(super) fn settle_audio(&self) -> Option<std::time::Duration> {
        None
    }

    /// Maps a declared canvas pixel (`--click`, a session click) to the UI viewport through the pixel centre, which is
    /// the identity for `ui_scale=original` and never double-floors for a proportional UI.
    pub(super) fn canvas_to_ui(&self, x: i32, y: i32) -> (i32, i32) {
        let ui = |value: i32, ui: u32, canvas: u32| {
            ((f64::from(value) + 0.5) * f64::from(ui) / f64::from(canvas)).floor() as i32
        };
        (ui(x, self.ui_viewport.0, self.viewport.0), ui(y, self.ui_viewport.1, self.viewport.1))
    }

    /// Balance and completion percent the menu prints (`0044da30` ratio scaled by 100 in f32).
    pub fn menu_values(&self) -> MenuValues {
        MenuValues { balance: self.sim.balance(), progress: self.sim.completion_ratio() * PERCENT }
    }

    /// Journals the input of the update that starts at `u`: its shop click and the camera input it read (`None`
    /// when it read none). Nothing is written for an update without either.
    fn journal_pointer(
        journal: Option<&Arc<Journal>>,
        u: u64,
        click_ui: Option<(i32, i32)>,
        camera: Option<CameraInput>,
    ) {
        let Some(journal) = journal else { return };
        let input = PointerInput::new(click_ui, camera);
        if click_ui.is_some() || input.moves_camera() {
            journal.record(u, EntryKind::Pointer(input));
        }
    }

    /// Journals the RNG word and pose digest every [`DIGEST_EVERY`] updates: what a replay compares.
    fn journal_check(&self) {
        let Some(journal) = &self.journal else { return };
        let updates = self.sim.updates();
        if updates % DIGEST_EVERY == 0 {
            journal.record(
                updates,
                EntryKind::Check {
                    rng: format!("{:08x}", self.sim.rng_state()),
                    pose: format!("{:016x}", pose_digest(&self.sim)),
                },
            );
        }
    }

    /// Journals an applied menu command (a cue changes nothing and is not kept).
    pub(super) fn journal_menu(&self, command: MenuCommand) {
        if let (Some(journal), Some(entry)) = (&self.journal, MenuEntry::of(command)) {
            journal.record(self.sim.updates(), EntryKind::Menu(entry));
        }
    }

    /// Journals an applied pause or resume.
    pub(super) fn journal_paused(&self, paused: bool) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::Paused(paused));
        }
    }

    /// Journals the game speed multiplier the passes now run at.
    pub(super) fn journal_speed(&self, speed: f64) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::Speed(speed as f32));
        }
    }

    /// Journals how the run ended (`quit` or `error`) at the current update. A frontend that ends the world itself
    /// (the coupled window) calls it; the others get it from `headless` and the pass thread.
    pub fn journal_end(&self, reason: &str, message: Option<String>) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::End { reason: reason.to_owned(), message });
        }
    }

    /// Switches the canvas to the `WindowConfig` size of `config`, clipped or not (`window_size_for`). The 3D
    /// projection aspect follows through the per-pass projection callback; the UI viewport, shop roots and the
    /// shop/ending overlays are rebuilt. The simulation itself does not depend on the canvas.
    fn resize(&mut self, config: i32, clip: bool) -> Result<(), WorldError> {
        let viewport = window_size_for(config, clip)?;
        self.window_config = config;
        self.clip = clip;
        self.viewport = viewport;
        self.ui_viewport = self.visual.ui_viewport(viewport);
        self.shop_roots = ShopRoots::new(self.ui_viewport);
        self.scene.set_shop(shop_overlay(self.sim.shop(), self.sim.items(), self.ui_viewport, &self.shop_roots))?;
        self.install_ending()
    }

    /// Installs the ending state for the next scene pass. While the ending runs the overlay's smoke buffer goes to
    /// [`ending_overlay`] and comes back with the next pass, so that a pass allocates nothing once the scene has made it.
    fn install_ending(&mut self) -> Result<(), WorldError> {
        let smoke = if self.sim.ending().is_some() { self.scene.take_ending_smoke() } else { Vec::new() };
        self.scene.set_ending(ending_overlay(&self.sim, self.ui_viewport, smoke)).map_err(WorldError::from)
    }

    /// Applies one verified menu action. Camera and Hirahira go to their owners; Sound enables or disables the
    /// audio engine (disabling stops every voice, enabling opens the device and reports a failure); a cue is
    /// audible while paused; Resolution rebuilds the canvas. A world without an audio engine (headless, or a build
    /// without the `audio` feature) reports it.
    pub fn apply_menu(&mut self, command: MenuCommand) -> Result<(), WorldError> {
        match command {
            MenuCommand::Camera(on) => self.scene.set_camera_auto(on),
            MenuCommand::Hirahira(on) => self.sim.set_hirahira(on),
            #[cfg(feature = "audio")]
            MenuCommand::Sound(on) => {
                let audio = self.audio.as_mut().ok_or(WorldError::NoAudioEngine)?;
                audio.set_enabled(on)?;
                // A sound switched on after the Download still needs the track: its decode starts now.
                if on && self.ending_music {
                    request_music(audio, self.audio_content);
                }
            }
            #[cfg(not(feature = "audio"))]
            MenuCommand::Sound(_) => return Err(WorldError::NoAudioFeature),
            MenuCommand::Resolution(value) => self.resize(i32::from(value), self.clip)?,
            MenuCommand::Clip(on) => self.resize(self.window_config, on)?,
            #[cfg(feature = "audio")]
            MenuCommand::Cue(key) => {
                if let Some(audio) = &self.audio {
                    audio.play_menu_cue(key);
                }
            }
            #[cfg(not(feature = "audio"))]
            MenuCommand::Cue(_) => {}
        }
        Ok(())
    }
    /// Graceful end of the run (normal close, handled signal or end of a headless run): writes the final
    /// progression and committed camera. No-op without a profile or while `context_flag` suppresses saves.
    /// Fatal errors never call this.
    pub fn finish(&mut self) -> Result<(), ProfileError> {
        if self.store.is_none() {
            return Ok(());
        }
        match self.sim.saved_progress() {
            Some(progress) => self.write(&progress),
            None => Ok(()),
        }
    }

    /// Encodes and commits one progression snapshot (consumed by the encoder's output buffer). The image keeps the
    /// preserved unknown (mod) records after the receivers.
    fn write(&mut self, progress: &SavedProgress) -> Result<(), ProfileError> {
        let Some(store) = self.store.as_mut() else { return Ok(()) };
        let items = progress.all_items();
        let view = ProgressView {
            camera_words: self.scene.committed_camera_words(),
            balance: progress.balance,
            items: &items,
        };
        let image = encode_native_save(&view).map_err(ProfileError::Encode)?;
        let setup = self.setup;
        store.commit(image, |bytes| profile::validate_image(bytes, setup))?;
        Ok(())
    }

    /// One engine pass of `callbacks` update callbacks (`00466250`). Only the last callback presents (camera/provider
    /// matrices, cloth bytes, draw data and palettes are prepared once, for the final state); the callbacks before it
    /// run the logic and the strict secondary physics without emitting any presentation.
    pub fn pass(&mut self, callbacks: u32, capture_state: bool) -> Result<u32, WorldError> {
        for callback in 0..callbacks {
            let last_callback = callback + 1 == callbacks;
            // `00459bf0` is class 0 while the camera override is set: manual camera input is read as none.
            let manual_camera = self.sim.camera_override().is_none();
            // `--click UPDATE X Y`: the click is taken by the step whose update count is UPDATE.
            while self.clicks.first().is_some_and(|&(at, _, _)| at <= self.sim.updates()) {
                let (at, x, y) = self.clicks.remove(0);
                if at == self.sim.updates() {
                    let (x, y) = self.canvas_to_ui(x, y);
                    self.pointer.scripted_click(x, y);
                }
            }
            let before = PoseBoundary::read(&self.sim);
            let previous_clothing = self.sim.clothing();
            let light_flag = self.sim.clock().flag;
            let mut shop_input = self.pointer.take_shop_input(self.ui_viewport);
            if let Some(windup) = self.autobuy_updates {
                let shop = self.sim.shop();
                // ponytail: the offer is only opened for an affordable candidate; the price check is a guard.
                if shop_input.click.is_none()
                    && shop.open
                    && shop.state == 0
                    && shop.updates >= windup
                    && shop.candidate.is_some_and(|candidate| candidate.price <= self.sim.balance())
                {
                    shop_input.click = Some(openosaka_sim::shop::Shop::centre_click(self.ui_viewport));
                }
            }
            // The journal keeps the shop click the step takes (after autobuy, so a replay needs no autobuy) and the
            // update it belongs to.
            let (u, click_ui) = (self.sim.updates(), shop_input.click);
            let frame = self.sim.step(INTERVAL_MS, shop_input)?;
            self.journal_check();
            if frame.frozen {
                // A frozen update reads no camera input.
                Self::journal_pointer(self.journal.as_ref(), u, click_ui, None);
            }
            let after = PoseBoundary::read(&self.sim);
            let boundary = before != after;
            // A door or teleporter action is current or pending around this update: a relocation of the body now is a real teleport.
            let teleport = self.transition.teleport_step(&before, &after);
            // A forced action (`Session`) is a cut: the presentation does not blend the interrupted pose into it.
            let forced_cut = self.transition.cut_at(boundary);
            let reset_pose = previous_clothing != self.sim.clothing() || forced_cut;
            self.cut |= reset_pose || manual_camera != self.manual_camera_seen;
            self.manual_camera_seen = manual_camera;
            // A source save request (shop close) is written before this callback's camera update, so the
            // committed camera is the one the source writer would read at that boundary.
            if let Some(progress) = self.sim.take_save_request() {
                let written = self.write(&progress);
                self.sim.recycle_save_request(progress);
                written?;
            }
            // Drain after each callback so catch-up callbacks keep their own event order.
            let audio_events = self.sim.audio_events();
            if let Some(recorded) = self.recorded_audio.as_mut() {
                recorded.extend_from_slice(audio_events);
            }
            #[cfg(feature = "audio")]
            for &event in audio_events {
                if let Some(audio) = self.audio.as_mut() {
                    match event {
                        openosaka_sim::AudioEvent::Cue(key) => {
                            audio.play_cue(key);
                        }
                        // The source's Download: the track decodes on its own thread from now on (not at startup,
                        // where its 24 MiB of PCM would stay for a game that may never reach the ending), and the
                        // PlayMusic 1261 updates later takes it.
                        openosaka_sim::AudioEvent::LoadMusic => {
                            self.ending_music = true;
                            request_music(audio, self.audio_content);
                        }
                        openosaka_sim::AudioEvent::PlayMusic => {
                            audio.play_music(std::time::Instant::now());
                        }
                        openosaka_sim::AudioEvent::UnloadMusic => {
                            self.ending_music = false;
                            audio.stop_all();
                            audio.unload_music();
                        }
                    }
                }
            }
            self.sim.clear_audio_events();
            self.scene.set_shop(shop_overlay(self.sim.shop(), self.sim.items(), self.ui_viewport, &self.shop_roots))?;
            self.install_ending()?;
            self.scene.set_camera_override(self.sim.camera_override());
            if !frame.frozen {
                self.scene.set_appearance(
                    self.sim.appearance().node_gates().iter().map(|gate| (gate.node, gate.gate)),
                    self.sim.appearance().textures().iter().map(|texture| (texture.material, texture.texture)),
                )?;
                self.scene.set_item_gates(self.sim.items().scene_element_gates())?;
                let lighting = self.lamp.present(&self.sim, light_flag, self.visual.smooth_lighting);
                self.scene.set_time_of_day(lighting.vectors, lighting.fades)?;
                // Wrapper `AddChild` moves (pickup/release) apply to the presented tree before this update's TRS writes.
                self.transition.begin_props();
                for (parent, child) in self.sim.take_pose_reparented() {
                    self.scene.set_prop_parent(child, parent)?;
                    self.transition.reparented(&self.sim.actor().pose, child);
                }
                let actor = self.sim.actor();
                let room_gate = actor.room_flag.map(f32::to_bits);
                let gate_changed = room_gate != self.room_gate;
                self.room_gate = room_gate;
                self.cut |= gate_changed;
                // `roomOut` runs inside the controller update, before this update's candidate check.
                if let Some(gate) = actor.room_flag {
                    self.scene.set_actor_gate(gate)?;
                }
                self.held.clear();
                self.held.extend(actor.pose.held_type14_values());
                let dt = self.sim.last_dt();
                let step =
                    Step { boundary, reset_pose, gate_changed, teleport, dt, smooth: self.visual.smooth_transitions };
                let presented = self.transition.present(actor, &step)?;
                let pose = self.transition.pose(actor);
                let pointer = self.pointer.take();
                Self::journal_pointer(self.journal.as_ref(), u, click_ui, Some(pointer));
                let camera = if manual_camera {
                    pointer
                } else {
                    CameraInput { flag: false, left_button: false, shift: false, mouse_dx: 0, mouse_dy: 0, wheel: 0 }
                };
                // The camera candidate (and the committed save camera) is authoritative: never the presented pose.
                let authoritative = actor.pose.osaka();
                let source = openosaka_scene::scene::AuthoritativePose {
                    transforms: authoritative.len(),
                    scalars: |index| *authoritative[index].scalars(),
                    instance: actor.instance,
                    body: presented.body,
                };
                self.scene.update(pose, &self.held, presented.instance, dt, camera, &source)?;
                for (slot, (prop, written, gate_written)) in actor.pose.props().enumerate() {
                    let sample = self.transition.present_prop(slot, prop.scalars(), written, gate_written, &step);
                    if sample.written || gate_written {
                        self.scene.set_prop(
                            prop.name(),
                            sample.written.then_some(sample.scalars),
                            gate_written.then(|| prop.render_gate()),
                        )?;
                    }
                }
                self.sim.clear_pose_written();
            }
            if last_callback {
                self.capture_presentation(capture_state)?;
            } else if self.pacing == Pacing::Modern {
                self.scene.step_secondary(INTERVAL_MS, false)?;
            }
            if self.pacing == Pacing::Modern {
                self.scene.finish_pass();
            }
        }
        self.scene.finish_pass();
        self.settle_audio();
        Ok(callbacks)
    }

    /// `false` skips building the frame of later passes (the simulation is unaffected); `true` is the default.
    pub fn set_prepare_presentation(&mut self, prepare: bool) {
        self.prepare_presentation = prepare;
    }

    pub(super) fn capture_presentation(&mut self, capture_state: bool) -> Result<(), WorldError> {
        self.presentation = None;
        // Cloth advances one canonical tick per pass: one callback per frame (original) or the fixed game clock (modern).
        self.scene.advance_pass(INTERVAL_MS, projection(self.viewport))?;
        if !self.prepare_presentation {
            return Ok(());
        }
        self.presentation = Some(self.scene.prepare()?);
        self.presentation_updates = self.sim.updates();
        self.presentation_state = capture_state.then(|| state_line(&self.sim));
        Ok(())
    }
}

impl<'s> Autonomous<'s> {
    /// Construction frame at update zero, with no simulation or secondary integration.
    pub fn initial_frame(&mut self) -> Result<Frame<'s>, WorldError> {
        self.scene.set_appearance(
            self.sim.appearance().node_gates().iter().map(|gate| (gate.node, gate.gate)),
            self.sim.appearance().textures().iter().map(|texture| (texture.material, texture.texture)),
        )?;
        self.scene.set_item_gates(self.sim.items().scene_element_gates())?;
        let lighting = *self.sim.lighting();
        self.scene.set_time_of_day(lighting.vectors, lighting.fades)?;
        self.held.clear();
        self.held.extend(self.sim.actor().pose.held_type14_values());
        let actor = self.sim.actor();
        let pose = actor.pose.osaka().iter().map(|transform| PoseWrite {
            scalars: *transform.scalars(),
            gate: transform.render_gate(),
            type14: transform.type14(),
            written: true,
        });
        let scene = self.scene.initial_frame(pose, &self.held, actor.instance, projection(self.viewport))?;
        Ok(Frame {
            scene,
            interaction: interaction(&self.sim),
            updates: self.sim.updates(),
            state: state_line(&self.sim),
            real_us: 0,
            cut: true,
            previous: None,
        })
    }

    /// Allocates the re-projection of the shown frame for the current canvas and UI layout (after a Resolution or
    /// Clip change); apply it with `PreparedScene::reproject`. The frame keeps its own FOV, view and poses: only the
    /// aspect and the UI viewport and TV roots (both open and live; the frame picks its captured stage) come from
    /// here. No time advances and no scene state is presented.
    pub fn reprojection(&mut self) -> Result<Reprojection, WorldError> {
        let ui =
            UiLayout { viewport: self.ui_viewport, tv_open: self.shop_roots.tv(0), tv_live: self.shop_roots.tv(1) };
        self.scene.reprojection(projection(self.viewport).aspect, ui).map_err(WorldError::from)
    }
}
