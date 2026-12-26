# Room and rig

To place a decoration, author a clip or draw over her face, you need the room's axes and scales, the way Osaka faces,
the layout of her face textures and the node names and bounds that `openosaka mod targets --model` prints.

## Axes

+y is up and the floor is at y = 0. The camera stands at x = 950, z = 850 and looks towards -x and -z. It turns, zooms
and changes height to follow Osaka, but keeps that x and z. From the starting view:

| Direction | On screen |
|---|---|
| +x | down and to the right |
| +z | down and to the left |
| -x | up and to the left |
| -z | up and to the right |

glTF coordinates enter the game as written. The [Blender guide](Blender-Guide.md#axes) maps Blender's axes to these.

## Two scales

The room is measured in room units. A decoration's `position`, a walk's destination and the models of the room and of
everything that stands in it use them. Osaka is about 150 room units tall.

Her rig is measured in rig units: her body, her hair, what she wears and the joints her clips move. The game draws them
16.66 times larger. Her body mesh is 8.7 rig units tall, and her hip joint `koshi` rests 4.37 above her feet, or 73 room
units. The disc under her feet, `maruKage`, is part of the `OSAKA` model but is in room units.

Nothing is rescaled for you. Author a replacement at the scale of the model it replaces.

## Which way she faces

In her rest pose she faces +z, and her left is +x. In the room her heading is an angle in radians about +y: 0 faces +z
and π/2 faces +x. To face a point `(x, z)` from where she stands, the heading is `atan2(dx, dz)`, with `dx` and `dz`
measured from her to the point. At the middle of the floor she faces the camera at a heading of about 0.84. A walk turns
her the way she goes.

## The floor

The room's shell reaches from x = -425 to 450 and from z = -400 to 350. The two walls you see are the far ones, towards
-x and -z. Furniture, as `openosaka mod targets --model ROOM` and the furniture's own models report it, rounded to whole
units:

| What | x | z |
|---|---|---|
| Desk (`desk2003`) | -400 to -308 | -200 to 0 |
| Chair (model `CHAIR`) | -301 to -247 | -67 to -22 |
| Chest of drawers (`tansu`) | -220 to -100 | -200 to -157 |
| TV stand (`TvStand`) | -70 to 70 | -200 to -140 |
| Bed (`Bed2003CVC`) | 326 to 451 | -200 to 42 |
| Mirror stand (`Kyoudai`) | 380 to 450 | 60 to 179 |
| Front door (model `DOOR`) | -240 to -140 | 342 to 368 |
| Kotatsu, once bought (model `KOTATSU`, without its rug) | -68 to 71 | -67 to 67 |

A walk goes to the point it is given, around a circle at the chair, one at the TV stand, one at the kotatsu while it is
out, and the [obstacles](Rules.md#obstacles) of mods; it does not avoid the rest of the furniture. It ends within a few
units of the point, even inside the desk. A script's `a.walk_drawn` draws the point itself: x from -200 to 300 and z
from 100 to 250, or x from 100 to 300 while the kotatsu is out. Those spots are all on open floor in front of the
furniture.

## The face texture

Osaka's face is one of the textures `textures/OSAKA_FACE_1` to `textures/OSAKA_FACE_12`, each 128×128. One image covers
the front of her head from forehead to chin, skin included. In the game's own faces the eyebrows are near row 20, the
eyes span rows 38 to 80 around columns 35 and 93, and the mouth is around row 105.

The image is seen mirrored: its left half is on her left side, which is on your right when she faces you. Draw an
asymmetric detail on the side opposite to where you want it on screen.

[Clips and faces](Clips-and-Faces.md#faces) says what each of the twelve shows, and
`openosaka debug preview --face all --out faces` draws the ones your mods give her, on her.

Export one with `openosaka mod export textures/OSAKA_FACE_1 face.png` and draw over it. A clip chooses the face with the
[`osaka_face` selector](Animations.md#the-osaka_face-selector), and a script shows one with the `face` command. A
[face rule](Rules.md#actions-faces-and-audio-events) adds more.

## Reading `mod targets --model`

```sh
openosaka mod targets --model OSAKA
```

The first part lists the materials, one per line: the name a [material patch](Material-Patches.md) takes, its colour, and
the texture it draws with, its size and its format.

The second part is the node tree. Indentation shows which node is under which, and the names are the ones clips, rig and
mesh patches and room rules use. A node may be marked:

- `[mesh]`: it holds triangles.
- `[joint]`: it moves a skin.
- `[hidden]`: it is not drawn at rest.

`at [x, y, z]` is where the node rests relative to its parent: the number a [rig patch](Rig-Patches.md) writes as its
`position`.

The two points after it are the lowest and highest x, y and z of the meshes under that node in the rest pose, skinned
meshes in their bind pose. A node with no mesh under it has none. They are in the model's units: rig units for `OSAKA`
and the garments, room units for the room and its furniture. A prop she picks up, such as `MILK`, is listed where it
waits in the room. In `OSAKA`, for example, the line of `mimi_nekoMimi` ending in `(-1.2 8.4 -0.7) .. (1.2 9.3 -0.1)`
says the cat ears sit 8.4 to 9.3 rig units above her feet.

To look at the result, [`openosaka debug preview`](Asset-Recipes.md#see-what-a-mod-adds) draws an action, a script, an
item or her faces with your mods, and `--close head|feet` looks at her head or feet.

A body that replaces hers can also be measured against the rig:

```sh
openosaka debug audit fit --out fit
```

`fit/fit-audit.md` says, for a run standing and a run walking, how high each foot's lowest sole vertex is over the floor
and how deep the hair goes into the body, and for every accessory she wears on her head how far it floats or sinks. The
base body's values stand beside those of your mods. It is a report and fails nothing.
