//! Strict readers of the fields of a prototype.
//!
//! A field has the type the schema gives or the load fails. Luau's own conversions (a string read as a number, any value
//! read as a boolean, a list that stops at its first hole) would let a typo change the rules without a word, and a field
//! the schema does not know is a typo.

use crate::vm::ScriptError;
use mlua::{Function, Table, Value};

fn invalid(what: &str, message: impl std::fmt::Display) -> ScriptError {
    ScriptError::invalid(format!("{what}: {message}"))
}

fn raw(table: &Table, field: &str, what: &str) -> Result<Value, ScriptError> {
    table.get(field).map_err(|e| ScriptError::lua(what, e))
}

fn wrong(what: &str, field: &str, expected: &str, found: &Value) -> ScriptError {
    invalid(what, format_args!("`{field}` is a {}, not {expected}", found.type_name()))
}

/// Fails on a field of `table` that is not in `allowed`.
pub fn only_fields(table: &Table, allowed: &[&str], what: &str) -> Result<(), ScriptError> {
    for pair in table.pairs::<Value, Value>() {
        let (key, _) = pair.map_err(|e| ScriptError::lua(what, e))?;
        let known =
            matches!(&key, Value::String(name) if allowed.iter().any(|field| name.to_str().is_ok_and(|n| n == *field)));
        if !known {
            let shown = match &key {
                Value::String(name) => format!("`{}`", name.to_string_lossy()),
                other => format!("a {} key", other.type_name()),
            };
            return Err(invalid(
                what,
                format_args!("{shown} is not a field here; the fields are {}", allowed.join(", ")),
            ));
        }
    }
    Ok(())
}

/// A text field, or `None` when it is absent.
pub fn text(table: &Table, field: &str, what: &str) -> Result<Option<String>, ScriptError> {
    match raw(table, field, what)? {
        Value::Nil => Ok(None),
        Value::String(text) => text
            .to_str()
            .map(|text| Some(text.to_owned()))
            .map_err(|_| invalid(what, format_args!("`{field}` is not valid UTF-8"))),
        other => Err(wrong(what, field, "a string", &other)),
    }
}

/// A text field that must be present.
pub fn required_text(table: &Table, field: &str, what: &str) -> Result<String, ScriptError> {
    text(table, field, what)?.ok_or_else(|| invalid(what, format_args!("`{field}` is missing")))
}

/// A boolean field (only `true` and `false`), or `None` when it is absent.
pub fn flag(table: &Table, field: &str, what: &str) -> Result<Option<bool>, ScriptError> {
    match raw(table, field, what)? {
        Value::Nil => Ok(None),
        Value::Boolean(flag) => Ok(Some(flag)),
        other => Err(wrong(what, field, "a boolean", &other)),
    }
}

/// A boolean field that must be present.
pub(crate) fn required_flag(table: &Table, field: &str, what: &str) -> Result<bool, ScriptError> {
    flag(table, field, what)?.ok_or_else(|| invalid(what, format_args!("`{field}` is missing")))
}

fn finite(value: &Value, field: &str, what: &str) -> Result<f64, ScriptError> {
    match value {
        Value::Integer(number) => Ok(*number as f64),
        Value::Number(number) if number.is_finite() => Ok(*number),
        Value::Number(_) => Err(invalid(what, format_args!("`{field}` is not finite"))),
        other => Err(wrong(what, field, "a number", other)),
    }
}

/// A number field (a string is not one), or `None` when it is absent.
pub fn number(table: &Table, field: &str, what: &str) -> Result<Option<f64>, ScriptError> {
    match raw(table, field, what)? {
        Value::Nil => Ok(None),
        value => finite(&value, field, what).map(Some),
    }
}

/// A number field that must be present.
pub(crate) fn required_number(table: &Table, field: &str, what: &str) -> Result<f64, ScriptError> {
    number(table, field, what)?.ok_or_else(|| invalid(what, format_args!("`{field}` is missing")))
}

/// A whole number from 0 to `max`, or `None` when the field is absent.
pub(crate) fn whole(table: &Table, field: &str, max: u32, what: &str) -> Result<Option<u32>, ScriptError> {
    let Some(number) = number(table, field, what)? else { return Ok(None) };
    if number.fract() != 0.0 || number < 0.0 || number > f64::from(max) {
        return Err(invalid(what, format_args!("`{field}` is {number}, a whole number from 0 to {max} is expected")));
    }
    Ok(Some(number as u32))
}

/// A whole number from 0 to `max`.
pub(crate) fn required_whole(table: &Table, field: &str, max: u32, what: &str) -> Result<u32, ScriptError> {
    whole(table, field, max, what)?.ok_or_else(|| invalid(what, format_args!("`{field}` is missing")))
}

/// A function field, or `None` when it is absent.
pub fn function(table: &Table, field: &str, what: &str) -> Result<Option<Function>, ScriptError> {
    match raw(table, field, what)? {
        Value::Nil => Ok(None),
        Value::Function(function) => Ok(Some(function)),
        other => Err(wrong(what, field, "a function", &other)),
    }
}

/// A table field, or `None` when it is absent.
pub fn table(table: &Table, field: &str, what: &str) -> Result<Option<Table>, ScriptError> {
    match raw(table, field, what)? {
        Value::Nil => Ok(None),
        Value::Table(found) => Ok(Some(found)),
        other => Err(wrong(what, field, "a table", &other)),
    }
}

/// A table field that must be present.
pub fn required_table(table_: &Table, field: &str, what: &str) -> Result<Table, ScriptError> {
    table(table_, field, what)?.ok_or_else(|| invalid(what, format_args!("`{field}` is missing")))
}

/// The tables of a list, in order. The list has no hole, no field and no entry that is not a table.
pub fn tables(list: &Table, what: &str) -> Result<Vec<Table>, ScriptError> {
    let mut found = Vec::new();
    for value in list.sequence_values::<Value>() {
        match value.map_err(|e| ScriptError::lua(what, e))? {
            Value::Table(entry) => found.push(entry),
            other => {
                return Err(invalid(
                    what,
                    format_args!("the entry {} is a {}, not a table", found.len() + 1, other.type_name()),
                ));
            }
        }
    }
    if list.pairs::<Value, Value>().count() != found.len() {
        return Err(invalid(what, "the list has a hole or a field that is not a position"));
    }
    Ok(found)
}

/// The two texts of a `{ first, second }` pair.
pub(crate) fn text_pair(pair: &Table, what: &str) -> Result<(String, String), ScriptError> {
    let mut texts = Vec::with_capacity(2);
    for value in pair.sequence_values::<Value>() {
        match value.map_err(|e| ScriptError::lua(what, e))? {
            Value::String(text) => texts.push(
                text.to_str().map_err(|_| invalid(what, "a pair holds text that is not valid UTF-8"))?.to_owned(),
            ),
            other => return Err(invalid(what, format_args!("a pair holds a {}, not a string", other.type_name()))),
        }
    }
    if texts.len() != 2 || pair.pairs::<Value, Value>().count() != 2 {
        return Err(invalid(what, "a pair is exactly two strings"));
    }
    let second = texts.pop().unwrap_or_default();
    let first = texts.pop().unwrap_or_default();
    Ok((first, second))
}

/// A list of exactly `N` numbers, as binary32, in the field `field` of `table`.
pub(crate) fn required_floats<const N: usize>(table: &Table, field: &str, what: &str) -> Result<[f32; N], ScriptError> {
    float_list(&required_table(table, field, what)?, field, what)
}

/// The `N` numbers of `list`, as binary32; `field` names it in an error.
pub(crate) fn float_list<const N: usize>(list: &Table, field: &str, what: &str) -> Result<[f32; N], ScriptError> {
    let mut numbers = Vec::with_capacity(N);
    for value in list.sequence_values::<Value>() {
        let value = value.map_err(|e| ScriptError::lua(what, e))?;
        numbers.push(finite(&value, field, what)? as f32);
    }
    if numbers.len() != N || list.pairs::<Value, Value>().count() != N {
        return Err(invalid(what, format_args!("`{field}` is a list of exactly {N} numbers")));
    }
    let mut out = [0.0; N];
    out.copy_from_slice(&numbers);
    Ok(out)
}

/// A list of texts that must be present: no hole, no field that is not a position, only strings.
pub(crate) fn required_strings(table: &Table, field: &str, what: &str) -> Result<Vec<String>, ScriptError> {
    let list = required_table(table, field, what)?;
    let mut found = Vec::new();
    for value in list.sequence_values::<Value>() {
        match value.map_err(|e| ScriptError::lua(what, e))? {
            Value::String(text) => found.push(
                text.to_str()
                    .map_err(|_| invalid(what, format_args!("`{field}` holds text that is not valid UTF-8")))?
                    .to_owned(),
            ),
            other => {
                return Err(invalid(what, format_args!("`{field}` holds a {}, not a string", other.type_name())));
            }
        }
    }
    if list.pairs::<Value, Value>().count() != found.len() {
        return Err(invalid(what, format_args!("`{field}` has a hole or a field that is not a position")));
    }
    Ok(found)
}
