//! The rules of a session as a list of prototypes, and what two such lists differ in: the tools that show a mod author what
//! the files did.

use crate::declared::Declared;
use crate::ruleset::Ruleset;
use crate::stage::{DataStage, Operation, Touch};
use crate::vm::{ScriptError, Vm};
use mlua::{Table, Value};
use std::collections::BTreeMap;

/// How deep a table that a field holds is written out.
const DEPTH: usize = 4;

/// One prototype after the data stage: its type, its name, the file that declared it and its fields as text. A function
/// is written `<function>`: its body is not text the VM keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrototypeView {
    /// The type of the prototype.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// The file that declared it.
    pub origin: String,
    /// Its fields other than `type` and `name`, sorted by name.
    pub fields: BTreeMap<String, String>,
}

/// One difference between two lists of prototypes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    /// The prototype is only in the second list.
    Added(PrototypeView),
    /// The prototype is only in the first list.
    Removed(PrototypeView),
    /// A prototype of both lists differs in the fields given.
    Changed {
        /// The type of the prototype.
        kind: String,
        /// Its name.
        name: String,
        /// The fields whose text differs: `(field, before, after)`, with `None` for a field the side does not have.
        fields: Vec<(String, Option<String>, Option<String>)>,
        /// The fields a mod's `data:modify` set or removed whose text did not change because they hold functions, with the
        /// mod that did it.
        functions: Vec<(String, String)>,
    },
}

/// A Luau value as the dump writes it.
fn render(value: &Value, depth: usize) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => format!("{:?}", text.to_string_lossy()),
        Value::Function(_) => "<function>".to_owned(),
        Value::Table(table) if depth > 0 => render_table(table, depth - 1),
        Value::Table(_) => "{...}".to_owned(),
        other => format!("<{}>", other.type_name()),
    }
}

fn render_table(table: &Table, depth: usize) -> String {
    let mut named = BTreeMap::new();
    let mut listed = Vec::new();
    for pair in table.pairs::<Value, Value>().flatten() {
        match pair {
            (Value::String(key), value) => {
                named.insert(key.to_string_lossy().to_string(), render(&value, depth));
            }
            (_, value) => listed.push(render(&value, depth)),
        }
    }
    let mut parts = listed;
    parts.extend(named.into_iter().map(|(key, value)| format!("{key} = {value}")));
    format!("{{ {} }}", parts.join(", "))
}

impl Ruleset {
    /// The prototypes the data stage leaves, in order, with the file that declared each. It runs the files again in a
    /// VM of its own.
    pub fn prototypes(&self) -> Result<Vec<PrototypeView>, ScriptError> {
        let vm = Vm::new()?;
        Declared::install(&vm)?;
        let stage = DataStage::install(&vm)?;
        let prototypes = stage.run(&vm, &self.sources())?;
        let mut views = Vec::new();
        for prototype in prototypes.iter() {
            let mut fields = BTreeMap::new();
            for pair in prototype.table.pairs::<Value, Value>() {
                let (key, value) = pair.map_err(|e| ScriptError::lua("reading a prototype", e))?;
                let Value::String(key) = key else { continue };
                let key = key.to_string_lossy().to_string();
                if key != "type" && key != "name" {
                    fields.insert(key, render(&value, DEPTH));
                }
            }
            views.push(PrototypeView {
                kind: prototype.kind.clone(),
                name: prototype.name.clone(),
                origin: prototype.origin.to_string(),
                fields,
            });
        }
        Ok(views)
    }
}

/// What differs between `before` and `after`, with `touches` naming the mod behind a change of a function (the text of
/// two functions is the same, so the calls of the mods tell). Added and removed prototypes come in the order of their
/// list.
pub fn diff(before: &[PrototypeView], after: &[PrototypeView], touches: &[Touch]) -> Vec<Difference> {
    let find = |list: &[PrototypeView], kind: &str, name: &str| -> Option<usize> {
        list.iter().position(|view| view.kind == kind && view.name == name)
    };
    let mut differences = Vec::new();
    for view in before {
        if find(after, &view.kind, &view.name).is_none() {
            differences.push(Difference::Removed(view.clone()));
        }
    }
    for view in after {
        let Some(at) = find(before, &view.kind, &view.name) else {
            differences.push(Difference::Added(view.clone()));
            continue;
        };
        let old = &before[at];
        let mut fields = Vec::new();
        for key in old.fields.keys().chain(view.fields.keys().filter(|key| !old.fields.contains_key(*key))) {
            let (was, is) = (old.fields.get(key), view.fields.get(key));
            if was != is {
                fields.push((key.clone(), was.cloned(), is.cloned()));
            }
        }
        let mut functions = Vec::new();
        for touch in touches
            .iter()
            .filter(|touch| touch.operation == Operation::Modify && touch.kind == view.kind && touch.name == view.name)
        {
            for field in &touch.fields {
                let holds_function = view.fields.get(field).is_some_and(|text| text.contains("<function>"));
                if holds_function && !functions.iter().any(|(known, _)| known == field) {
                    functions.push((field.clone(), touch.owner.clone()));
                }
            }
        }
        if !fields.is_empty() || !functions.is_empty() {
            differences.push(Difference::Changed {
                kind: view.kind.clone(),
                name: view.name.clone(),
                fields,
                functions,
            });
        }
    }
    differences
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(kind: &str, name: &str, fields: &[(&str, &str)]) -> PrototypeView {
        PrototypeView {
            kind: kind.to_owned(),
            name: name.to_owned(),
            origin: "a.luau".to_owned(),
            fields: fields.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
        }
    }

    #[test]
    fn the_diff_lists_added_removed_and_changed_prototypes() {
        let before = [view("gate", "kept", &[("chance", "0.2")]), view("gate", "gone", &[]), view("gate", "same", &[])];
        let after = [view("gate", "kept", &[("chance", "0.9")]), view("gate", "same", &[]), view("gate", "new", &[])];
        let differences = diff(&before, &after, &[]);
        assert_eq!(differences.len(), 3);
        assert!(matches!(&differences[0], Difference::Removed(removed) if removed.name == "gone"));
        assert!(matches!(&differences[1], Difference::Changed { name, fields, .. }
            if name == "kept" && *fields == [("chance".to_owned(), Some("0.2".to_owned()), Some("0.9".to_owned()))]));
        assert!(matches!(&differences[2], Difference::Added(added) if added.name == "new"));
    }

    #[test]
    fn a_function_replaced_by_a_mod_is_a_change_the_touches_name() {
        let before = [view("choice_record", "r", &[("when", "<function>")])];
        let touches = [Touch {
            owner: "tuner".to_owned(),
            operation: Operation::Modify,
            kind: "choice_record".to_owned(),
            name: "r".to_owned(),
            fields: vec!["when".to_owned(), "weight".to_owned()],
            file: "tuner/r.luau".to_owned(),
            removed_face_slot: None,
        }];
        let differences = diff(&before, &before.clone(), &touches);
        assert_eq!(
            differences,
            [Difference::Changed {
                kind: "choice_record".to_owned(),
                name: "r".to_owned(),
                fields: Vec::new(),
                functions: vec![("when".to_owned(), "tuner".to_owned())],
            }]
        );
    }
}
