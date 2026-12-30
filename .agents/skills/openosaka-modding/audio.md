# Audio

Read [`Sounds.md`](../../../docs/modding/Sounds.md), [Animation cue nodes](../../../docs/modding/Animations.md#sound-cues) and [Luau audio events](../../../docs/modding/Rules.md#actions-faces-and-audio-events).

- Hear and measure the original before replacing it: `openosaka mod export sounds/<name> <file.wav>`. Keep exports out of the package: they derive from the original game.
- `mod build --check` warns about a WAV that clips and about a sound far above the level of the one it replaces (or of every imported effect, for a new sound). Fix the source; see [level warnings](../../../docs/modding/Sounds.md#level-warnings).
- Replace a stock sound or ending music in `sounds/` at its existing logical name. Use `cue` to retarget a dispatch key
  and `sound_cue` or `sound_element` for scene traversal and gating. Keep required sounds and cue nodes when replacing
  an asset that carries them.
- Register a qualified `audio_event` in `rules/` and put its clip in `sounds/`. Bind it to a selector or queue a
  manual event with `a.sound(name)`. Check the selector fields and case-sensitive references against the guide.
- For a sound that keeps going (rain, a fridge hum), declare an [`ambience`](../../../docs/modding/Sounds.md#looping-ambience) naming a sound effect exactly, with a seamless loop and a quiet level, a `fade` where it would cut in or out, and an `option` to turn it off. `world_state`'s `ambiences` proves its condition; listen to the seam and to it under the stock cues.
- For a sound tied to a movement inside a clip, call a manual event from an
  [animation marker script](../../../docs/modding/Animations.md#animation-markers). Verify the crossing against the
  movement itself and check that it repeats with the clip.
- Verify the actual trigger and check that coincident events do not mask a stock cue or one another.

Trace the trigger and playback event, then listen in an audio-enabled game run to check level, timing and repetition. A debug trace proves dispatch, not audible output.
