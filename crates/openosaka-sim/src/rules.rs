//! The rules a world plays with: gates, choices, replacements and scripts, written in Luau.
//!
//! The built-in rules are the Luau files of `rules/`, run in order by the data stage of one VM (see [`crate::script`]);
//! a rule says which layer it belongs to, and [`crate::layer::Layers`] says which are played. There is no Rust table
//! behind them: a file that fails to load is an error, not a fall back.

use crate::action::Name;
use crate::script::{ChoiceDef, Declared, ReplaceDef, ScriptDef, ScriptError, Vm};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The name of the choice an actor with nothing queued picks its next script from.
pub const FALLBACK: &str = "fallback";
/// The name of the choice a sleeping actor's timed script comes from.
pub const SUPPLIER_ASLEEP: &str = "supplier_asleep";
/// The name of the choice an awake actor's timed script comes from.
pub const SUPPLIER_AWAKE: &str = "supplier_awake";
/// The name of the replacements applied to the timed script chosen.
pub const SECOND_SUPPLIER: &str = "second_supplier";
/// The name of the gate the first supplier compares its first draw with while a command is queued.
pub const SUPPLIER_GUARD: &str = "supplier_guard";
/// The choices the simulation always reads.
const REQUIRED_CHOICES: [&str; 3] = [FALLBACK, SUPPLIER_ASLEEP, SUPPLIER_AWAKE];

/// The files of the built-in rules, in the order the data stage runs them.
const BUILTIN: [(&str, &str); 4] = [
    ("gates.luau", include_str!("../rules/gates.luau")),
    ("choices.luau", include_str!("../rules/choices.luau")),
    ("scripts_original.luau", include_str!("../rules/scripts_original.luau")),
    ("scripts_openosaka.luau", include_str!("../rules/scripts_openosaka.luau")),
];

/// The rules of a world. Not `Sync`: the VM stays on the thread that built it.
#[derive(Debug)]
pub struct Rules {
    vm: Vm,
    declared: Declared,
    /// The command names scripts have queued, shared: queueing a name twice clones a reference count.
    names: RefCell<HashMap<String, Arc<str>>>,
    script_index: HashMap<Arc<str>, usize>,
    supplier_guard: f64,
}

impl Rules {
    /// The built-in rules.
    pub fn load_builtin() -> Result<Self, ScriptError> {
        Self::load(&BUILTIN)
    }

    /// The rules the data stage declares by running `files` in order, which must hold the choices and the gate the
    /// simulation always reads.
    pub fn load(files: &[(&str, &str)]) -> Result<Self, ScriptError> {
        let vm = Vm::new()?;
        let declared = Rc::new(RefCell::new(Declared::default()));
        let stage = crate::script::install_data_stage(&vm, &declared)?;
        for (name, source) in files {
            vm.run_file(name, source)?;
        }
        crate::script::finish_data_stage(&vm, &stage)?;
        // The VM keeps the `extend` function, and with it a handle on the declarations: take them out.
        let declared = std::mem::take(&mut *declared.borrow_mut());
        for name in REQUIRED_CHOICES {
            if !declared.choices.contains_key(name) {
                return Err(ScriptError::invalid(format!("the choice `{name}` is missing")));
            }
        }
        let Some(guard) = declared.gates.get(SUPPLIER_GUARD) else {
            return Err(ScriptError::invalid(format!("the gate `{SUPPLIER_GUARD}` is missing")));
        };
        let supplier_guard = guard.bound;
        let script_index: HashMap<Arc<str>, usize> =
            declared.scripts.iter().enumerate().map(|(index, script)| (Arc::clone(&script.name), index)).collect();
        declared.check_keys(|key| key.is_empty() || script_index.contains_key(key))?;
        Ok(Self { vm, declared, names: RefCell::new(HashMap::new()), script_index, supplier_guard })
    }

    pub(crate) fn vm(&self) -> &Vm {
        &self.vm
    }

    /// The bound of the gate `name`, as a draw is compared with it.
    pub fn gate(&self, name: &str) -> Option<f64> {
        self.declared.gates.get(name).map(|gate| gate.bound)
    }

    /// The name of every gate.
    pub fn gates(&self) -> impl Iterator<Item = &str> {
        self.declared.gates.keys().map(String::as_str)
    }

    /// The choice `name`.
    pub fn choice(&self, name: &str) -> Option<&ChoiceDef> {
        self.declared.choices.get(name)
    }

    #[expect(clippy::expect_used, reason = "`Rules::load` refuses rules without the choices it reads")]
    fn required(&self, name: &str) -> &ChoiceDef {
        self.choice(name).expect("`Rules::load` checked the required choices")
    }

    /// The choice an actor with nothing queued picks its next script from.
    pub fn fallback(&self) -> &ChoiceDef {
        self.required(FALLBACK)
    }

    /// The choice of a sleeping actor's timed script.
    pub fn supplier_asleep(&self) -> &ChoiceDef {
        self.required(SUPPLIER_ASLEEP)
    }

    /// The choice of an awake actor's timed script.
    pub fn supplier_awake(&self) -> &ChoiceDef {
        self.required(SUPPLIER_AWAKE)
    }

    /// The replacements applied to the timed script chosen; none when the rules state none.
    pub fn second_supplier(&self) -> &[ReplaceDef] {
        self.declared.replaces.get(SECOND_SUPPLIER).map_or(&[], Vec::as_slice)
    }

    /// The bound the first supplier's first draw is compared with while a command is queued.
    pub fn supplier_guard(&self) -> f64 {
        self.supplier_guard
    }

    pub(crate) fn script(&self, key: &str) -> Option<&ScriptDef> {
        self.script_index.get(key).map(|&index| &self.declared.scripts[index])
    }

    /// The key of the script named `name`, as the rules spell it.
    pub fn script_key(&self, name: &str) -> Option<Arc<str>> {
        self.script(name).map(|script| Arc::clone(&script.name))
    }

    /// How many keys have a script: the most distinct keys a history can count.
    pub fn script_count(&self) -> usize {
        self.declared.scripts.len()
    }

    /// The command name `text`, shared with every earlier use of it.
    pub(crate) fn name(&self, text: &str) -> Name {
        let mut names = self.names.borrow_mut();
        if let Some(shared) = names.get(text) {
            return Name::shared(Arc::clone(shared));
        }
        let shared: Arc<str> = Arc::from(text);
        names.insert(text.to_owned(), Arc::clone(&shared));
        Name::shared(shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A gate nobody reads is dead data, and a gate nobody declared fails on its first read: the rules and the Luau they
    /// carry must agree on both.
    #[test]
    fn the_built_in_rules_declare_exactly_the_gates_they_read() {
        let rules = Rules::load_builtin().expect("the built-in rules load");
        let declared: BTreeSet<&str> = rules.gates().collect();
        let mut read: BTreeSet<&str> = BTreeSet::from([SUPPLIER_GUARD]);
        for (_, source) in &BUILTIN[1..] {
            for (at, _) in source.match_indices("gates.") {
                let name = &source[at + "gates.".len()..];
                let end = name
                    .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
                    .unwrap_or(name.len());
                read.insert(&name[..end]);
            }
        }
        assert_eq!(declared, read);
    }
}
