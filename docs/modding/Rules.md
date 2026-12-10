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

The [Rules reference](Rules-Reference.md) lists the types a mod may use (`gate`, `choice`, `choice_stage`, `choice_record`,
`replace`, `script` and `command`) with each of their fields. The game checks these limits when the rules load:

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

A function of a stage, a record or a weight receives the facts `f`: the hour, the three needs, flags about the actor and
the session, and functions that read the history and draw numbers. A `script`'s `run` function receives the actor `a`,
which queues commands and draws from the game's random stream. [Rules reference](Rules-Reference.md) lists every member.

The built-in rules are written with the same calls: the Luau files under `crates/openosaka-rules/rules/` of the source tree
(`gates`, `choices`, `scripts_original`, `scripts_openosaka`, `commands`) are examples for the commands a script queues and
for the shape of a choice.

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

A rule function that fails while the game runs, for example one that reads a gate a mod removed, does not stop the game. The
game starts again without the mod whose rule file the error names, prints `mod <id> ignored: its rules failed while
playing: ...` and keeps the other mods. A failure that names no mod's file is a failure of the built-in rules and ends the
run with the error. Check what else reads a rule before you remove it: the mod that removes it is not the one that fails.

A session recording stores a digest of the rule files that were applied, and a replay reports when its rules are not the
recording's.

## Writing and checking rules

`openosaka mod init my-mod my-mod --template rules` creates a project with `api = 3` and a rule file that changes one
weight. The commands that help while you write:

- `openosaka mod build --check my-mod` loads the rule files against the built-in rules and the mods before it in the load
  order, and reports the first error with its file. `--pack out.zip` also writes the archive.
- `openosaka debug rules types > rules.d.luau` writes definitions of the globals and of every type for a Luau language
  server, so an editor completes fields and checks them. Put the file next to the project, outside `rules/`.
- `openosaka debug rules diff` lists what the applied mods' rule files add (`+`), remove (`-`) and change (`~`) against the
  built-in rules, with the old and new value of each field. A field that holds a function shows the mod that set it.
- `openosaka debug rules dump` prints every rule the session plays as one JSON object per line, with the file that
  declared it. A function is written `<function>`.
- `openosaka debug rules reference` prints the [Rules reference](Rules-Reference.md) page.
