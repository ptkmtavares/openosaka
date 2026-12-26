# Shapes and particles

A mod can write simple models and particles as TOML text, without a modelling tool. `mod build` turns each file into an
ordinary model, and for particles also into ordinary animation tracks, so the game draws them like any other model.

| File | What the build makes |
|---|---|
| `models/<NAME>.shapes.toml` | The model `<NAME>`, as if the mod shipped `models/<NAME>.glb` |
| `models/openosaka-mod/<id>/decor/<slug>.shapes.toml` | The model of the decoration `decor/<slug>.toml` |
| `decor/<slug>.particles.toml` | The whole decoration `<id>:<slug>`: particles that fall or drift for ever |
| `models/<NAME>.particles.toml` | The model `<NAME>` of a burst, such as confetti or smoke, that a clip plays |

`<id>` is the mod's id. Coordinates are [room units](Room-and-Rig.md#the-floor) with +y up, angles are in degrees, and a
colour is `[r, g, b]` or `[r, g, b, a]` from 0 to 1. Anywhere a `position` is marked "or a place", it can also be the name
of a place of the mod's `places.toml`:

```toml
[corner]
position = [-250, 0, 200]
```

## Shapes

A shapes file has a table of materials and a list of nodes, each with shapes. This snowman is a room item:

`models/SNOWMAN.shapes.toml`:

```toml
[material.snow]
colour = [0.95, 0.97, 1]

[material.coal]
colour = [0.1, 0.1, 0.1]

[material.carrot]
colour = [1, 0.5, 0.05]

[[node]]
name = "snowmanRoot"
position = "corner"
rotation = [0, 50, 0]

  [[node.shape]]
  kind = "sphere"
  radius = 24
  position = [0, 22, 0]
  material = "snow"

  [[node.shape]]
  kind = "sphere"
  radius = 15
  position = [0, 54, 0]
  material = "snow"

  [[node.shape]]
  kind = "cylinder"
  radius = [2.5, 0]
  height = 14
  position = [0, 54, 19]
  rotation = [90, 0, 0]
  material = "carrot"

  [[node.shape]]
  kind = "sphere"
  radius = 2
  position = [5, 59, 13]
  material = "coal"

  [[node.shape]]
  kind = "sphere"
  radius = 2
  position = [-5, 59, 13]
  material = "coal"
```

`rules/snowman.luau` gives it to her from the start:

```lua
data:extend {
  { type = "item", name = "snowman", class = "room", price = 100, start = true },
  { type = "item_model", name = "snowman", model = "SNOWMAN", element = "snowman_root" },
}
```

The model is used like a GLB of the same name: as a [prop](Rules.md#props), an
[item model](Rules.md#models-cards-and-images), an [accessory](Rules.md#an-accessory-with-its-own-model) (in rig units,
see [two scales](Room-and-Rig.md#two-scales)) or a [decoration](Mod-Layout.md#room-decorations), and a file named after a
model of the content replaces it. A mod cannot have both `<NAME>.shapes.toml` and `<NAME>.glb`.

### Nodes

| Field | Meaning |
|---|---|
| `name` | Required. 1 to 64 letters, digits, `_` or `-`, unique in the file |
| `parent` | The `name` of another node; without it the node is a root |
| `position` | `[x, y, z]` from the parent, or a place. Default `[0, 0, 0]` |
| `rotation` | `[x, y, z]` in degrees, applied x, then y, then z. Default `[0, 0, 0]` |
| `scale` | A number or `[x, y, z]`, above 0. Default 1 |
| `light` | `{ colour = [r, g, b], radius = 150 }`: a coloured [light](Rules.md#lights) where the node is |
| `[[node.shape]]` | The shapes the node draws; a node may have none |

The shapes of a node go into a mesh named `<name>Shape` below it, so a [clip](Animations.md) can always move, turn,
scale or hide the node. A clip finds a node by its name, so give the nodes a clip drives names that no other model has.

### Shape fields

Every shape has a `kind` and these optional fields:

| Field | Meaning |
|---|---|
| `material` | The name of a `[material.<name>]`. Default: plain white |
| `position` | Where the middle of the shape is, from the node |
| `rotation` | How the shape is turned, in degrees |
| `repeat` | `[u, v]`: how often the image repeats across and down the shape, each at most 100 |

Each kind has its own fields, and a field of another kind is refused:

| `kind` | Fields | Shape |
|---|---|---|
| `box` | `size = [x, y, z]` | A box |
| `sphere` | `radius`, `segments`, `rings` | A sphere |
| `cylinder` | `radius`, `height`, `segments`, `caps` | A cylinder along y. `radius = [bottom, top]` makes a cone or a cut cone; 0 is a tip |
| `lathe` | `profile = [[radius, height], ...]`, `segments` | The profile turned about the y axis |
| `tube` | `points = [[x, y, z], ...]`, `radius`, `segments`, `caps` | A round tube along the points. `radius` is a number or one per point |
| `ribbon` | `points`, `width`, `facing` | A flat band along the points that faces `facing` (default `[0, 0, 1]`) |
| `plane` | `size = [width, height]` | An upright rectangle facing +z |
| `sprite` | `size = [width, height]` | An upright rectangle turned to face the room camera. It has no `rotation` |

- `segments` is the number of sides around, 3 to 64, default 16. `rings` is the number of rows of a sphere from pole to
  pole, 2 to 32, default half of `segments`. `caps` closes the ends of a cylinder or tube, default true.
- A tube and a ribbon take 2 to 64 `points`, a lathe 2 to 64 profile points. A lathe's profile may run either way; a
  turn of more than 40 degrees between two of its pieces is a hard edge.
- The room camera only turns and zooms, so a `sprite` always faces the player. It turns from where it stands in the
  room. For a decoration that is its `position`; otherwise set `origin = [x, y, z]` (or a place) at the top of the file
  to where the model's origin stands.

### Materials

| Field | Meaning |
|---|---|
| `colour` | The colour of the surface, multiplied with the image. Default white. An alpha below 1 blends |
| `image` | `textures/<image>.png` or `.ktx2` of the mod, without folder or extension |
| `unlit` | `true` shows the colour as it is, whatever the light of the room |
| `emissive` | `[r, g, b]` added to the light on the surface, for a glow. Not together with `unlit` |
| `effect` | A [shader](Shaders.md) of the mod, `<id>--<slug>` |

A decoration gets its own copy of the image. It can also keep one of its own at
`textures/openosaka-mod/<id>/decor/<slug>/<image>.png`. Both sides of every face are drawn.

A material is drawn blended when its alpha is below 1 or its image has transparent pixels.

## Falling and drifting particles

A particle decoration is one file. This is snow:

`decor/snow.particles.toml`:

```toml
position = [0, 170, 60]     # the middle of the box
area = [600, 340, 500]      # the size of the box the particles fill
count = 500
velocity = [8, -45, 0]      # units per second
sway = 8
size = [2.5, 4.5]
colour = [1, 1, 1, 0.9]
seed = 7
```

The build writes the model, one looping clip and the declaration of the decoration `<id>:snow`, so a
[`decor_visibility` rule](Mod-Layout.md#room-decorations) can show it only at times. The loop has no seam, and its length
divides an hour.

| Field | Default | Meaning |
|---|---|---|
| `position` | required | The middle of the box, `[x, y, z]` or a place |
| `area` | required | `[x, y, z]`: the size of the box |
| `count` | required | 1 to 2000 particles; 1 to 128 with `lifetime` or `spin` |
| `velocity` | `[0, 0, 0]` | Units per second. Required unless `lifetime` is given |
| `size` | 4 | A number or `[min, max]`, 0.05 to 1000 |
| `sway` | 0 | How far a particle swings to the side |
| `sway_period` | 4 | Seconds of one swing, 0.5 to 60 |
| `spin` | 0 | Degrees per second, at most 3600: each particle turns one way or the other at half to one and a half times it |
| `lifetime` | none | A number or `[min, max]` seconds, 0.25 to 600: a particle appears somewhere in the box, moves and vanishes |
| `colour` or `colours` | white | One colour, or up to 6 that the particles are dealt |
| `shape` | `"dot"` | `"dot"`, a soft round dot, or `"square"` |
| `image` | none | A texture of the mod in place of `shape` |
| `unlit` | `true` | `false` lets the room's light fall on the particles |
| `emissive`, `effect` | none | As for a material |
| `cycle` | chosen | Seconds of the loop, at most 600, that divide 3600 |
| `seed` | 1 | Another number scatters them another way |

Without `lifetime` and `spin` the particles cross the box for ever. They share nodes: the box is cut into slabs that
follow one another, and a slab goes back to the start while it is wholly outside the box. So particles are drawn up to a
seventh of the box before and past it, and appear and vanish there: put those ends out of view, such as above the picture
and under the floor. With a sideways `velocity` the box leans with the wind, and `area` is what it covers at middle
height. Each colour costs 8 draw calls, and 24 from 48 particles on, when three layers move at 0.8, 1 and 1.25 times
the speed. The speed is rounded so that the loop fits
the cycle.

With `lifetime` or `spin` each particle has a node of its own, which costs a draw call each. Without `lifetime` it starts
on the face of the box it moves away from and ends on the opposite one. It grows in at the start of its life and shrinks
away at the end.

Petals that turn as they fall, and sparks that live for a moment:

`decor/petals.particles.toml`:

```toml
position = [-200, 110, 120]
area = [140, 220, 140]
count = 40
velocity = [0, -30, 0]
sway = 14
sway_period = 3
spin = 120
size = [5, 8]
shape = "square"
colours = [[1, 0.6, 0.75], [1, 0.8, 0.85]]
```

`decor/sparks.particles.toml`:

```toml
position = [150, 90, 190]
area = [90, 120, 90]
count = 30
lifetime = [1, 3]
velocity = [0, 6, 0]
size = [3, 7]
colours = [[1, 0.9, 0.4], [0.6, 0.8, 1]]
```

## Bursts

`models/<NAME>.particles.toml` describes particles that happen once: a shower of confetti, a puff of smoke, a sparkle.
`mod build` makes the model `<NAME>` of it, for a prop. These are confetti and a column of smoke:

`models/CONFETTI.particles.toml`:

```toml
count = 90
emit = 0.15                 # seconds over which the particles are born
lifetime = [1.6, 2.6]       # seconds each lasts
area = [16, 4, 16]          # they start somewhere in this box
velocity = [0, 230, 0]
spread = 110                # plus this much speed in a random direction
gravity = 180
drag = 1.3
spin = 400
size = [4, 6]
shape = "square"
colours = [[1, 0.2, 0.3], [1, 0.85, 0.2], [0.2, 0.8, 0.4], [0.3, 0.55, 1], [0.9, 0.4, 1]]
seed = 3
```

`models/PUFF.particles.toml`:

```toml
count = 36
emit = 2.5
lifetime = [1.5, 2.2]
area = [10, 2, 10]
velocity = [0, 45, 0]
spread = 8
sway = 6
sway_period = 2
size = [10, 14]
grow = 3
colour = [0.75, 0.75, 0.8, 0.45]
```

| Field | Default | Meaning |
|---|---|---|
| `count` | required | 1 to 128 particles, each a node and a draw call while the burst goes on |
| `lifetime` | required | A number or `[min, max]` seconds, 0.25 to 600 |
| `emit` | 0 | Seconds over which the particles are born, 0 to 60: 0 is a burst, more is a column |
| `area` | `[0, 0, 0]` | The box around the burst's position in which particles start |
| `velocity` | `[0, 0, 0]` | Units per second at birth |
| `spread` | 0 | Extra speed in a random direction, up to this much |
| `gravity` | 0 | Pull downwards in units per second squared; below 0 pulls up |
| `drag` | 0 | How fast a particle loses speed, per second, 0 to 20 |
| `grow` | 1 | How many times its size a particle is at the end of its life, 0 to 20 |
| `size`, `sway`, `sway_period`, `spin`, `seed` | | As above |
| `colour`, `colours`, `shape`, `image`, `unlit`, `emissive`, `effect` | | As above |

Each particle grows in over the first tenth of its life and shrinks away over the last three tenths.

The model's nodes are `<NAME>`, `<NAME>P0`, `<NAME>P1` and so on. Declare a prop for it, with an `element` that is none of
these names, and show it from a script. The particles are too small to see until a clip plays them:

```lua
data:extend {
  { type = "prop", name = "winter:confetti", model = "CONFETTI", element = "confetti_root" },
  { type = "prop", name = "winter:puff", model = "PUFF", element = "puff_root" },
}
```

A [clip file](Animations.md#editing-a-clip-as-json) plays a burst with an entry in `effects`:

```json
{ "period": 90, "base": "osakaStand01@0",
  "effects": [{ "particles": "CONFETTI", "frame": 20, "at": "corner" }] }
```

`particles` is the model's name and `frame` the frame of the clip on which the burst begins, 0 unless given. `at` is
where it comes from: a place, or `[x, y, z]` in the room. A clip plays each burst once. A burst that goes on past the
end of a clip continues in the next one with a `frame` below 0: the earlier `frame` minus the period of the earlier
clip, here `-70` after a clip of 90 frames.

## Limits

| What | Limit |
|---|---|
| A shapes file / a particles file | 128 KiB / 16 KiB |
| Nodes / shapes / materials in a shapes file | 128 / 512 / 16 |
| Vertices all the shapes of a model make | 200 000, and 65 535 per node and material |
| Particles that share nodes / particles with a node each | 2000 / 128 |
| Curve segments of a loop whose particles have a node each | 500 000 |

A value out of bounds is refused with a message that names the file and the field.
