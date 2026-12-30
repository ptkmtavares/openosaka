# Lighting and clock

Read [Sound, lighting and the clock](../../../docs/modding/Rules.md#sound-lighting-and-the-clock), [Lights](../../../docs/modding/Rules.md#lights), [Models, cards and images](../../../docs/modding/Rules.md#models-cards-and-images) and [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md).

- To colour the room from a point (a lamp, a candle, a screen), put `extras.openosaka.light` on an empty node of the mod's model and dim the room under it with `a.roomlight(r, g, b, ms)`. Turn the light on and off with `a.show`/`a.hide` or a render-gate track, and pulse it with an `sx` track on its node. It cannot brighten a surface past its own colour, so a light that hardly shows needs a darker room, not a stronger `color`. Capture with the light on and off, and check `room_light` in `world_state` before and after its time.
- To darken or tint everything including the lights (a blackout, a dream), `a.emit("fadeColor", 1, 1, 1, 0.25, 0.25, 0.6, 800)` and fade back to `1, 1, 1` in the same script: the colour stays until another fade. Run it with `force_script` and compare captures.
- For a flash, a haze or another look over the whole picture, use a [screen effect](shaders.md), dimming the room with `a.roomlight` first.
- To move the time of day from a script (a nap that lasts till evening, a day that starts over), `a.clock(hour, minute)`: the daylight jumps with it, and hunger, sleepiness, money and the date do not. Check `hour` in `world_state` before and after, and any rule that reads `f.hour`.
- Edit `palette` and `time_fade` for day phases. Keep required counts and ordering. Use `overlay_light` for the overlay and `light_owner` for the room light's scene root; they are distinct from palette colors.
- Edit `world` for the clock start and rate. A modern run with a save ignores `start_seconds` ([Rules](../../../docs/modding/Rules.md#sound-lighting-and-the-clock)), so verify it in a `debug` run. Check the unit of every field. Clock changes can affect script eligibility (`f.hour`), unlike changes to the rendered palette.

Drive the clock across each altered fade or rule boundary. Capture matching poses on both sides and inspect any affected overlay. For clock changes, also trace a relevant time-dependent choice.
