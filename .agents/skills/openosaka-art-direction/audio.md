# Sound design and music

## Listening for character

OpenOsaka has no mandatory genre, instrument palette or sonic equivalent of the official visual tokens. Its personality
can emerge from intimate room sounds, a peculiar little melodic phrase, the timing of a joke, a deliberately exuberant
commercial jingle or the space between sounds. Choose a sonic language for the scene rather than adding a nostalgic effect.

- Identify the role of the sound: information, physical presence, atmosphere, performance or a memorable moment.
  An interface cue should communicate promptly; a room loop should coexist with everyday listening; a fictional TV
  commercial may be much more conspicuous. Silence or a restrained sound can be the strongest choice.
- Use instrumentation, harmony, rhythm, register, timbre, dynamics and spatial character to serve that role.
  Acoustic foley, synthesis, orchestration, chiptune, contemporary production and other approaches are all available.
  Do not prescribe lo-fi noise, high-pitched cuteness or retro game sounds just because of the project's heritage.
- Distinguish faithful restoration, world-compatible extension and deliberate reinterpretation for in-game sound.
  Preserve timing, meaning and the relevant acoustic character for fidelity work. A new track may explore an entirely
  different musical language when the brief supports it. Do not imitate a specific copyrighted melody to evoke a period.
- Consider the desktop-wallpaper listening context, repetition, overlaps and the user's ability to leave audio on for
  long periods. Use variation, restraint or a more expressive cue according to its frequency and narrative purpose.
  For a sonic logo or theme, define its function and test a distinct musical or timbral idea before committing to a style.

## Production and verification

1. Spot the sound against the scene: what triggers it, what it tells the listener, where the accent falls, how often it repeats, and what plays around it. Compare nearby cues from imported content in that context when available and relevant to the brief. Treat a selection cue, a TV shop jingle, room ambience and ending music as different jobs. Preserve cue timing and meaning for replacements unless the brief changes them.
2. Record original foley for a physical source, synthesize a controllable tonal cue, or compose and record when a melody or progression is the point. Choose and clear samples before mixing them in. Sketch timbre and duration against the scene; shape attack and tail around the action. Keep a lossless master. For repetition, audition the actual cadence and spend variation on cues that become tiring. Keep any variant selection within the supported presentation path.
3. Audition variants at matched perceived level, then check the chosen cue at its actual mix level alongside neighbors and common overlaps. Check quiet playback and mono when relevant. Listen through the repeat transition when looping is supported; confirm the target honors the intended looping behavior. After encoding, recheck transients, noise, joins and clipping. Use [BS.1770](https://www.itu.int/rec/R-REC-BS.1770) metering for loudness and true peak where useful; set the level from the host mix and use case rather than a universal LUFS target.
4. For game delivery, use [Sounds](../../../docs/modding/Sounds.md) for formats and cue slots, and the [event-sound recipe](../../../docs/modding/Asset-Recipes.md#make-an-effect-and-play-it-on-an-event) for timing evidence. A trace proves the trigger, not the audio heard. Listen to playback of the built export in the game with sound enabled. Check that important feedback still works with sound off where it conveys a state. Deliver source or stems when applicable and disclose any missing listening check.
