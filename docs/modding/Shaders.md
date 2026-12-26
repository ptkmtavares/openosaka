# Shaders

A mod can ship shaders, small programs the graphics card runs for every pixel, written in WGSL (the shading language
of WebGPU). A shader acts in one of two places:

- on the materials of the mod's own models: a neon tube that flickers, a screen with scan lines;
- over the whole picture of the room, while a script asks for it: a flash of lightning, a heat haze.

The menu, the speech balloon, the TV shop and the interface are never touched. A shader changes only how things look,
not what happens in the room.

## The file

A shader is `shaders/<mod>--<slug>.wgsl`: the mod's id, two hyphens and a slug of lowercase letters, digits, `-` and
`_`. The name without `.wgsl` is what a material or a rule refers to. You write one function and whatever helpers,
constants and structs it needs:

```wgsl
fn effect(in: Effect) -> vec4<f32> {
    return in.color;
}
```

The game adds the rest before the card compiles it: the `Effect` struct, the helper below, the bindings and the entry
points. `mod build` refuses a file that declares a binding or an entry point of its own (`@group`, `@binding`,
`@vertex`, `@fragment`, `@compute`), has no `fn effect`, is not UTF-8 or is over 64 KiB, and a mod has at most 16
shaders.

```wgsl
struct Effect {
    uv: vec2<f32>,
    color: vec4<f32>,
    position: vec3<f32>,
    time: f32,
    fade: f32,
}
```

| Field | On a material | Over the screen |
|---|---|---|
| `uv` | The texture coordinate, after the game's transforms | 0 to 1 over the room picture, y down |
| `color` | The colour the game would draw, texture and lighting included, [lights of mods](Rules.md#lights) too, with straight alpha | The room picture at `uv` |
| `position` | Where the pixel is in the room, in [room units](Room-and-Rig.md#the-floor) | Zero |
| `time` | Seconds of game time | The same |
| `fade` | 1 | How far the effect has eased in, 0 to 1 |

A spot of the mod's [`places.toml`](Mod-Layout.md#places) is the constant `place_<name>`, a `vec3<f32>`:
`distance(in.position, place_tree)`.

Colours are the values the display shows, from 0 to 1, with no conversion to linear light. The function returns the
colour of the pixel.

`time` counts the time the world has run: it stands still while the game is paused and starts again at 0 every hour.
The same seed and the same inputs give the same `time`.

Names starting with `oo_` belong to the game. Do not declare them, `Effect`, or the helper of the place your shader
runs in. A function, constant, variable, struct or alias at module scope may not take the name of a WGSL function or
type (`min`, `length`, `vec3f`): the game's code calls them. Locals and struct members may.

To keep the compiler from running out of stack, `mod build` also refuses brackets nested more than 32 deep, a statement
with more than 256 operators (counting `(`, `[` and `.`), more than 64 `else` and more than 256 declarations at module
scope. Split a long expression with `let`.

## On a material

A material of a model your mod provides names its shader in [`extras.openosaka`](Model-Extras.md):

```json
{ "name": "neonTube",
  "extras": { "openosaka": { "effect": "neon--glow" } } }
```

The function replaces the colour the game would have drawn. Blending follows the material as before, so an opaque
material ignores the alpha you return and a transparent one uses it. `discard` leaves what was behind.

`texel(uv)` reads the material's own texture at any coordinate. This tube breathes pink light and drifts its
texture:

```wgsl
fn effect(in: Effect) -> vec4<f32> {
    let pulse = 0.5 + 0.5 * sin(in.time * 3.0);
    let drift = texel(in.uv + vec2<f32>(sin(in.time) * 0.02, 0.0));
    let tube = vec3<f32>(1.0, 0.3, 0.8) * drift.rgb;
    return vec4<f32>(mix(in.color.rgb, tube, 0.6 * pulse), in.color.a);
}
```

A material with an effect is one of a room item, a prop, a decoration, an accessory or a model you replace. The effect
draws it in the room, not in the TV shop.

## Over the screen

A `screen_effect` rule names a shader, and a script runs it:

```lua
data:extend {
  { type = "screen_effect", name = "neon:flash", shader = "neon--flash" },
  { type = "script", name = "neon:storm", run = function(a)
    a.roomlight(0.15, 0.15, 0.3, 5000)
    a.screen("neon:flash", 5000)
    a.emit("stand", "5000t")
  end },
}
```

`a.screen(name, ms)` runs the effect named `name` for `ms` milliseconds of the game, from 1 to 60000. It takes effect in
command order and does not wait. `fade` rises over the first half second and falls over the last, over half of `ms` each
when that is shorter than a second. One effect runs at a time: another `a.screen` replaces it, and a repeat of the same one
keeps the `fade` it has. `a.emit("screen", name, ms)` queues the same.

The function is run over every pixel of the room picture and its result replaces it, so use `fade` to ease in:

```wgsl
fn effect(in: Effect) -> vec4<f32> {
    let strike = pow(1.0 - fract(in.time * 0.7), 8.0);
    let height = 1.0 - in.uv.y;
    let lit = in.color.rgb + vec3<f32>(0.6, 0.7, 1.0) * strike * height;
    return vec4<f32>(mix(in.color.rgb, lit, in.fade), 1.0);
}
```

`room(uv)` reads the room picture, as it was before the effect, at any coordinate: sample around `in.uv` to blur or to
bend it. `world_state` gives the effect that runs under `screen_effect`, its name and `fade`, or `null`, so a scenario
can expect it.

A shader that uses neither `texel` nor `room` can serve both a material and a rule.

## Trying it

`openosaka debug preview` runs a script and saves pictures of the room, and prints the warnings of a shader the card
refuses:

```sh
openosaka debug preview --script neon:storm --out storm-preview
```

A shader that does not compile, or that the card rejects, never stops the game. The log has one warning with the mod, the
file and the compiler's message, and the game draws as if the shader were not there:

```text
warning: mod `neon`: shaders/neon--flash.wgsl does not compile as a screen effect, so it is not drawn: ...
```

The line and column of the message are those of your file. `mod build` does not compile shaders, because what compiles
is only known on the card that draws it.

The setting `graphics.mod_shaders` ([Settings](../play/Settings.md)) turns every mod shader off: the materials then look
as the game draws them and no screen effect shows. A shader runs for every pixel it covers, every frame, so keep loops
short: a slow one lowers the frame rate, and one that runs too long can make the system reset the graphics driver
([Limits and safety](Limits-and-Safety.md#shaders)).
