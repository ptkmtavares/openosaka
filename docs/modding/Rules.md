# Rules

A mod with `api = 3` can change what the actor decides to do: the odds of a gate, which scripts a choice may pick and with
what weight, what a script queues, and which script replaces another. Rules are Luau text files in the `rules/` folder
of the mod.

```text
my-mod/
  mod.toml            api = 3
  rules/
    10-gates.luau
    20-choices.luau
```

The game runs the rule files of the built-in rules first, then the files of each applied mod in load order, and inside a
mod in the lexicographic order of the file names. Each file sees what the files before it left. Name the files with a
numeric prefix when the order matters.

## The three calls

A rule is a table with a `type` and a `name`; the pair identifies it. A file changes the rules with three calls:

```lua
-- Add rules. `after` or `before` places a new rule next to one of its own type; the default is the end.
data:extend {
  { type = "gate", name = "my_gate", chance = 0.25, layer = "original",
    source = "Draw below which my script runs." },
  { type = "choice_record", name = "fallback_my_script", stage = "fallback_awake",
    key = "my_script", weight = 20, after = "fallback_dance" },
}

-- Change fields of a rule. A field is replaced as a whole; `unset` removes fields.
data:modify { type = "choice_record", name = "fallback_dance", weight = 5 }
data:modify { type = "choice_record", name = "fallback_roll", unset = { "when" } }

-- Remove a rule.
data:remove { type = "choice_record", name = "fallback_box" }
```

Declaring a name that already exists, changing or removing one that does not, or naming a field a type does not have is
an error that names the file.

## Types a mod may use

| `type` | Fields | What it is |
|---|---|---|
| `gate` | `chance` or `chance_f64`, `layer`, `source` | A probability a draw is compared with. `chance` is read as a 32-bit float, `chance_f64` as a double; give exactly one, in `0` to `1`. A script reads it as `gates.<name>`. The game reads `supplier_guard`, which must exist. |
| `choice` | `source` | A weighted pick. The game reads `fallback`, `supplier_asleep` and `supplier_awake`; they must exist. |
| `choice_stage` | `choice`, `when`, `draw` | A stage of a choice. The first stage whose `when` returns true is used; every stage except the last needs a `when`, and the last has none. `draw = false` answers the first candidate without drawing. |
| `choice_record` | `stage`, `key`, `weight`, `when`, `layer` | A candidate of a stage, scanned in declaration order. `key` is the name of a script, or `""` for none. `weight` is a whole number from 1 to 32767, or a function of the facts. `when` makes the record a candidate only while it returns true. |
| `replace` | `group`, `from`, `to`, `when` | While `when` holds, the script `to` takes the place of `from`. The game applies the group `second_supplier`. |
| `script` | `run`, `effect` | What a script queues. `effect` is what picking it does to the actor: `eat`, `wakeup`, `sleep`, `roll`, `relax`, `change`, `grooming`, `teleporter`, `doorbell` or `other` (the default). |
| `command` | none | A command name a script may queue. |

Limits the game checks when the rules load:

- A choice has 1 to 8 stages and a stage 1 to 32 records. The fixed weights of a stage add up to at most 32767.
- Every stage keeps one record of the original layer with no `when` and a fixed weight, so a pick always has an answer.
- Names of gates, choices and replacements are lowercase identifiers of at most 48 bytes. Names of scripts and commands may
  have capitals.
- A gate and a choice must carry a `source`: free text that says where the value comes from.
- A record's `key` and a replacement's `from` and `to` must name scripts that exist.

Other types of rules (items, clothes, the shop, the ending and so on) are not open to mods: a file that declares, changes
or removes one is refused, and the message lists the types it may use.

## Layers

`layer = "original"` rules are played always. `layer = "openosaka"` rules are played only with `game.hidden_content` on.
A mod's rules apply with every preset, `original` included: installing the mod is the choice to change the game.

## Facts and the actor

A function of a stage, a record or a weight receives the facts `f`:

| Fact | Meaning |
|---|---|
| `f.hour`, `f.hunger`, `f.sleepiness`, `f.restlessness` | The hour of the game day and the three needs. |
| `f.sleeping`, `f.in_nightwear`, `f.context_flag`, `f.offers_suppressed`, `f.offline`, `f.chiyo_mimi_worn` | Booleans about the actor and the session. |
| `f.active(key)` | Whether the registry entry `key` is active (`kotatsu`, for example). |
| `f.repetition(key)`, `f.repeated(key, factor)` | `1` for a script that has not run since the actor last woke up, `0` for the latest one, and `0.1`, `0.05` or `0.02` for one that ran once, twice or more. `repeated` is that number times `factor`, truncated. |
| `f.latest_is(key)` | Whether the latest script was `key`. |
| `f.shop_offer()` | `"regular"`, `"ending"` or `nil`: the kind of offer the shop would make, drawn once per pick. |
| `f.draw(stream)` | A draw in `0` to `1`, taken once per pick for each stream name and then reused. |

A `script`'s `run` function receives the actor `a`:

| Member | Meaning |
|---|---|
| `a.sleeping`, `a.in_nightwear`, `a.kotatsu_active` | Booleans about the actor. |
| `a.layer(name)` | Whether the layer `"original"` or `"openosaka"` is played. |
| `a.emit(name, ...)`, `a.cue(name)` | Queue the command `name`, with parameters or without. |
| `a.walk(x, z, blend)`, `a.walk_drawn(blend)`, `a.walk_to(object, blend)`, `a.at_origin(command, object)` | Queue a walk or a command at a place. |
| `a.draw()`, `a.rand()`, `a.rolled(command, modulus, offset)` | Draw from the game's random stream. |

The built-in rules are written with the same calls: the Luau files under `crates/openosaka-rules/rules/` of the source tree
(`gates`, `choices`, `scripts_original`, `scripts_openosaka`, `commands`) are the reference for the commands a script
queues and for the shape of a choice.

## What a file can use

Rule files run in a sandbox. They see `math` (without `random`), `assert`, `error`, `type`, `tonumber`, `ipairs`,
`select` and `f32(x)`, which rounds to a 32-bit float. There is no `string`, `table`, `pairs`, `tostring` or `pcall`, and no
access to files, the clock or the network. All chance comes from `f.draw`, `a.draw`, `a.rand` and `a.rolled`, so the same
seed and the same rules give the same world. A rule function must not keep state in a variable of its file.

A file must be Luau text. Compiled bytecode is refused. A rule file is at most 256 KiB and a mod has at most 32 of them.
A call that loops without end is stopped by a budget of instructions and the file is reported as an error.

## How the game applies rules

`openosaka mod add` and `openosaka mod build` run the rule files with the built-in rules and the layers before the mod, and
refuse a mod whose rules do not load. The error names the file.

At start the game runs the rules again with every applied mod. A mod whose rules no longer load (another mod removed a
rule it changes, or changed it in a way it cannot follow) is left out, with the mods that require it, and the game prints
`mod <id> ignored: its rules do not load: ...`. The other mods keep playing.

`openosaka mod list` shows, for each mod, what its rule files add (`+`), change (`~`) and remove (`-`), and lists as a
conflict a rule that two mods change or remove. The last mod in the load order runs on what the other left.

A rule function that fails while the game runs, for example one that reads a gate a mod removed, stops the game with the
error of the rule, which names the file. Check what else reads a rule before you remove it.

A session recording stores a digest of the rule files that were applied, and a replay reports when its rules are not the
recording's.
