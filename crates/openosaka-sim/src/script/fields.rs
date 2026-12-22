//! Number and boolean fields of an API table, overwritten once per call without touching the allocator.
//!
//! `Table::set` runs the write in a protected call, which creates a closure in the VM each time; that is garbage the
//! collector has to free, and it asks the allocator for a new page now and then. A field that already holds a number or
//! a boolean is overwritten in place by `lua_rawsetfield`, which creates nothing and cannot fail, so [`populate`] gives
//! the table its fields once and [`overwrite`] refreshes them for every call.

use mlua::{IntoLua, Lua, Table, Value, ffi};
use std::ffi::{CStr, c_int};

/// The value of a field a rule reads: the kinds that take no memory in the VM to store.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    /// A number.
    Number(f64),
    /// A boolean.
    Boolean(bool),
}

impl Scalar {
    /// The type tag of the Lua value that stores this scalar.
    const fn lua_type(self) -> c_int {
        match self {
            Self::Number(_) => ffi::LUA_TNUMBER,
            Self::Boolean(_) => ffi::LUA_TBOOLEAN,
        }
    }
}

/// Makes reading a member `table` does not hold an error that names it, as reading a gate nobody declared is one: a
/// misspelled fact would otherwise be `nil`, which a condition takes as false.
pub(super) fn refuse_unknown_members(lua: &Lua, table: &Table, name: &'static str) -> mlua::Result<()> {
    let unknown = lua.create_function(move |_, (_, member): (Value, Value)| -> mlua::Result<()> {
        let member = match &member {
            Value::String(member) => member.to_string_lossy(),
            other => other.type_name().to_owned(),
        };
        Err(mlua::Error::runtime(format!("`{name}` has no member `{member}`")))
    })?;
    let metatable = lua.create_table()?;
    metatable.set("__index", unknown)?;
    table.set_metatable(Some(metatable))
}

/// Gives `table` every one of `fields`, so that [`overwrite`] has a place for each.
pub(super) fn populate(table: &Table, fields: &[(&CStr, Scalar)]) -> mlua::Result<()> {
    for &(name, value) in fields {
        let name = name.to_str().map_err(mlua::Error::external)?;
        match value {
            Scalar::Number(number) => table.set(name, number)?,
            Scalar::Boolean(boolean) => table.set(name, boolean)?,
        }
    }
    Ok(())
}

/// Overwrites the fields of `table` that [`populate`] gave it, leaving it read-only. A field the table does not hold, or
/// holds as another kind, is an error and nothing after it is written.
pub(super) fn overwrite(lua: &Lua, table: &Table, fields: &[(&CStr, Scalar)]) -> mlua::Result<()> {
    table.set_readonly(false);
    let written = lua.exec_raw_lua(|raw| {
        let state = raw.state();
        // SAFETY: `state` is the live state of `lua` and the stack gets two slots (the table, then one value) after the
        // check. The table is a table of this VM and is not read-only now, so `lua_rawsetfield` raises no error for it.
        // It sets a field only after `lua_rawgetfield` found one of the same kind there, so it overwrites a value in
        // place: it never creates a key, resizes the table or allocates, and so cannot run out of memory either (an
        // error here would unwind through Rust frames). The values pushed are popped before the function returns.
        unsafe {
            if ffi::lua_checkstack(state, 2) == 0 {
                return Err(mlua::Error::runtime("the Lua stack has no room to write the fields"));
            }
            IntoLua::push_into_stack(table, raw)?;
            let mut written = Ok(());
            for &(name, value) in fields {
                let found = ffi::lua_rawgetfield(state, -1, name.as_ptr());
                ffi::lua_settop(state, -2);
                if found != value.lua_type() {
                    written = Err(mlua::Error::runtime(format!("the table has no {name:?} of the kind to write")));
                    break;
                }
                match value {
                    Scalar::Number(number) => ffi::lua_pushnumber(state, number),
                    Scalar::Boolean(boolean) => ffi::lua_pushboolean(state, c_int::from(boolean)),
                }
                ffi::lua_rawsetfield(state, -2, name.as_ptr());
            }
            ffi::lua_settop(state, -2);
            written
        }
    });
    table.set_readonly(true);
    written
}
