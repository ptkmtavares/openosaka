//! Text arguments of the functions of the API tables, read off the Lua stack without a heap allocation.
//!
//! Turning a Lua string into a Rust value costs an allocation in `mlua`: an owned `String` copies it, and a
//! `BorrowedStr` or a `String` handle takes a reference to the value that allocates its counter. The words a script
//! passes (a command, an action object, a blend, a stream) are short, so a [`Word`] copies the bytes from the stack into
//! an inline buffer, and a longer one, as a mod's `<mod>:<slug>` can be, falls back to an owned `String`.

use mlua::state::RawLua;
use mlua::{FromLua, Lua, Value, ffi};
use openosaka_rules::declared::MAX_NAME;
use std::ffi::c_int;
use std::slice;

/// Bytes a [`Word`] keeps inline: the longest unqualified name the data stage accepts, so every name of the game's fits.
pub(super) const INLINE_BYTES: usize = MAX_NAME;
const _: () = assert!(INLINE_BYTES <= u8::MAX as usize, "the length of an inline word is a `u8`");

/// The text of a string argument, owned by the call.
pub(super) enum Word {
    /// A word of up to [`INLINE_BYTES`] bytes.
    Inline { bytes: [u8; INLINE_BYTES], len: u8 },
    /// Anything longer, or text that did not come off the stack as a string.
    Owned(String),
}

impl Word {
    /// The text.
    pub(super) fn as_str(&self) -> &str {
        match self {
            // `Inline` is built only from a `&str` that fits, in `from_text`.
            Self::Inline { bytes, len } => {
                bytes.get(..usize::from(*len)).and_then(|text| std::str::from_utf8(text).ok()).unwrap_or_default()
            }
            Self::Owned(text) => text,
        }
    }

    /// `text` kept inline when it fits.
    pub(super) fn from_text(text: &str) -> Option<Self> {
        let mut bytes = [0; INLINE_BYTES];
        bytes.get_mut(..text.len())?.copy_from_slice(text.as_bytes());
        // The length is at most `INLINE_BYTES`, which fits a `u8`.
        Some(Self::Inline { bytes, len: text.len() as u8 })
    }
}

impl std::ops::Deref for Word {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

/// The text of the Lua string at stack index `idx`, or `None` when the value is not a string or not UTF-8. The text
/// lives in the Lua string, so the caller copies it before it changes the stack.
///
/// # Safety
/// `idx` is a valid index of the stack of `lua`.
pub(super) unsafe fn text_at(lua: &RawLua, idx: c_int) -> Option<&str> {
    let state = lua.state();
    // SAFETY: `state` is the live state of `lua` and `idx` is valid (the caller's contract).
    if unsafe { ffi::lua_type(state, idx) } != ffi::LUA_TSTRING {
        return None;
    }
    let mut len = 0;
    // SAFETY: the value at `idx` is a string (checked above), so `lua_tolstring` answers its bytes and their length.
    let data = unsafe { ffi::lua_tolstring(state, idx, &mut len) };
    // SAFETY: `data` points at `len` initialized bytes owned by the string, which stays on the stack, and so is neither
    // moved nor collected, while the slice is used (the caller copies it at once).
    let bytes = unsafe { slice::from_raw_parts(data.cast::<u8>(), len) };
    std::str::from_utf8(bytes).ok()
}

impl FromLua for Word {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        String::from_lua(value, lua).map(Self::Owned)
    }

    unsafe fn from_stack(idx: c_int, lua: &RawLua) -> mlua::Result<Self> {
        // SAFETY: `idx` is a valid index of the stack (the contract of `from_stack`).
        if let Some(word) = unsafe { text_at(lua, idx) }.and_then(Self::from_text) {
            return Ok(word);
        }
        // SAFETY: as above. Long text, a number a script passed as a word and what is no text at all take the path of a
        // `String`, which also gives its errors.
        unsafe { String::from_stack(idx, lua) }.map(Self::Owned)
    }
}
