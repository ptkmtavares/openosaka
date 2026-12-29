---
name: openosaka-art-direction
description: Use when asked to conceive, design, create, restyle or art-direct OpenOsaka content, including Osaka herself (how she looks, moves, reacts and sounds), illustration, editorial and promotional work, visual identity, UI/UX, audio, music, textures, 3D models and animation. Use with openosaka-writing when words are part of the creative concept. Skip fixes and conversions that preserve creative decisions.
---

# OpenOsaka art direction

OpenOsaka takes its personality from Osaka and its cultural roots from the original game and Azumanga Daioh. It finds
interest in the ordinary, welcomes the peculiar and values care in execution. It is not limited to early-2000s
Japanese graphic design, the official sticker system or any single aesthetic. Choose the expression that fits the
subject. Read `assets/brand/BRAND.md` for the creative philosophy and the official identity specifications.

## Set the creative scope

1. Establish a brief proportional to the task: subject, intended effect or player task, audience, occasion, destination,
   constraints and what success would look, sound or feel like. For a small edit this can be a sentence. Inspect the
   actual artifact, neighboring content, relevant repository facts and the user's references.
2. Separate what must remain from what can change. Preserve official marks when used, established semantic contracts,
   the requested fidelity, original material and technical requirements. Treat composition, palette outside the official
   system, format, type, genre, materials, pacing and new motifs as creative decisions unless the brief fixes them.
3. For in-game work, identify the fidelity mode: restoration (faithful to a source), extension (new content that belongs
   in the world), or reinterpretation (a deliberately different expression). For other work, distinguish reproduction of
   the established identity from independent expression. Do not force a fidelity mode onto unrelated promotional work.

## Develop an idea, then a form

- Start with what makes this particular subject worth expressing. Think about a domestic detail, an unexpected association,
  an emotional beat, a useful function or a distinctive feature. Choose a visual, sonic or verbal treatment that makes that
  idea clearer. Do not start by applying a logo, palette, sticker frame or a fashionable effect.
- Read references for their underlying choices: rhythm, scale, contrast, attitude, timing, language and relationship to the
  audience. Use the closest comparable artifact for fidelity and functional constraints; look farther afield for new ideas.
  References from other eras, cultures and media are welcome when they serve the brief. Do not copy their distinctive artwork.
- For open briefs, consider genuinely different approaches (not just recolors). A simple sketch, value study, blockout,
  timing sketch, copy draft or audition is enough to test the decision. Compare at the same viewing size or listening context
  when useful. Choose and develop the strongest approach; do not require a formal alternatives presentation for routine work.
- Consistency is contextual. Reuse a component to maintain interaction or a template to preserve an existing series. Invent
  when the subject deserves its own expression. Do not treat past examples, preferred techniques or optional motifs as an
  exhaustive style catalog. A playful work need not be cute; a quiet work need not be pastel; a practical work need not be playful.
- Exercise creative autonomy within the brief. Explain consequential choices in the handoff. Ask before changing official
  identity, the original experience, a protected maintainer-owned decision, or another project's approval boundary. Ordinary
  stylistic exploration does not require permission. Keep experiments isolated from protected content.

## Choose references and playbooks by surface

| Surface | Reference and approach | Open |
|---|---|---|
| Osaka herself, in any medium: model, face, pose, clip, reaction, script, voice | Her temperament, timing and anti-patterns; the game's own model, faces and clips | [Osaka](character-osaka.md), then the medium's row below |
| Official marks and established brand kit | Current masters, tokens and the specifications in BRAND.md | [Graphics](graphics.md) |
| Illustration, editorial, promotion, screenshots, video | Subject, destination, relevant visual or cultural references; current family if extending it | [Graphics](graphics.md) |
| HUD, menus, launcher, web | Shipped UI, real tasks and target conventions; brand HUD sheets are concepts | [Interfaces](interfaces.md) |
| Room, actor, props, textures, garments, animation | Comparable imported asset or game capture; intended fidelity mode | [Game assets](game-assets.md) |
| Cues, ambience, music, sonic identity | Surrounding scene and comparable cues; use the role and brief rather than visual brand tokens | [Audio](audio.md) |
| Copy, narrative, labels, captions and technical prose | Reader, neighboring text and verified facts; creative intention where applicable | `openosaka-writing` |

Open only the playbooks relevant to the work. Invoke `openosaka-writing` for text people read; this skill owns the artistic
brief and the writing skill owns voice, editorial rules and factual accuracy.

[DESIGN.md](../../../DESIGN.md) records the marks and the menu as they are, and its "Room to invent" says what to keep, what
to reuse and what is open. Treat its colors, shapes and layouts as a starting point for new work, not as the full
vocabulary. Update it in the same change as the menu's tokens or components. Use
`assets/brand/tokens.json` and `assets/brand/BRAND.md` when available for brand artwork and the values DESIGN.md leaves out.
In a clone without them, use the published [README images](../../../README.md) and
[brand exports](../../../assets/brand/) for visual comparison. Observations from exports are references, not exact
specifications. Obtain a required unavailable master or token rather than reconstructing an official value from pixels.
Lack of local brand masters does not prevent unrelated creative work.

## Produce and verify

Work through the supported destination pipeline. Use imported content and isolated scratch work for experiments; keep the
original, imported base and built mod layers untouched. Do not change what the `original` preset plays without the project's
explicit approval. Resolve rights for release inputs, including fonts, samples, footage and generated material. Access to an
imported file does not grant redistribution rights. An approved departure is specific to its brief, not a change to brand rules.

Verify in the destination at the intended scale, scene or playback context. Compare with the closest relevant reference or
prior version under matched conditions where appropriate. Check that the idea reads without explanation, that decorative
choices have a purpose, and that novelty does not undermine the intended task or experience. Check the medium-specific edge
cases. File validation and visual, listening or interaction verification are separate checks.

Deliver the requested export, editable source or reproducible inputs where applicable, provenance for third-party inputs, and
preview or check results. State what could not be seen, heard or exercised. Keep the process lightweight when the task is small.
