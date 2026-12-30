# Sounds

A mod replaces a sound effect or the ending music, or plays an extra sound when something happens in the game. For
example, `sounds/HELI2.wav` in your mod replaces the sound of the body blade.

Sounds go in `sounds/`. The file name (without the extension) is the name of the sound, and a mod replaces a sound of
the base content by using its name: `sounds/HELI2.wav` replaces `sounds/HELI2`. Opus is a compressed audio format; the game
plays Ogg Opus. Accepted files:

| File | What happens |
|---|---|
| `.wav` | Read by a strict WAV parser, resampled to 48 kHz and encoded as Ogg Opus. |
| `.opus` | Ogg Opus. It is validated with the game's own Opus loader and copied unchanged. |

Anything else (MP3, FLAC, Ogg Vorbis, ...) is refused with a message that tells you to convert it to WAV or Opus.

## WAV rules

- Format: PCM with 8, 16, 24 or 32 bits, or IEEE float with 32 bits. The "extensible" WAV header is accepted when it
  wraps one of those.
- 1 or 2 channels (mono or stereo). More channels are refused.
- Sample rate from 1 to 192 000 Hz.
- At most 10 minutes. The duration is checked from the header before any sample is read.
- At least one sample. A file whose `data` chunk is cut short is refused as truncated.
- Extra chunks (`LIST`, `fact`, `cue `, ...) are skipped.

The audio is converted to 16-bit, resampled to 48 kHz (the rate the game plays at) and encoded as Ogg Opus at
64 kbps for mono and 128 kbps for stereo, the same way the original's sounds were encoded when the content was
imported. The game decodes Opus at 48 kHz, so providing a 48 kHz source avoids a resampling step.

An `.opus` file you provide must decode with the game's loader, contain samples, and be at most 10 minutes long.

## The sounds the game needs

The base content has 25 sounds: 24 effect sounds and the ending music. A mod can replace these sounds; if a
replacement fails to load, the game reports it on stderr and uses the sound of the layer below instead of stopping.
To play a separate effect when something happens, declare an [audio event](#event-sounds).

| Sound (`sounds/<name>`) | Played by cue |
|---|---|
| `AZU_005` | `tvJingle` |
| `REGISTER` | `tvRegi` |
| `CHIME000` | `chime` |
| `S_001` | `lightSaber` |
| `ESP_001` | `teleporterIn` |
| `ESP_000` | `teleporterOut` |
| `CONGA1`, `CONGA3B`, `CONGA4`, `CONGA2` | `conga0` to `conga3` |
| `OTAMA` | `otama` |
| `HELI2` | `bodyBlade` |
| `LF001_EL` | `doorOut` |
| `LF010_EL` | `doorIn` |
| `KO`, `GA` | `chair0`, `chair1` |
| `ZABAR`, `PITYA_1`, `PITYA_2`, `HANAUTA_1` | `furo0` to `furo3` |
| `KETTEI` | `kettei` |
| `CANSEL` | `cancel` |
| `OPEN` | `open` |
| `BAKUHATU` | `tvBroken` |
| `ED_MIX_MASTER` | the ending music (131 s, stereo) |

The ending music is decoded in the background when the ending starts. A replacement may be up to 10 minutes long, like
any other sound.

## Event sounds

Put a sound of at most ten seconds in `sounds/` and declare it in a Luau file under `rules/`. The `sound` field is
the exact path inside `sounds/`, without its extension. For example, with `id = "stand-tap"` and `sounds/tap.wav`:

```lua
data:extend {
  { type = "audio_event", name = "stand-tap:tap", sound = "tap", trigger = "action-start", action = "stand" },
}
```

The `trigger` field selects when it plays. Action and item names are case-sensitive.

- `action-start`, with `action`.
- `decor-cycle`, with a qualified `decor` name (`<mod-id>:<slug>`) and `clip` slug. It fires when the visible decoration
  selects that clip.
- `shop-offer` and `shop-purchase`, with `item`.
- `item-worn`, with an accessory or clothing `item`.
- `item-shown`, with a room-object `item`.
- `poke`: the player clicks her without dragging, or, with `node`, the object of that name
  ([what gets the click](Rules.md#reactions)).
- `manual`, with no selector fields. Queue it in a script with `a.sound("stand-tap:tap")`.

Every trigger but `manual` takes a `when`, a condition like a decoration's (see [Rules](Rules.md)): it is read at the
moment the event happens, and a false answer plays nothing. A click on the TV that is heard only at night:

```lua
data:extend {
  { type = "audio_event", name = "my-mod:tv", sound = "tap", trigger = "poke", node = "tvRoot",
    when = function(f) return f.hour >= 20 end },
}
```

To play a sound at a point inside a clip, call a manual event from a
[marker script](Animations.md#animation-markers).

The same selectors, except `manual`, start a [reaction](Rules.md#reactions), which runs a script instead of playing a
sound.

Event sounds play alongside stock cues. Use the [sound recipe](Asset-Recipes.md#make-an-effect-and-play-it-on-an-event)
to install a starter and check when it plays.

## Looping ambience

An `ambience` is a sound that plays over and over, such as rain on the window or a clock, while its `when` holds (always
without one):

```lua
data:extend {
  { type = "ambience", name = "rain:evening", sound = "rain", when = function(f) return f.hour >= 18 end },
}
```

- The `sound` is a file of `sounds/`, played from start to end and again, so make its end meet its start. It may be as
  long as any sound. The build refuses a name that no sound has exactly, and the ending music.
- The condition is read after every update, like a decoration's (see [Rules](Rules.md)): it draws nothing from the game,
  and `f.option` lets the player turn the sound off.
- The loop mixes with every other sound, holds still while the game is paused and follows the volume. `world_state`
  lists the loops that play under `ambiences`.

## Example

`sounds/HELI2.wav`: a mono, 22 050 Hz, 16-bit WAV of half a second. `mod build` converts it to a 48 kHz Opus sound
that replaces the `bodyBlade` cue. This is the sound half of the `sound-texture` example ([Example-Mods](Example-Mods.md)).

## Level warnings

`mod build`, `mod add` and `mod build --check` measure each sound of the mod and warn, without refusing it:

- `clips`: a WAV source stays flat at full scale for more than three samples in a row, as audio pushed past the limit
  does. Lower it in your editor (a peak of -1 dB leaves room for the conversion) and export it again. An `.opus` file
  is not checked for this.
- `far louder than the sound it replaces`: the loudest 400 ms of the replacement are more than 6 dB above those of the
  base sound of that name.
- `far louder than the loudest imported effect`: for a new sound, more than 3 dB above the loudest of the base effects
  (the ending music does not count).

The level is the average power over that stretch, in dB below full scale, so a short click counts for less than a tone
with the same peak. A build without warnings does not say the sound suits the game: listen to it where it plays.

## Messages you may see

```text
sounds/HELI2.wav: truncated WAV: `data` declares 88200 bytes, but only 956 are present
sample rate 0 Hz: use a rate from 1 to 192000 Hz
3 channels: only mono and stereo are supported
sound duration 700.0 s exceeds the 10-minute limit
```

See [Troubleshooting](Troubleshooting.md) for what to do with refusals.
