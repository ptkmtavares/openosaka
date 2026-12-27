//! The OpenOsaka menu inside the window: what it is given when it opens, how it is fed window events and drawn, and what
//! the application does for each of its requests. The menu itself (`openosaka-menu`) never touches the file system, the
//! simulation or the GPU; every effect happens here, with the library calls the matching `openosaka` command makes.

use std::path::{Path, PathBuf};
use std::time::Instant;

use openosaka_config::{Change, Mode, SaveName, Settings, presets};
use openosaka_input::Action as Input;
use openosaka_menu::host::{
    Build, Cue, ExitOp, FilePurpose, ModsRequest, ModsView, Platform, Playing, PresetsRequest, Reply, Request,
    SavesRequest, Snapshot,
};
use openosaka_menu::{Area, Menu, Repaint};
use openosaka_runtime::saves::{Condition, OwnedItems, Saves};
use openosaka_sim::Tables;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::menu_audio::{Feedback, MENU_CLOSE, MENU_OPEN};
use super::{App, Event, Exit};
use crate::menu_data;
use crate::simulate::hud::Persist;
use crate::simulate::input::bound_key;

/// The share of the shorter window side that the clipped window's 4:3 area uses. The rectangle inscribed in the round
/// mask is `0.8` by `0.6` of that side; the menu keeps `8` percent inside it so the badge and the shadows stay visible.
const CLIPPED_SIDE: f32 = 0.8 * 0.92;

/// The OpenOsaka menu and what the window keeps for it.
pub(in crate::simulate) struct MenuHost<'s> {
    pub(in crate::simulate) menu: Menu,
    /// Operations that run when the game ends, in the order they were queued.
    pub(in crate::simulate) ops: Vec<ExitOp>,
    /// The mods as the game started with them: the first list the menu asked for, before any change of its own.
    mods_at_start: Option<ModsView>,
    /// The rows of the session's rules, mods included: the items the menu names and the saves are read with.
    tables: &'s Tables<'s>,
    /// The progression of the save that plays as of the pause that opened the menu, which its file does not hold yet.
    /// A copy or an export of that save takes it.
    playing_image: Option<Vec<u8>>,
    /// Lines the previous run could not finish before it restarted this one, shown when the menu first opens.
    notices: Vec<String>,
    /// Newest pause request id; the acknowledgement of an older one says nothing about the numbers.
    pub(in crate::simulate) pause_request: Option<u64>,
    /// The menu was open and the game is paused for it: when it goes dormant the game resumes.
    holding: bool,
    /// The game is known to be paused for the menu: its scene does not change, so it need not be drawn again.
    acked: bool,
    /// The player chose Quit or Restart now: the game ends once a frame has shown the busy screen.
    leaving: Option<Leaving>,
    /// A native file dialog is open on its own thread; no second one opens meanwhile.
    picking: bool,
    feedback: Feedback,
}

/// How the game ends after the menu's request.
struct Leaving {
    /// Start the game again after the queued operations.
    restart: bool,
    /// A frame with the busy screen was presented since the request.
    shown: bool,
}

impl<'s> MenuHost<'s> {
    pub(in crate::simulate) fn new(notices: Vec<String>, tables: &'s Tables<'s>) -> Self {
        Self {
            menu: Menu::new(),
            ops: Vec::new(),
            mods_at_start: None,
            tables,
            playing_image: None,
            notices,
            pause_request: None,
            holding: false,
            acked: false,
            leaving: None,
            picking: false,
            feedback: Feedback::default(),
        }
    }

    /// Whether the pause that opened the menu has taken effect.
    pub(in crate::simulate) fn pause_acknowledged(&self) -> bool {
        self.acked
    }

    /// What the save that plays holds at the pause, for the menu.
    fn playing(balance: u32, completion: f32, day_seconds: f32, items: OwnedItems) -> Reply {
        Reply::Playing(Playing {
            balance,
            completion,
            cleared: items.cleared,
            day_seconds,
            owned: menu_data::owned(items),
        })
    }
}

fn platform(window: &winit::window::Window) -> Platform {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Wayland(_)) => Platform::Wayland,
        Ok(RawWindowHandle::Win32(_)) => Platform::Windows,
        _ => Platform::X11,
    }
}

impl App<'_, '_> {
    /// Whether the OpenOsaka menu is open or sliding closed.
    pub(in crate::simulate) fn openosaka_menu_shown(&self) -> bool {
        self.menu.as_ref().is_some_and(|host| host.menu.shown())
    }

    /// The menu key opened the menu: pauses the game and hands the menu what is running.
    pub(in crate::simulate) fn open_openosaka_menu(&mut self) {
        let Some(snapshot) = self.menu_snapshot() else { return };
        if self.openosaka_menu_shown() {
            return;
        }
        self.set_paused(true);
        self.cursor.rotating = false;
        self.refresh_cursor();
        let Some(host) = self.menu.as_mut() else { return };
        host.holding = true;
        host.acked = false;
        host.playing_image = None;
        host.menu.open(snapshot);
        for notice in std::mem::take(&mut host.notices) {
            host.menu.reply(Reply::Notice(notice));
        }
        host.feedback.played(Instant::now());
        self.interface_cue(MENU_OPEN);
        // Original pacing pauses on the spot, so the numbers are known; modern pacing sends them when the pass thread
        // acknowledges the pause (`menu_paused`).
        if let Some(world) = self.world.as_deref()
            && let Some(host) = self.menu.as_mut()
        {
            host.acked = true;
            let values = world.menu_values();
            host.playing_image = world.progress_image();
            let playing = MenuHost::playing(values.balance, values.progress, values.day_seconds, world.owned_items());
            host.menu.reply(playing);
        }
        self.redraw_now();
    }

    /// The pass thread acknowledged the pause that opened the menu: the numbers of the save that plays are read.
    pub(in crate::simulate) fn menu_paused(&mut self, request: u64) {
        let Some(host) = self.menu.as_mut().filter(|host| host.menu.shown()) else { return };
        if host.pause_request.is_some_and(|latest| latest != request) {
            return;
        }
        host.acked = true;
        if let (Some(values), Some(items)) = (self.shared.menu_values(), self.shared.owned_items()) {
            host.playing_image = self.shared.progress_image();
            let playing = MenuHost::playing(values.balance, values.progress, values.day_seconds, items);
            host.menu.reply(playing);
        }
    }

    fn menu_snapshot(&mut self) -> Option<Snapshot> {
        let window = self.window.clone()?;
        let forced = self.forced_keys();
        let (wallpaper, wallpaper_own) = menu_data::wallpaper_view(&self.settings);
        let host = self.menu.as_mut()?;
        let catalogue = menu_data::catalogue(host.tables);
        Some(Snapshot {
            settings: self.settings.clone(),
            running: self.startup_settings.clone(),
            forced,
            platform: platform(&window),
            build: Build {
                sound: cfg!(feature = "audio"),
                mods: cfg!(feature = "mods"),
                wallpaper: cfg!(feature = "wallpaper"),
            },
            save: self.persistence.as_ref().map_or_else(|| self.settings.game.save.clone(), |p| p.save.clone()),
            playing: None,
            catalogue,
            ops: host.ops.clone(),
            mods_at_start: host.mods_at_start.clone(),
            wallpaper,
            wallpaper_own,
        })
    }

    /// The keys the command line forces: their values come from `--set`, `--preset` or `--content`, not the file.
    fn forced_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if let Ok(address) = openosaka_config::locate(name)
                && address.mode != Some(Mode::Wallpaper)
                && !keys.iter().any(|key| key == address.key.name)
            {
                keys.push(address.key.name.to_owned());
            }
        };
        for (name, _) in &self.overrides.set {
            add(name);
        }
        if let Some(preset) = &self.overrides.preset
            && let Ok(preset) = presets::load(preset, &self.settings.presets_dir())
        {
            for (address, _) in preset.entries() {
                add(&address.name());
            }
        }
        if self.overrides.content.is_some() {
            add("paths.content");
        }
        keys
    }

    /// The window event for the menu: gives it to egui and, for the events the game must not see while the menu is
    /// open, takes the place of the game's own handling. Returns whether the game's handling is skipped.
    pub(in crate::simulate) fn menu_event(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) -> bool {
        let Some(window) = self.window.clone() else { return false };
        let Some(host) = self.menu.as_mut().filter(|host| host.menu.shown()) else { return false };
        let used = host.menu.on_window_event(&window, event);
        let handled = match event {
            WindowEvent::MouseInput { state, button, .. } => {
                if *state == ElementState::Pressed {
                    let trigger = match button {
                        MouseButton::Left => Some(openosaka_config::MouseButton::Left),
                        MouseButton::Right => Some(openosaka_config::MouseButton::Right),
                        MouseButton::Middle => Some(openosaka_config::MouseButton::Middle),
                        _ => None,
                    };
                    if let Some(button) = trigger
                        && self.menu_press(openosaka_config::Trigger::Button(button), used, false)
                    {
                        event_loop.exit();
                    }
                }
                true
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = bound_key(code)
                    && self.menu_press(openosaka_config::Trigger::Key(key), used, true)
                {
                    event_loop.exit();
                }
                true
            }
            WindowEvent::MouseWheel { .. } | WindowEvent::Touch(_) | WindowEvent::Ime(_) => true,
            _ => false,
        };
        // Hover colours and tooltips follow the pointer, and nothing else draws while the game is paused.
        let pointer = matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::CursorLeft { .. });
        if handled || used || pointer {
            self.menu_requests(event_loop);
            self.redraw_now();
        }
        handled
    }

    /// A key or a button went down while the menu is open: the menu key closes it, and a left press the menu did not
    /// use moves the window. Returns whether the exit key asks to save and quit.
    fn menu_press(&mut self, trigger: openosaka_config::Trigger, used: bool, key: bool) -> bool {
        let inputs = self.router.pressed(trigger);
        // A binding waits for this press: it is the answer, not the exit key, the menu key or a drag of the window.
        if self.menu.as_ref().is_some_and(|host| host.menu.capturing()) {
            return false;
        }
        // A key typed into a field belongs to it. Any other key reaches the bindings, whatever has the focus: the menu
        // key still closes the menu after a Tab. A mouse button over the panel still closes it: the foot says "Right
        // click: back to the room".
        let host = self.menu.as_ref();
        if key && host.is_some_and(|host| host.menu.typing()) {
            return false;
        }
        // The keys that move through the menu (Tab, the arrows) and the keys it answers itself (by default Escape goes
        // back) never quit while it is open.
        let navigation = matches!(trigger, openosaka_config::Trigger::Key(code) if openosaka_config::MENU_NAVIGATION_KEYS.contains(&code));
        let owned = self.menu.as_ref().is_some_and(|host| host.menu.owns(trigger));
        if inputs.contains(Input::Exit) && !navigation && !owned {
            return true;
        }
        if inputs.contains(Input::Menu) {
            self.close_openosaka_menu();
        } else if used && (key || host.is_some_and(|host| host.menu.pointer_over_panel())) {
            // The menu answers a press on its panel. The rest of the window it only dims, and a left drag there moves
            // the window.
            return false;
        } else if !key
            && trigger == openosaka_config::Trigger::Button(openosaka_config::MouseButton::Left)
            && self.settings.drag.window_move
        {
            self.drag_window();
        }
        false
    }

    /// The menu key closes the menu like Back to the room does (unless a key binding is being captured). The game
    /// resumes when the closing slide ends (`menu_idle`).
    pub(in crate::simulate) fn close_openosaka_menu(&mut self) {
        if self.menu.as_mut().is_some_and(|host| host.menu.press_menu_key()) {
            self.redraw_now();
        }
    }

    /// The area the menu may use, in surface pixels: the whole window, as the mockup's menu fills its window and lays
    /// itself out for the window's shape, or the 4:3 rectangle inscribed in the round mask of a clipped window.
    pub(in crate::simulate) fn menu_area(&self, surface: (u32, u32)) -> Area {
        let (width, height) = (surface.0 as f32, surface.1 as f32);
        if !self.clip {
            return Area { x: 0.0, y: 0.0, width, height };
        }
        let side = width.min(height);
        let (clipped_width, clipped_height) = (side * CLIPPED_SIDE, side * 0.75 * CLIPPED_SIDE);
        Area {
            x: (width - clipped_width) / 2.0,
            y: (height - clipped_height) / 2.0,
            width: clipped_width,
            height: clipped_height,
        }
    }

    /// Resumes the game once the menu has finished sliding away and lets go of everything it held.
    pub(in crate::simulate) fn menu_idle(&mut self) {
        let Some(host) = self.menu.as_mut() else { return };
        if !(host.holding && host.menu.dormant()) {
            return;
        }
        host.holding = false;
        host.acked = false;
        host.menu.release();
        // egui-winit turns the input method off only in a frame without a focused field, and the last frame is gone.
        if let Some(window) = &self.window {
            window.set_ime_allowed(false);
        }
        if let Some((context, _)) = self.renderer.as_mut() {
            context.release_ui();
        }
        self.set_paused(false);
        // egui set the window's cursor itself: the game's own choice is made again.
        self.cursor.cursor_shown = None;
        self.refresh_cursor();
        self.redraw_now();
    }

    /// After a frame with the menu: answers its requests, resumes the game when it has slid away, and schedules the next
    /// frame when the menu asked for one.
    pub(in crate::simulate) fn menu_after_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        repaint: Option<Repaint>,
        presented: bool,
    ) {
        if let Some(repaint) = repaint {
            self.menu_repaint(repaint, Instant::now());
        }
        // A request changed the settings, the window or the world: the next frame is laid out against what it left.
        if self.menu_requests(event_loop) {
            self.redraw_now();
        }
        self.menu_leave(event_loop, presented);
        self.menu_idle();
    }

    /// Ends the game for Quit and Restart now. The model shows the busy screen in the step that makes the request, and
    /// the queued operations (a mod build) run with no other sign of life, so the game waits for a frame that shows it:
    /// the one after the request, and then ends.
    fn menu_leave(&mut self, event_loop: &ActiveEventLoop, presented: bool) {
        let Some(leaving) = self.menu.as_mut().and_then(|host| host.leaving.as_mut()) else { return };
        if presented && leaving.shown {
            let restart = leaving.restart;
            self.restart_requested |= restart;
            event_loop.exit();
            return;
        }
        leaving.shown |= presented;
        self.redraw_now();
    }

    fn menu_repaint(&mut self, repaint: Repaint, now: Instant) {
        match repaint {
            Repaint::Now => self.request_present(),
            Repaint::After(delay) => {
                let at = now + delay;
                self.pacing.redraw_due = Some(self.pacing.redraw_due.map_or(at, |due| due.min(at)));
            }
            Repaint::Idle => {}
        }
    }

    /// The settings the running game now uses, for the menu's own settings (theme, size, motion) and its "applies now"
    /// marks.
    pub(in crate::simulate) fn menu_applied(&mut self, settings: &Settings) {
        if let Some(host) = self.menu.as_mut().filter(|host| host.menu.shown()) {
            host.menu.reply(Reply::Applied(Box::new(settings.clone())));
        }
    }

    /// How the run ends: closed, or on its way to the wallpaper or to a restart.
    pub(super) fn exit(&mut self) -> Exit {
        let ops = self.menu.as_mut().map(|host| std::mem::take(&mut host.ops)).unwrap_or_default();
        if self.switch_requested {
            Exit::Switch(ops)
        } else if self.restart_requested {
            Exit::Restart(ops)
        } else {
            Exit::Closed(ops)
        }
    }

    /// Answers every request the menu has made, and those its replies cause.
    pub(in crate::simulate) fn menu_requests(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let mut handled = false;
        let mut cue = None;
        let mut closing = false;
        while let Some(host) = self.menu.as_mut() {
            let requests: Vec<Request> = host.menu.take_requests().collect();
            if requests.is_empty() {
                break;
            }
            handled = true;
            for request in requests {
                closing |= request == Request::Resume;
                self.menu_request(event_loop, request, &mut cue);
            }
        }
        if closing {
            self.interface_cue(MENU_CLOSE);
        } else if let Some(cue) = cue
            && let Some(host) = &mut self.menu
            && host.menu.is_open()
            && host.feedback.allow(cue, Instant::now())
        {
            let sound = host.feedback.sound(cue);
            self.interface_cue(sound);
        }
        handled
    }

    pub(super) fn reply(&mut self, reply: Reply) {
        let Some(host) = self.menu.as_mut() else { return };
        if matches!(reply, Reply::Picked(..) | Reply::Folder(..)) {
            host.picking = false;
            // The menu closed while the dialog was open: there is nothing left to answer.
            if !host.menu.shown() {
                return;
            }
        }
        let reply = wrong_mod_archive(reply);
        host.menu.reply(reply);
    }

    fn menu_request(&mut self, event_loop: &ActiveEventLoop, request: Request, cue: &mut Option<Cue>) {
        match request {
            Request::Write(pairs) => {
                let result = self.menu_write(&pairs, false);
                self.reply(Reply::Written(result));
            }
            Request::WriteWallpaper(pairs) => {
                let result = self.menu_write(&pairs, true);
                self.reply(Reply::WrittenWallpaper(result));
            }
            Request::Saves(request) => self.menu_saves(request),
            Request::Mods(request) => self.menu_mods(request),
            Request::Presets(request) => self.menu_presets(request),
            Request::Stickers(keys) => {
                let reply = menu_data::stickers_reply(&self.content_dir, &self.startup_settings.mods_dir(), &keys);
                self.reply(reply);
            }
            Request::SoundDevices => {
                // Listing the devices asks every audio system, which can take a moment: off the event loop.
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let _ = proxy.send_event(Event::MenuReply(menu_data::sound_devices_reply()));
                });
            }
            Request::Gpus => {
                // Listing the cards creates a graphics instance for each backend: off the event loop.
                let (proxy, backend) = (self.proxy.clone(), self.startup_settings.graphics.backend);
                std::thread::spawn(move || {
                    let _ = proxy.send_event(Event::MenuReply(menu_data::gpus_reply(backend)));
                });
            }
            Request::Screens => {
                // The names winit gives are the ones the wallpaper matches `wallpaper.output` against.
                let screens = event_loop
                    .available_monitors()
                    .filter_map(|monitor| {
                        let size = monitor.size();
                        Some(openosaka_menu::host::Screen { name: monitor.name()?, size: (size.width, size.height) })
                    })
                    .collect();
                self.reply(Reply::Screens(screens));
            }
            Request::Queue(op) => {
                if let Some(host) = self.menu.as_mut() {
                    host.ops.push(op);
                }
            }
            Request::Unqueue(index) => {
                if let Some(host) = self.menu.as_mut() {
                    host.ops.try_remove(index);
                }
            }
            Request::PickFolder { key } => {
                self.pick(
                    "Choose a folder",
                    |dialogs, parent, title| dialogs.pick_folder_over(parent, title),
                    move |picked| Reply::Folder(key, picked),
                );
            }
            Request::PickFile(purpose) => {
                let filter: Option<(&'static str, &'static [&'static str])> = match purpose {
                    FilePurpose::AddMod | FilePurpose::UpdateMod(_) => Some(("Mod", &["zip"])),
                    FilePurpose::Picture(_) => Some(("Picture", &["png"])),
                    FilePurpose::ImportSave | FilePurpose::ExportSave(_) => None,
                };
                self.pick(
                    pick_title(&purpose),
                    move |dialogs, parent, title| dialogs.pick_file_over(parent, title, filter),
                    move |picked| Reply::Picked(purpose, picked),
                );
            }
            Request::SaveFile { purpose, suggested } => {
                self.pick(
                    pick_title(&purpose),
                    move |dialogs, parent, title| dialogs.save_file_over(parent, title, &suggested),
                    move |picked| Reply::Picked(purpose, picked),
                );
            }
            Request::Cue(next) => Feedback::offer(cue, next),
            Request::Resume => {
                if let Some(host) = self.menu.as_mut() {
                    host.menu.close();
                }
            }
            Request::Quit => self.leave(false),
            Request::Restart => self.leave(true),
        }
    }

    /// Ends the game once a frame has shown the busy screen (`menu_leave`); `restart` starts it again afterwards.
    fn leave(&mut self, restart: bool) {
        if let Some(host) = self.menu.as_mut() {
            host.leaving = Some(Leaving { restart, shown: false });
        }
        self.redraw_now();
    }

    /// Runs a native file dialog on its own thread, so the event loop keeps answering the system while it is open, and
    /// sends what `answer` makes of the chosen path (`None` when cancelled) back as the menu's reply. A system without
    /// a file dialog says so. The dialog belongs to the game window, so it opens over it. One dialog at a time: a
    /// request made while one is open is dropped.
    fn pick(
        &mut self,
        title: &'static str,
        ask: impl FnOnce(&openosaka_desktop::dialogs::Dialogs, &winit::window::Window, &str) -> Option<PathBuf>
        + Send
        + 'static,
        answer: impl FnOnce(Option<PathBuf>) -> Reply + Send + 'static,
    ) {
        let proxy = self.proxy.clone();
        let Some(window) = self.window.clone() else { return };
        let Some(host) = self.menu.as_mut() else { return };
        if std::mem::replace(&mut host.picking, true) {
            return;
        }
        let spawned = std::thread::Builder::new().name("menu-dialog".to_owned()).spawn(move || {
            let dialogs = openosaka_desktop::dialogs::Dialogs::detect();
            if dialogs.is_none() {
                let notice = Reply::Notice("This system has no file dialog.".to_owned());
                let _ = proxy.send_event(Event::MenuReply(notice));
            }
            let picked = dialogs.and_then(|dialogs| ask(&dialogs, &window, title));
            let _ = proxy.send_event(Event::MenuReply(answer(picked)));
        });
        if let Err(error) = spawned {
            host.picking = false;
            host.menu.reply(Reply::Notice(format!("The file dialog could not be opened: {error}")));
        }
    }

    /// Writes the settings and lets the running game follow the file, as it would after an edit in a text editor.
    /// With `wallpaper`, the keys are written to the tables of the wallpaper (`[wallpaper.audio]`): the running game does
    /// not read them.
    fn menu_write(&mut self, pairs: &[(&'static str, Option<String>)], wallpaper: bool) -> Result<(), String> {
        let names: Vec<String> = pairs
            .iter()
            .map(|(key, _)| if wallpaper { format!("wallpaper.{key}") } else { (*key).to_owned() })
            .collect();
        let changes: Vec<Change<'_>> = pairs
            .iter()
            .zip(&names)
            .map(|((_, value), name)| match value {
                Some(value) => Change::Set(name, value),
                None => Change::Reset(name),
            })
            .collect();
        self.write_settings(&changes)
    }

    /// Writes `changes` to the settings file and applies what the file then says to this run.
    fn write_settings(&mut self, changes: &[Change<'_>]) -> Result<(), String> {
        let before = self.settings.clone();
        let written =
            self.settings.update(changes, &self.protected).map_err(|error| Persist::from(error).to_string())?;
        self.settings = written
            .with_overrides(&self.overrides)
            .map_err(|error| Persist::Published(error.to_string()).to_string())?;
        if self.reload.is_none() {
            // The run started without a settings file: the one the write made is watched from now on, as of the values
            // before the write.
            let tracked = Settings { source: self.settings.source.clone(), ..before };
            self.reload = openosaka_config::reload::Reload::new(&tracked, self.overrides.clone(), Mode::Window);
            if let Some(reload) = &self.reload {
                let proxy = self.proxy.clone();
                self._watch = openosaka_desktop::watch::FileWatch::start(reload.path(), move || {
                    let _ = proxy.send_event(Event::SettingsChanged);
                });
            }
        }
        self.reload_settings();
        Ok(())
    }

    fn saves_dir(&self) -> Result<PathBuf, String> {
        self.persistence
            .as_ref()
            .map(|persistence| persistence.saves.clone())
            .ok_or_else(|| "this run does not save".to_owned())
    }

    fn menu_saves(&mut self, request: SavesRequest) {
        let dir = self.saves_dir();
        let Some(host) = self.menu.as_mut() else { return };
        let Ok(dir) = dir else {
            let reason = dir.err().unwrap_or_default();
            match request {
                SavesRequest::List => host.menu.reply(Reply::Saves(Vec::new())),
                SavesRequest::Owned(name) => host.menu.reply(Reply::Owned(name, Err(reason))),
                _ => host.menu.reply(Reply::Done(Err(reason))),
            }
            return;
        };
        let mut follow: Option<String> = None;
        let playing = self.persistence.as_ref().map_or_else(|| self.settings.game.save.clone(), |p| p.save.clone());
        let playing_image = host.playing_image.clone();
        let saves = Saves::at(&dir, host.tables);
        let done = |result: Result<(), openosaka_runtime::saves::SavesError>, text: String| match result {
            Ok(()) => Reply::Done(Ok(text)),
            Err(error) => Reply::Done(Err(error.to_string())),
        };
        // An operation that reached the saves, worked or not, is followed by the new list: the files may have changed.
        let listed = |outcome: Reply| {
            let mut replies = vec![outcome];
            replies.extend(menu_data::saves_replies(&saves));
            replies
        };
        let replies = match request {
            SavesRequest::List => menu_data::saves_replies(&saves),
            SavesRequest::Owned(name) => vec![menu_data::owned_reply(&saves, name)],
            SavesRequest::Create(name) => {
                let text = format!("Save `{name}` made from the original's fresh state.");
                listed(done(saves.create(&name), text))
            }
            SavesRequest::Copy(from, to) => {
                let text = format!("Save `{to}` made from `{from}`.");
                // The save that plays is copied as it stands now: its file only holds the last save.
                let result = match &playing_image {
                    Some(image) if from == playing => saves.copy_image(image, &to),
                    _ => saves.copy(&from, &to),
                };
                listed(done(result, text))
            }
            SavesRequest::Rename(from, to) => {
                let text = format!("Save `{from}` is now `{to}`.");
                let result = saves.rename(&from, &to);
                // The save the file chose for the next start keeps being chosen under its new name.
                let chosen =
                    self.settings.game.save == from && !self.overrides.set.iter().any(|(key, _)| key == "game.save");
                if result.is_ok() && chosen {
                    follow = Some(to.to_string());
                }
                listed(done(result, text))
            }
            SavesRequest::Delete(name) => {
                let text = format!("Save `{name}` deleted.");
                listed(done(saves.delete(&name), text))
            }
            SavesRequest::Export(name, file) => {
                let text = format!("Save `{name}` written to {}.", file.display());
                // An export changes no save: the model asks for the list itself.
                clear_for_export(&saves, &name, &file);
                let result = match &playing_image {
                    Some(image) if name == playing => saves.export_image(image, &file),
                    _ => saves.export(&name, &file),
                };
                vec![done(result, text)]
            }
            SavesRequest::Import(file, name) => {
                let text = format!("Save `{name}` imported.");
                listed(done(saves.import(&file, &name), text))
            }
        };
        for reply in replies {
            host.menu.reply(reply);
        }
        if let Some(name) = follow {
            match self.menu_write(&[("game.save", Some(name))], false) {
                // The write needs a restart to take effect, so no reply follows from the running game: the menu is told
                // what plays next, and its guard against deleting that save follows the new name.
                Ok(()) => self.reply(Reply::Applied(Box::new(self.settings.clone()))),
                Err(error) => self.reply(Reply::Notice(error)),
            }
        }
    }

    #[cfg(feature = "mods")]
    fn menu_mods(&mut self, request: ModsRequest) {
        use openosaka_import::modpack::{self, RelativeOrder};
        use openosaka_menu::host::Relative;

        let (content, mods) = (self.content_dir.clone(), self.startup_settings.mods_dir());
        let replies = match request {
            ModsRequest::List => menu_data::mods_replies(&content, &mods, &self.settings.mod_options),
            ModsRequest::SetOption(name, word) => {
                let result = self.write_settings(&[Change::ModOption(&name, Some(&word))]);
                let text = format!("`{name}` is `{word}`; it applies from the next start.");
                let mut replies = vec![Reply::Done(result.map(|()| text))];
                replies.extend(menu_data::mods_replies(&content, &mods, &self.settings.mod_options));
                replies
            }
            ModsRequest::SetEnabled(id, enabled) => {
                let result = modpack::set_enabled(&mods, &id, enabled).map(|_| ());
                let mut replies = vec![mod_done(
                    result,
                    format!(
                        "Mod `{id}` {}; it applies from the next start.",
                        if enabled { "turned on" } else { "turned off" }
                    ),
                )];
                replies.extend(menu_data::mods_replies(&content, &mods, &self.settings.mod_options));
                replies
            }
            ModsRequest::Move(id, relative) => {
                let relative = match &relative {
                    Relative::Before(other) => RelativeOrder::Before(other),
                    Relative::After(other) => RelativeOrder::After(other),
                };
                let result = modpack::move_mod(&mods, &id, relative).map(|_| ());
                let mut replies = vec![mod_done(result, format!("Mod `{id}` moved; it applies from the next start."))];
                replies.extend(menu_data::mods_replies(&content, &mods, &self.settings.mod_options));
                replies
            }
        };
        for reply in replies {
            if let Reply::Mods(Some(view)) = &reply
                && let Some(host) = self.menu.as_mut()
                && host.mods_at_start.is_none()
            {
                host.mods_at_start = Some(view.clone());
            }
            self.reply(reply);
        }
    }

    #[cfg(not(feature = "mods"))]
    fn menu_mods(&mut self, request: ModsRequest) {
        match request {
            ModsRequest::List => self.reply(Reply::Mods(None)),
            ModsRequest::SetEnabled(..) | ModsRequest::Move(..) | ModsRequest::SetOption(..) => {
                self.reply(Reply::Done(Err("this build has no mods".to_owned())));
            }
        }
    }

    fn menu_presets(&mut self, request: PresetsRequest) {
        let dir = self.settings.presets_dir();
        let replies = match request {
            PresetsRequest::List => menu_data::presets_replies(&dir),
            PresetsRequest::Create { name, keys } => {
                let changed: Vec<&'static openosaka_config::keys::Key> =
                    keys.iter().filter_map(|key| openosaka_config::keys::key(key)).collect();
                let result = presets::Preset::from_changed(&name, &self.settings, &changed)
                    .map_err(|error| error.to_string())
                    .and_then(|(preset, _)| {
                        presets::create_file(&preset, &dir, false, &self.protected).map_err(|error| error.to_string())
                    });
                let reply = match result {
                    Ok(_) => Reply::Done(Ok(format!("Preset `{name}` saved."))),
                    Err(error) => Reply::Done(Err(error)),
                };
                let mut replies = vec![reply];
                replies.extend(menu_data::presets_replies(&dir));
                replies
            }
            PresetsRequest::Delete(name) => {
                let reply = match presets::delete_file(&name, &dir, &self.protected) {
                    Ok(_) => Reply::Done(Ok(format!("Preset `{name}` deleted."))),
                    Err(error) => Reply::Done(Err(error.to_string())),
                };
                let mut replies = vec![reply];
                replies.extend(menu_data::presets_replies(&dir));
                replies
            }
        };
        for reply in replies {
            self.reply(reply);
        }
    }
}

#[cfg(feature = "mods")]
fn mod_done(result: openosaka_import::Result<()>, text: String) -> Reply {
    match result {
        Ok(()) => Reply::Done(Ok(text)),
        Err(error) => Reply::Done(Err(error.to_string())),
    }
}

/// The title of the native dialog that picks a file for `purpose`.
fn pick_title(purpose: &FilePurpose) -> &'static str {
    match purpose {
        FilePurpose::ImportSave => "Import a save",
        FilePurpose::AddMod => "Add a mod",
        FilePurpose::UpdateMod(_) => "Update a mod",
        FilePurpose::ExportSave(_) => "Export a save",
        FilePurpose::Picture(_) => "Choose a picture",
    }
}

/// An archive picked to update the mod `id` that holds another mod is no answer: the player is told, and nothing is
/// queued. `modpack::update` replaces the mod the archive names, whatever was chosen.
#[cfg(feature = "mods")]
fn wrong_mod_archive(reply: Reply) -> Reply {
    let Reply::Picked(FilePurpose::UpdateMod(id), Some(path)) = &reply else { return reply };
    match openosaka_import::modpack::archive_id(path) {
        Ok(held) if held == *id => reply,
        Ok(held) => Reply::Notice(format!("{} holds the mod `{held}`, not `{id}`.", path.display())),
        Err(error) => Reply::Notice(format!("{} is not a mod: {error}", path.display())),
    }
}

#[cfg(not(feature = "mods"))]
fn wrong_mod_archive(reply: Reply) -> Reply {
    reply
}

/// The save dialog asked the player whether to replace `file`, and [`Saves::export`] never replaces a file: removes it
/// first when it is a regular file (never a directory or a link) and the save reads, so a save that cannot be exported
/// leaves the old file alone. Whatever stays in the way, the export then names it.
fn clear_for_export(saves: &Saves<'_>, name: &SaveName, file: &Path) {
    let regular = std::fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file());
    let readable = saves.info(name).is_ok_and(|info| matches!(info.condition, Condition::Ready(_)));
    if regular && readable {
        // A file that cannot be removed makes the export say it exists.
        drop(std::fs::remove_file(file));
    }
}
