# Textures, models and in-game motion

## The world, the character and the intended fidelity

The room is an inhabited place, not a canvas for the project's logo. Look at how everyday objects relate to Osaka,
what the camera reveals, how materials respond to light, and what a prop or action adds to the experience. Choose
an explicit fidelity mode when it affects the creative decisions:

| Mode | Artistic goal |
|---|---|
| Restoration | Preserve the source's appearance, proportions, behavior and distinctive quirks. Document any unavoidable differences. |
| Extension | Invent something new that belongs in the world. Match the relevant scale, visual density, material response and character, rather than copying a specific item. |
| Reinterpretation | Pursue a deliberately different artistic or experiential idea. Define what changes and what connects it to Osaka; use a scoped mod or experiment unless a broader change is approved. |

- A garment, appliance or piece of furniture can have its own design language. Think about its everyday purpose,
  how it is used, its silhouette and its relationship to other things in the room. Match detail to the actual camera.
  Do not mistake old technical limitations for artistic intent or assume greater realism is automatically an improvement.
- For character motion, start with an action, motivation, physical contact and the moment that should read. Let
  pose, spacing, hesitation, weight shift, anticipation and follow-through express the intended character. Osaka may
  be distracted, contemplative, energetic or absurdly committed to a movement. Do not add random hesitations or
  exaggerated clumsiness as a universal personality marker. For a specified dance or performance, preserve its
  identifiable choreography and musical phrasing; express character in the room the brief leaves for interpretation.
- For reinterpretations, stylization, lighting, materials, proportions and motion may depart from the original where
  supported and scoped. A new treatment must still hold together in the actual scene and satisfy the target contract.
  Never silently turn a fidelity request into a stylistic upgrade.

## Production and verification

- Identify the consumer and, when applicable, the reference asset in imported content. Use [the modding skill](../openosaka-modding/SKILL.md) for mod source, build, isolated profile and runtime verification. Choose a texture or material patch for a surface change, a mesh patch for a part, and a whole model only when necessary. Use the target's OpenOsaka contract to choose exports and material features.
- For a texture, work over the UV layout or a measured repeat. Establish scale, value and motif density appropriate to the intended fidelity before adding small detail. Preview a repeat as several adjacent tiles, or an atlas over its mesh. Inspect alpha boundaries against contrasting backgrounds and minified samples for shimmer, bleed or compression damage. Compare the converted result in game rather than judging the PNG enlarged. Consult [Textures and UI](../../../docs/modding/Textures-and-UI.md) for the distinct model, UI and mask conversion rules. For a brand redraw of an actual room pattern, use `extract-game-texture-motif` if available; compare against a decoded crop with the repeat measured, then check the edges join.
- For a model, block out dimensions against the actor and neighboring props. Inspect its silhouette from usual game cameras before UVs or surface detail. Hand-model the distinctive shapes; use procedural geometry when variation or repetition needs to stay editable. Keep just enough geometry, texture resolution and material complexity to hold up at the closest intended view. Use the [Blender guide](../../../docs/modding/Blender-Guide.md) and [model contract](../../../docs/modding/Models.md). Check scale, handedness, material response and alpha in the game; a Blender viewport or [glTF validation](https://github.com/KhronosGroup/glTF-Validator) cannot prove OpenOsaka compatibility.
- For a garment or animated model, preserve the required nodes and joints; check the supported tracks in [Animations](../../../docs/modding/Animations.md). Block the main poses and contact beats, then refine spacing and overlap. Verify foot and hand contact, deformation and clipping on representative clips. Check playback and joins at game speed in addition to individual frames. Use `openosaka-clip-pose-matching` if available for joins between imported clips.
- Inspect accepted exports at the normal play distance and the edge that matters: the closest camera, both lighting endpoints, the most demanding pose, or minification with the target's filtering. Capture before and after at matched camera, seed, time and update where those affect the comparison. Scope the evidence to the actual change.
