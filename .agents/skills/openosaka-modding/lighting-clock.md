# Lighting and clock

Read [Sound, lighting and the clock](../../../docs/modding/Rules.md#sound-lighting-and-the-clock), [Models, cards and images](../../../docs/modding/Rules.md#models-cards-and-images) and [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md).

- To dim or tint the whole room from a script (a blackout, a dream), `a.emit("fadeColor", 1, 1, 1, 0.25, 0.25, 0.6, 800)` and fade back to `1, 1, 1` in the same script: the colour stays until another fade. Run it with `force_script` and compare captures.
- Edit `palette` and `time_fade` for day phases. Keep required counts and ordering. Use `overlay_light` for the overlay and `light_owner` for the room light's scene root; they are distinct from palette colors.
- Edit `world` for the clock start and rate. A modern run with a save ignores `start_seconds` ([Rules](../../../docs/modding/Rules.md#sound-lighting-and-the-clock)), so verify it in a `debug` run. Check the unit of every field. Clock changes can affect script eligibility (`f.hour`), unlike changes to the rendered palette.

Drive the clock across each altered fade or rule boundary. Capture matching poses on both sides and inspect any affected overlay. For clock changes, also trace a relevant time-dependent choice.
