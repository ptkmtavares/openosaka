# Animation and faces

Find a clip by what it shows in [Clips and faces](../../../docs/modding/Clips-and-Faces.md) before rendering any. Read [`Animations.md`](../../../docs/modding/Animations.md) and [Actions, faces and audio events](../../../docs/modding/Rules.md#actions-faces-and-audio-events).

- Choose between replacing an existing clip, changing an existing `action` binding, and adding a qualified `action`
  with a uniquely named clip. Wire a script or other consumer. Preserve required stock actions and check references
  before removing anything. Use the exact clip spelling.
- A new action is a `clip`, a `walk` with a `rate` (the script gives `x` and `z`), or a `wrapper` that moves a node of a
  room object into a hand and back, with `zero_root = false` for a gesture made where she stands. A take needs its
  put-back, or the object stays in the hand. Read the node names from `mod targets --model`, and watch the object and
  `world_state`'s `position` in captures.
- Whatever she holds (a tool, a cup, a bag) hangs from a hand node through a `wrapper`; never give it translation tracks
  that follow the arm, which drift when the pose, her spot or the model move (`mod build` warns). Turn it with rotation
  tracks on `osakaHandlingR` or `osakaHandlingL`, in the clip that takes it and the ones after: a `wrapper` that takes
  something puts its hand node back to rest as it starts. Capture close on the hands from take to put-back with the item granted
  (`debug preview --script KEY --grant ITEM`); a whole-room frame hides a floating object.
- For an object nobody buys, declare a [`prop`](../../../docs/modding/Rules.md#props): hidden until `a.show` or a clip's
  `visible` track on its element, and moved into a hand by `wrapper` actions like any room object. Hide it again at the
  end of the script. A character or anything soft is one mesh skinned to joints of its own in the prop's model, bent with
  rotation tracks, not a chain of rigid parts. At the start of an action its nodes glide from where the last clip left
  them; a clip that starts elsewhere writes a `visible` track on the moved node, which makes the node start in place.
- For words or a thought over her head, declare a [`speech`](../../../docs/modding/Rules.md#speech-balloons) with
  `lines` (and `style = "think"` for a thought), which the game writes in a balloon of its own; a `texture` is only for a
  balloon drawn by hand. Queue `a.say(name, ms)`, expect it in `world_state`'s `speech`, and check in a capture that it
  does not cover her face.
- To draw the eye to a moment, declare a [`camera_shot`](../../../docs/modding/Rules.md#camera-shots) and call `a.shot(name, ms)` before the movement. Keep it short and rare (the player did not ask for it) and capture before, during and after. The camera takes about two seconds to arrive, so start a close-up that long before what it shows.
- For air on her hair (a window draught, a storm), declare a [`wind`](../../../docs/modding/Rules.md#wind) with a `when` and check `world_state`'s `winds` and two captures of the same seed, with the wind and without it.
- Put clips in `anims/`. Use named-node glTF channels for ordinary transforms, or a clip file `anims/<Clip>.json`, which
  `mod build` compiles, for poses, render gates, materials and the face selector. Do not write a GLB writer:
  `openosaka mod clip dump <clip> <file>` writes any clip as [that JSON](../../../docs/modding/Animations.md#editing-a-clip-as-json),
  and `"base": "osakaStand01@0"` fills in every value a short file leaves out. Check period, component and node names;
  joint translations are in rig units, and she faces +z at rest ([room and rig](../../../docs/modding/Room-and-Rig.md)).
  A missing node can yield an inert track even after a clean build.
- Do not generate joint keys with a script of your own: the clip file has easing, named poses (`poses`, `body`), her path
  (`root`), wrist targets and planted or stepping feet (`hands`, `feet`) and a `mouth` driven by a sound. Read the
  compile warnings for targets out of reach.
- Let a gesture that touches nothing in the room play anywhere: `zero_root = false`, `a.walk_drawn("both")` before it and
  `"toward", x, z` or `"heading", degrees` after its length ([where a clip plays](../../../docs/modding/Rules.md#where-a-clip-plays-and-which-way-she-faces)). Capture it from two spots.
- Decide whether root motion is relative to the actor or positioned at a room mark. Check the approach, heading, clip entry, repeats and exit in a real session. For generated motion, keep the authoring source and put only accepted assets in the package.
- To do something at a frame of an action of the mod (a sound, a face, a balloon, a counter), write it in the action's
  [`events`](../../../docs/modding/Rules.md#events-of-an-action). - For a clip of the game, or one several actions play, bind a script to an [animation marker](../../../docs/modding/Animations.md#animation-markers) in `rules/`. Keep marker
  declarations separate from their bindings and from the GLB. Drive the clip through the crossing and the next cycle;
  check that the script's effects occur at the intended point.
- For an existing expression, replace its image or edit its `face` texture. For a new expression, declare a `face` and show it by name with the `face` command; state its `slot` only when a clip track selects it by number. Keep the required stock slots and ensure nothing selects a removed slot. Look at faces on her with `openosaka debug preview --face all|LIST --out DIR` (numbers or rules names, one head close-up each).

Check a forced activation and the autonomous path. For visibly complex motion, inspect a continuous capture and consecutive frames around transitions. Check the rendered rig and silhouette as well as numeric poses: a joint angle alone does not prove hand orientation, contact or absence of clipping.
