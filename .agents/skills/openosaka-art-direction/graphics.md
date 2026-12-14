# Graphics and motion

## Art direction

Decide what the image is about before choosing its visual language. Osaka's world can be expressed through the
established sticker artwork, an everyday observation, an illustration, an invented commercial object, a typographic
composition or an entirely different idea. Do not reduce the project's personality to familiar motifs.

- For an official mark or a member of an existing graphic family, preserve the system's construction, optical rhythm,
  color roles and continuity. Use the appropriate master. For an independent piece, use an official mark only if the
  piece needs identification; the rest of the composition may have its own palette, type and technique.
- Choose an organizing idea that comes from the subject: a mail-order item might suggest a catalog, a scene at night
  might suggest an atmospheric painting, a celebration might invite exuberant lettering or a collage. These are examples,
  not assignments of a style to each subject. An unexpected treatment is welcome when it improves the result.
- Make hierarchy, silhouette, rhythm, scale and negative space work before adding ornament. Intentional asymmetry,
  irregular lettering, texture, hard or soft light, dimensionality and surprising color are tools, not requirements.
  Avoid generic retro effects, gratuitous Japanese lettering and automatic repetition of stars, dots or sticker borders.
- For motion, decide whether the moment calls for quiet observation, a visual joke, an energetic performance or a functional
  transition. Use timing, holds, contrast and follow-through to express that intention; not every element needs to move.
- Consider how the piece sits alongside its neighbors, without requiring every piece to share their layout. At the intended
  size, check whether the subject and its intended mood survive without explanation or brand ornament.

## Production and verification

- For a logo, icon or lockup, select the existing full, compact, small or monochrome cut. Use `logo-design` for an authorized new mark or redesign. Reuse the current brand build when changing generated brand assets; verify its inputs instead of painting over its PNGs. For illustrations and item art, start with a silhouette, value thumbnail or another sketch that tests the idea. Refine the hierarchy and optical spacing at delivery size before adding detail.
- Draw simple geometry as vector paths and paint organic detail as raster when it reads better. Hand-draw a small unique shape; use a generator for repeated geometry, shared tokens or matched exports. Give SVGs a [viewBox](https://www.w3.org/TR/SVG2/coords.html#ViewBoxAttribute), preserve the intended aspect ratio, and keep the export independent of missing fonts or external files. For logo masters, follow the guide's filled-path construction. Retain editable type in the source when the delivery requires outlines.
- For README or promotional frames presented as gameplay, capture the real renderer; [the README](../../../README.md) explicitly says its frames are unretouched. Put captions and brand framing outside the frame rather than painting over it. For a paired day/night presentation, keep camera, beat, crop and layout matched. Use `openosaka-readme-feature-image` when available for that capture/build workflow.
- For video or motion where timing is a creative decision, cut a timing sketch before animating: establish the subject, show the change and let the result read. Preserve the shot and event timing when checking variants. Keep an alternative to meaningful speech or sound in the delivery when relevant. Label composited concept art or generated imagery when it could be mistaken for footage or a promised feature.
- Verify the exported image in its destination and at its smallest delivery size. Inspect the actual light/dark or photographic backgrounds it will sit on, and transparency if relevant. For icons, look for merging gaps and lost silhouettes; for SVG, render with the target renderer and check clipping, seams and absent glyphs. For video, watch the export at playback speed and inspect the poster frame and captions.
