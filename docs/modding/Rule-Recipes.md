# Rule recipes

Use Luau to change a decision, take one option out of a draw, or add a script. Work in the source folder and let the game apply the mod instead of editing the built-in rules. Use the isolated settings from [Asset recipes](Asset-Recipes.md#use-a-test-mods-directory).

## Find the rule you want to change

Run these commands with the mod stack you intend to change. Use an empty mods directory to see the built-in rules alone.

```sh
openosaka debug rules dump --config recipe-settings.toml --set paths.mods=./recipe-mods > applied-rules.jsonl
openosaka debug rules types > rules.d.luau
```

Search the dump by `type` and `name`: for example, `choice_record` and `fallback_dance`. The dump shows the fields in use and which file declared the record. Functions print as `<function>`; inspect the declaring file or the [Rules reference](Rules-Reference.md) for the callback arguments. Keep the dump and the Luau editor definitions outside the mod folder.

The decision, script, command and clip use different names. In this example the record `fallback_dance` points to the script `dance`. To change the odds, edit the record. To change what happens after the draw, change the script or point the record at a different one. To change the motion a clip plays, start with [Animation and faces](Asset-Recipes.md#animate-a-joint-and-register-an-action).

## Lower the weight of an existing choice

Create a starter with its editable rule file:

```sh
openosaka mod init --config recipe-settings.toml --set paths.mods=./recipe-mods evening-routine ./evening-routine --template rules
```

Set the contents of `evening-routine/rules/10-fewer-dances.luau` to:

```lua
data:modify { type = "choice_record", name = "fallback_dance", weight = 25 }
```

Change just the field you need; the other fields remain as they were. A weight is relative to other eligible records in the stage. It does not directly set the chance per minute or the percentage of all actions.

## Remove one option without deleting its script

Add `evening-routine/rules/20-no-box-choice.luau`:

```lua
data:remove { type = "choice_record", name = "fallback_box" }
```

This removes the box option from that fallback draw. It leaves the script and its other callers alone. To remove a script, action or named resource instead, inspect its consumers first. Update or remove references before deleting it. Some entries are required by the game and cannot be removed; the build reports the rule involved. To undo your own edit or removal, delete that instruction from your mod source and update the installed copy.

## Give Osaka a branch of her own

Add `evening-routine/rules/30-evening-pause.luau`:

```lua
data:extend {
  { type = "script", name = "evening-routine:pause", run = function(a)
    a.emit("stand", "1500t")
  end },
  { type = "choice_record", name = "evening-routine:fallback_pause", stage = "fallback_awake",
    key = "evening-routine:pause", weight = 20, after = "fallback_dance",
    when = function(f) return f.hour >= 18 and not f.latest_is("evening-routine:pause") end },
}
```

The script queues a stand for 1500 milliseconds. The choice record makes that script eligible in the awake fallback at or after 18:00, unless it was the latest script selected. It still competes with the other eligible records. Keep an eligible fallback for times when the condition fails.

To use your own clip here, [register it as an action](Rules.md#actions-faces-and-audio-events) in the same mod and substitute its qualified action name in `a.emit`.

To swap an existing script rather than add a competing option, declare a [`replace`](Rules-Reference.md#replace) in the group `second_supplier`. It applies only to the script the timed choice (`supplier_awake` or `supplier_asleep`) picked, not to the same script picked by the `fallback` choice. For one `from`, the first replacement in declaration order whose `when` holds wins, so the built-in replacements of `eat` and `sleep` come before yours. To change what a script does wherever it is picked, `data:modify` its `run`.

## Prove the mod applied

```sh
openosaka mod build --config recipe-settings.toml --set paths.mods=./recipe-mods --check ./evening-routine --pack ./evening-routine.zip
openosaka mod add --config recipe-settings.toml --set paths.mods=./recipe-mods ./evening-routine.zip
openosaka debug rules diff --config recipe-settings.toml --set paths.mods=./recipe-mods
```

Look for a changed weight on `fallback_dance`, a removed `fallback_box`, and the added script and record. If the mod was already installed, use `mod update` instead of `mod add`. If the diff is empty, check the settings, load order and freshness with `mod list`.

A diff proves the declarations are active. To test a conditional behavior, trigger it in a seeded session and compare a case that meets the condition with one that does not. Hold the other inputs constant. With a debug-enabled build, `openosaka debug` lists recipes for setting time, tracing and capturing the game. A forced action proves the clip plays; it does not prove the chooser reaches the script.

The tools of `openosaka debug run` and `openosaka debug mcp` can run your script without waiting for the draw. `force_script` takes a script's key and runs it as a drawn one runs, with its walks, its effect on Osaka and its random draws:

```json
{"tool": "world_start", "args": {"seed": 7}}
{"tool": "force_script", "args": {"script": "evening-routine:pause"}}
{"tool": "world_step", "args": {"passes": 60}}
```

It does not evaluate the choice, so it says nothing about the record's condition or weight.

To find out why your record was not picked, ask `explain_choices`. It lists every stage of each choice and every record with the mods that declared or changed it, its verdict and, for a candidate, its weight and share of the draw:

```json
{"tool": "explain_choices", "args": {"choice": "supplier_awake"}}
```

A verdict is `candidate`, `when_false` (the condition returned false), `other_layer`, `other_key` (a replacement of another key than the one picked), or `not_reached`. A stage that is not `used` explains a record that never takes part. The answer uses the facts as they are now and leaves the game's random draws alone. To see the picks the game really makes over time, record them in a trace and filter for your mod:

```sh
openosaka debug trace --config recipe-settings.toml --set paths.mods=./recipe-mods --seed 7 --updates 3600 --with choices --out picks.jsonl
```

`world_state` shows what the rules read at that moment under `facts`, next to the script picked last (`script`) and the face Osaka shows (`face`), so a test can `expect` them without looking at a picture. `set_actor` takes `position` (`[x, z]`) and `heading` (radians) to put her where the behavior starts.

For other rule families, see [Items, clothes, the shop and the ending](Rules.md#items-clothes-the-shop-and-the-ending), [Models, cards and images](Rules.md#models-cards-and-images), and [Sound, lighting and the clock](Rules.md#sound-lighting-and-the-clock). For declarations that pass the build but fail in play, see [Troubleshooting](Troubleshooting.md).
