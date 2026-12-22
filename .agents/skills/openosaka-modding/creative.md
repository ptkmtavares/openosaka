# Comedy and tone

Read this before designing a new behaviour, animation or sound. `skill://openosaka-art-direction` sets the general approach; this topic covers how a moment with Osaka plays.

## What a moment needs

A moment reads when the viewer can follow what she meant to do and then see how it went. Give each beat time:

1. **Notice.** Something catches her: a sound, an object, a thought. She does not react on the same instant.
2. **Attempt.** She goes and does the thing, plainly and with confidence.
3. **Turn.** It goes a little wrong, or she does something no one else would.
4. **Pause.** She stays with it. This beat carries the joke, so do not fill it with sound or movement.
5. **Reaction and exit.** A small one, then she returns to her day.

Hold a pose or a face with `a.emit("wait", "<ms>t")` or `a.emit("stand", "<ms>t")`, and change the face on the beat rather than at the start of the clip. A gag that needs words to be understood usually needs a clearer attempt or a longer pause.

## Motion

- Nothing moves by itself. A prop moves because she holds, pushes or drops it, and it leaves her hand where the hand is.
- She does not sit, lean or stand on empty space. Check feet, seat and hands against the floor and furniture in a continuous capture, at the camera the player sees.
- Judge the motion at game speed. A good still says nothing about the arc into it or out of it.
- When a motion cannot look natural with the joints and props available, change the idea.

## Place in her day

- A new idea is its own event with its own odds. Do not hang a chance of something else on a behaviour the player already knows.
- Add, do not replace: the built-in animations and lines of behaviour keep playing as often as before.
- A rare moment stays good longer. State the odds and how often that is in play time, and check that the conditions can be true.
- Some moments may depend on what she owns, the hour or what she just did. A moment that can happen at any time should not look tied to one.

## Sound

- A sound that repeats must stay pleasant on the twentieth hearing: short, soft, no sharp attack, no long tail.
- Keep the character of the room and the imported cues, with one detail of your own. Silence is a valid choice.
- Listen to it in the game. Level meters and traces do not say whether it is tiring.

## Before handing over

- Check what an asset really is before building on its name.
- Show the moment running, not only stills: a command or a short video that plays every case.
- Say what was not watched or heard.
