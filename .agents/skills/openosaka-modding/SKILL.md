---
name: openosaka-modding
description: Use when creating, editing, packaging, testing, or troubleshooting OpenOsaka mods, or when changing the public mod API. Routes asset, Luau, gameplay, and package changes to the matching authoring and verification workflow.
---

# OpenOsaka modding

1. Choose the smallest supported surface: replace an existing resource, patch a model, or register a new resource and its consumer. Read the matching topics below. Use [the modding guide](../../../docs/modding/Overview.md) and the target build's CLI help as the public contract. For a checkout, confirm version gates against the [manifest reader](../../../crates/openosaka-content/src/mods.rs); for a release, use that release's guide and binary.
2. Identify every resource and prototype the mod will add, change, or consume. Get logical names, image sizes, clip lengths, a model's material textures, joints and bounds, and item keys from `openosaka mod targets` (`textures/…`, `anims/<clip>`, `--model <name>`, `items`), and prototype names from the [built-in Luau](../../../crates/openosaka-rules/rules/). Run experiments with separate mods and saves. Edit the mod source; leave imported base files, built layers, and the original game alone.
3. Check the source, install it in the isolated profile, and verify what the game applies. Prove both the intended effect and the nearest behavior that should stay unchanged. Follow [Verification](verification.md) before handing over the package.

| Change | Open |
|---|---|
| Designing a new behaviour, animation or sound: beats, motion, odds | [Comedy and tone](creative.md) |
| Manifest, API, dependencies, templates, packaging, install, load order, profiles, recovery | [Packages](packages.md) |
| Gates, decisions, conditions, weights, action scripts, reactions to events, replacements, commands, RNG | [Actor behavior](behavior.md) |
| Actor clips, animation conversion, action registration, animation markers, root motion and faces | [Animation and faces](animation-faces.md) |
| Which clip or face shows what, and how long it lasts | [Clips and faces](../../../docs/modding/Clips-and-Faces.md) |
| Inventory, accessories, garments, TV shop, room items, item models and cards, ending and credits | [Items, shop and ending](items-shop-ending.md) |
| Actor, garment, room, furniture or prop model; skinning, Blender, mesh or material patch | [Models and patches](models-patches.md) |
| Another character in the actor's place: fitting, faces, hair, wardrobe | [Replacing the actor](replacing-actor.md) |
| Model textures, UI images, cursors, masks and splash assets | [Textures and UI](textures-ui.md) |
| Static or animated visual-only room decorations | [Decorations](decorations.md) |
| Hair, cloth, body mesh, capsules and room volumes | [Secondary physics](physics.md) |
| Sound replacements, ending music, scene cues and Luau audio events | [Audio](audio.md) |
| Palettes, fades, overlay and room lights, clock | [Lighting and clock](lighting-clock.md) |
| WGSL effects on a mod's materials or over the room picture | [Shaders](shaders.md) |
| Build or runtime failure, deterministic traces, captures, examples and release checks | [Verification](verification.md) |
| Maintainer changing a public format, feature gate, rule or mod command | [API maintenance](api-maintenance.md) |

A filename alone does not register an asset. Identify what will resolve or use it before authoring it. For requests outside the supported surface, identify the specific missing API and stop at a proposal for the engine; see [modding limits](../../../docs/modding/Overview.md#what-a-mod-cannot-do).
