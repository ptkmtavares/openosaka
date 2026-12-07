//! The state of the call in progress, reached by the functions of an API table that live as long as the VM.
//!
//! The tables a script receives (`f`, `a`) are built once per VM, so a call allocates nothing for them. Their functions
//! cannot borrow the state of one call (the facts, the generator, the queue of commands), because they outlive it: they
//! read it through an [`Ambient`] slot instead. A call [installs](Ambient::install) a reference to its state for as
//! long as the script runs; the guard it gets back empties the slot again, also when the call fails or unwinds. A handle
//! a script keeps on `f` or `a` is the same persistent table, so in a later call it sees that call's state; only a
//! function called while no call is in progress (the slot is empty) is a runtime error of the script.

use std::cell::Cell;
use std::ptr;

/// One slot for the state of a call. The type of the state is fixed by the module that owns the slot: it installs and
/// reads one type, and no other code reaches the slot.
pub(super) struct Ambient {
    /// The state installed by the call in progress, or null.
    slot: Cell<*const ()>,
    /// What the error of a function called outside a call says.
    idle: &'static str,
}

/// The call that installed a state: dropping it empties the slot, or restores the state of the call it interrupted. It
/// borrows the state for as long as it lives.
#[must_use = "dropping the guard at once ends the call it guards"]
pub(super) struct Installed<'a> {
    ambient: &'a Ambient,
    previous: *const (),
}

impl Ambient {
    /// An empty slot; `idle` is the error of a function called with no call in progress.
    pub(super) const fn new(idle: &'static str) -> Self {
        Self { slot: Cell::new(ptr::null()), idle }
    }

    /// Makes `state` the state the functions read until the guard is dropped.
    ///
    /// Every call of a slot passes the same type (lifetimes aside) here and to [`with`](Self::with).
    pub(super) fn install<'a, S>(&'a self, state: &'a S) -> Installed<'a> {
        let previous = self.slot.replace(ptr::from_ref(state).cast());
        Installed { ambient: self, previous }
    }

    /// Runs `body` on the installed state.
    ///
    /// # Errors
    /// No call is in progress, or `body` failed.
    pub(super) fn with<S, R>(&self, body: impl FnOnce(&S) -> mlua::Result<R>) -> mlua::Result<R> {
        let state = self.slot.get().cast::<S>();
        if state.is_null() {
            return Err(mlua::Error::runtime(self.idle));
        }
        // SAFETY: the slot is non-null only between `install` and the drop of its guard, and the guard borrows the
        // state for that whole time, so the pointee is alive and is not moved; it is read through a shared reference
        // only (the state keeps what changes in `Cell`s and `RefCell`s). The module that owns the slot installs and
        // reads one type (lifetimes aside), so the cast gives back the type that was erased. The VM is single
        // threaded (`mlua::Lua` is not `Send` here), so no other thread sees the slot, and a function runs inside the
        // call that installed the state, never after it.
        body(unsafe { &*state })
    }
}

impl Drop for Installed<'_> {
    fn drop(&mut self) {
        self.ambient.slot.set(self.previous);
    }
}
