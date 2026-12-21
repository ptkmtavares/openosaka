# Actor behavior

Read [`Rules.md`](../../../docs/modding/Rules.md) and [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md). Find the actual built-in gate, choice, stage, record, script and command in [the Luau sources](../../../crates/openosaka-rules/rules/).
Put mod Luau files under `rules/`; use file names that preserve any required declaration order. A mod's files share globals of their own: they read the built-in functions, `go_out` and `come_back` among them, and cannot replace them for the game.

- For odds or eligibility, change `gate`, `choice`, `choice_stage` or `choice_record`. Use the existing stage when adding a peer behavior. Compare weights within the same stage and condition set; a weight is not an unconditional percentage. Preserve each stage's unconditional fallback and the intended declaration order.
- For behavior, attach a `script` to its chooser or use `replace` to swap the script the timed choice (`supplier_awake`, `supplier_asleep`) picked; it does not reach `fallback` picks. Distinguish a `command` from an action and a clip; registering one does not create the others. A mod script that queues a name that is neither an action nor a command fails. Use [Animation and faces](animation-faces.md) for a new playable clip.
- Use `data:extend`, `data:modify` or `data:remove` against the prototype's `type` and `name`. Check every consumer before removal. Read the sandbox and the `f`/`a` functions in the reference; use their RNG and keep rule functions free of retained file state.
- Check the active layer and preset. A mod can change what plays under the `original` preset when installed; that is separate from modifying the unmodded original layer in the engine.

A function that fails while the game runs leaves its mod out, and the error names the file and line. A misspelled member of `f` or `a` and a key that names no item or script are such failures; literal keys fail the build. Verify the applied rule diff, force the action to prove it is executable, then trace an autonomous selection with the intended conditions. For eligibility, exercise both a passing and a failing case.
