# Replacing the actor

Read [`Replacing-Osaka.md`](../../../docs/modding/Replacing-Osaka.md): it orders the work and links the format pages. Start from [the mannequin example](../../../docs/modding/examples/mannequin/), whose `fit.py` draws a body between the joints of the imported skeleton.

- Measure proportions before the first capture. Compare every limb of the source with the distances between the joints `mod targets --model OSAKA` prints, then move the joints that only turn (`Rig-Patches.md`) instead of stretching the character. Keep the source's proportions: they are what makes it recognisable.
- Look at close-ups before packing: `debug preview --face all`, `--close head`, `--close feet`, an action that lies down (`roll03`), and `debug audit fit` beside the base body's numbers. A fault at the neck, the jaw or the soles does not show in a whole frame.
- Test the ZIP in a clean profile: its own settings file, mods folder and saves. A mod or a built layer already installed there hides a missing file.

Ship a rig patch, a mesh patch and a `body` prototype. Never ship a whole `models/OSAKA.glb` that keeps meshes of the original game.
