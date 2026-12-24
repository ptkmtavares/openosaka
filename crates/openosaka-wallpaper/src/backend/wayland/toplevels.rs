//! The applications' windows through `zwlr_foreign_toplevel_manager_v1`: each one's state and outputs. The protocol
//! names no workspace, so a window on a hidden workspace still claims its output; the tracker therefore counts, on each
//! output, only the window that was focused there last, and forgets it when the focus leaves it for no window at all
//! (an empty workspace).

use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, Proxy, QueueHandle, event_created_child, globals::GlobalList,
        protocol::wl_output::WlOutput,
    },
    protocols_wlr::foreign_toplevel::v1::client::{
        zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
        zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
    },
};

use super::handlers::{Seen, State};
use crate::presentation::pause::Windows;

/// The states of `zwlr_foreign_toplevel_handle_v1.state` the wallpaper acts on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Flags {
    maximized: bool,
    minimized: bool,
    activated: bool,
    fullscreen: bool,
}

impl Flags {
    /// Reads the protocol's array of states, 32-bit values in the host's byte order.
    fn from_states(states: &[u8]) -> Self {
        let mut flags = Self::default();
        for value in states.as_chunks().0.iter().map(|bytes| u32::from_ne_bytes(*bytes)) {
            match zwlr_foreign_toplevel_handle_v1::State::try_from(value) {
                Ok(zwlr_foreign_toplevel_handle_v1::State::Maximized) => flags.maximized = true,
                Ok(zwlr_foreign_toplevel_handle_v1::State::Minimized) => flags.minimized = true,
                Ok(zwlr_foreign_toplevel_handle_v1::State::Activated) => flags.activated = true,
                Ok(zwlr_foreign_toplevel_handle_v1::State::Fullscreen) => flags.fullscreen = true,
                _ => {}
            }
        }
        flags
    }
}

struct Toplevel<H, O> {
    handle: H,
    outputs: Vec<O>,
    /// The state being sent, and the one the last `done` made current.
    pending: Flags,
    current: Flags,
}

/// The windows the compositor reported, by handle `H`, on outputs `O`.
pub(super) struct Tracker<H, O> {
    toplevels: Vec<Toplevel<H, O>>,
    /// The window focused last on each output.
    last: Vec<(O, H)>,
    /// The focused window as of the last `settle`.
    focused: Option<H>,
}

impl<H: Clone + PartialEq, O: Clone + PartialEq> Tracker<H, O> {
    pub(super) fn new() -> Self {
        Self { toplevels: Vec::new(), last: Vec::new(), focused: None }
    }

    fn add(&mut self, handle: H) {
        self.toplevels.push(Toplevel {
            handle,
            outputs: Vec::new(),
            pending: Flags::default(),
            current: Flags::default(),
        });
    }

    fn toplevel(&mut self, handle: &H) -> Option<&mut Toplevel<H, O>> {
        self.toplevels.iter_mut().find(|toplevel| toplevel.handle == *handle)
    }

    fn enter(&mut self, handle: &H, output: O) {
        if let Some(toplevel) = self.toplevel(handle)
            && !toplevel.outputs.contains(&output)
        {
            toplevel.outputs.push(output);
        }
    }

    fn leave(&mut self, handle: &H, output: &O) {
        if let Some(toplevel) = self.toplevel(handle) {
            toplevel.outputs.retain(|entered| entered != output);
        }
    }

    fn state(&mut self, handle: &H, flags: Flags) {
        if let Some(toplevel) = self.toplevel(handle) {
            toplevel.pending = flags;
        }
    }

    fn done(&mut self, handle: &H) {
        if let Some(toplevel) = self.toplevel(handle) {
            toplevel.current = toplevel.pending;
        }
    }

    fn close(&mut self, handle: &H) {
        self.toplevels.retain(|toplevel| toplevel.handle != *handle);
        self.last.retain(|(_, last)| last != handle);
    }

    /// Takes in a batch of events: remembers the focused window on its outputs, or forgets the one that lost the focus
    /// to no window.
    pub(super) fn settle(&mut self) {
        let focused = self.toplevels.iter().find(|toplevel| toplevel.current.activated);
        match focused {
            Some(toplevel) => {
                for output in &toplevel.outputs {
                    self.last.retain(|(seen, _)| seen != output);
                    self.last.push((output.clone(), toplevel.handle.clone()));
                }
            }
            None => {
                if let Some(gone) = &self.focused {
                    self.last.retain(|(_, last)| last != gone);
                }
            }
        }
        self.focused = focused.map(|toplevel| toplevel.handle.clone());
    }

    /// What the windows do on `output`.
    pub(super) fn windows(&self, output: &O) -> Windows {
        let on_output = |handle: &H| {
            self.toplevels.iter().find(|toplevel| {
                toplevel.handle == *handle && !toplevel.current.minimized && toplevel.outputs.contains(output)
            })
        };
        let focused = self.focused.as_ref().and_then(&on_output).is_some();
        let last = self.last.iter().find(|(seen, _)| seen == output).and_then(|(_, handle)| on_output(handle));
        let flags = last.map(|toplevel| toplevel.current).unwrap_or_default();
        Windows { focused, maximized: flags.maximized && !flags.fullscreen, fullscreen: flags.fullscreen }
    }
}

/// The bound manager and what it reported.
pub(super) struct Toplevels {
    pub(super) tracker: Tracker<ZwlrForeignToplevelHandleV1, WlOutput>,
}

impl Toplevels {
    /// Binds the manager, which then reports every window; `None` when the compositor has none.
    pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Option<Self> {
        globals.bind::<ZwlrForeignToplevelManagerV1, _, _>(qh, 1..=3, ()).ok()?;
        Some(Self { tracker: Tracker::new() })
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event
            && let Some(toplevels) = &mut state.toplevels
        {
            toplevels.tracker.add(toplevel);
        }
    }

    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(toplevels) = &mut state.toplevels else { return };
        let tracker = &mut toplevels.tracker;
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::OutputEnter { output } => tracker.enter(handle, output),
            zwlr_foreign_toplevel_handle_v1::Event::OutputLeave { output } => tracker.leave(handle, &output),
            zwlr_foreign_toplevel_handle_v1::Event::State { state } => {
                tracker.state(handle, Flags::from_states(&state));
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                tracker.done(handle);
                state.seen.push(Seen::Toplevels);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                tracker.close(handle);
                if handle.is_alive() {
                    handle.destroy();
                }
                state.seen.push(Seen::Toplevels);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOCUSED: Flags = Flags { maximized: false, minimized: false, activated: true, fullscreen: false };
    const FOCUSED_MAXIMIZED: Flags = Flags { maximized: true, ..FOCUSED };
    const MAXIMIZED: Flags = Flags { activated: false, ..FOCUSED_MAXIMIZED };

    /// Sends `flags` for `handle` and ends the batch.
    fn send(tracker: &mut Tracker<u32, u32>, changes: &[(u32, Flags)]) {
        for &(handle, flags) in changes {
            tracker.state(&handle, flags);
            tracker.done(&handle);
        }
        tracker.settle();
    }

    fn windows(focused: bool, maximized: bool) -> Windows {
        Windows { focused, maximized, fullscreen: false }
    }

    #[test]
    fn a_maximized_window_keeps_its_output_while_the_focus_is_on_another_one() {
        let mut tracker = Tracker::new();
        tracker.add(1);
        tracker.enter(&1, 10);
        tracker.add(2);
        tracker.enter(&2, 20);
        send(&mut tracker, &[(1, FOCUSED_MAXIMIZED)]);
        assert_eq!(tracker.windows(&10), windows(true, true));
        send(&mut tracker, &[(1, MAXIMIZED), (2, FOCUSED)]);
        assert_eq!(tracker.windows(&10), windows(false, true));
        assert_eq!(tracker.windows(&20), windows(true, false));
    }

    #[test]
    fn a_window_left_for_an_empty_workspace_no_longer_counts() {
        let mut tracker = Tracker::new();
        tracker.add(1);
        tracker.enter(&1, 10);
        send(&mut tracker, &[(1, FOCUSED_MAXIMIZED)]);
        send(&mut tracker, &[(1, MAXIMIZED)]);
        assert_eq!(tracker.windows(&10), Windows::default(), "the protocol still lists it on the output");
    }

    #[test]
    fn the_window_focused_last_on_an_output_replaces_the_one_before() {
        let mut tracker = Tracker::new();
        for handle in [1, 2] {
            tracker.add(handle);
            tracker.enter(&handle, 10);
        }
        send(&mut tracker, &[(1, FOCUSED_MAXIMIZED)]);
        send(&mut tracker, &[(1, MAXIMIZED), (2, FOCUSED)]);
        assert_eq!(tracker.windows(&10), windows(true, false), "a window over the maximized one");
        tracker.close(&2);
        tracker.settle();
        assert_eq!(tracker.windows(&10), Windows::default());
    }

    #[test]
    fn minimized_and_departed_windows_do_not_count() {
        let mut tracker = Tracker::new();
        tracker.add(1);
        tracker.enter(&1, 10);
        send(&mut tracker, &[(1, FOCUSED_MAXIMIZED)]);
        send(&mut tracker, &[(1, Flags { minimized: true, ..FOCUSED_MAXIMIZED })]);
        assert_eq!(tracker.windows(&10), Windows::default());
        send(&mut tracker, &[(1, FOCUSED_MAXIMIZED)]);
        tracker.leave(&1, &10);
        assert_eq!(tracker.windows(&10), Windows::default());
    }

    #[test]
    fn a_full_screen_window_is_not_also_maximized() {
        let mut tracker = Tracker::new();
        tracker.add(1);
        tracker.enter(&1, 10);
        send(&mut tracker, &[(1, Flags { fullscreen: true, ..FOCUSED_MAXIMIZED })]);
        assert_eq!(tracker.windows(&10), Windows { focused: true, maximized: false, fullscreen: true });
    }

    #[test]
    fn the_states_are_read_from_the_protocol_array() {
        let states: Vec<u8> = [0u32, 2].iter().flat_map(|state| state.to_ne_bytes()).collect();
        assert_eq!(Flags::from_states(&states), FOCUSED_MAXIMIZED);
        assert_eq!(Flags::from_states(&[1, 0, 0]), Flags::default(), "a torn value is ignored");
    }
}
