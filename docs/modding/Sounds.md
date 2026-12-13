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
Supplementary sounds attached to events are described in "Event sounds (API 2)" below.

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

## Event sounds (API 2)

An event sound plays when something happens, for example when the actor starts an action. Run
`openosaka mod init ID DIRECTORY --template sound-event` to create a starting example.

Put a short sound at `sounds/openosaka-mod/<id>/<sound>.wav` or `.opus` and a binding at
`sound-events/<slug>.toml`. The sound must be at most 10 seconds after conversion. For example:

```toml
event = "action-start"
action = "stand"
sound = "tap"
```

The `event` key selects what triggers the sound. Action and item names are case-sensitive. The selectors are:

- `action-start`, with `action`.
- `action-frame`, with `action` and a positive `frame` below the clip's period. It supports clip and wrapper actions and
  fires at most once per activation.
- `decor-cycle`, with same-pack `decor` and `clip` slugs. It fires when that visible decoration selects the named
  variant.
- `shop-offer` and `shop-purchase`, with `item`.
- `item-worn`, with an accessory or clothing `item`.
- `item-shown`, with a room-object `item`.

Bindings (the `.toml` files) play alongside stock cues; they do not replace them. When several enabled packs bind the same selector,
the last pack in load order wins. A pack can contain at most 32 bindings.

API 4 also supports [named Luau audio events](Rules.md#actions-faces-and-audio-events). These use the same effect
length limit and can observe these selectors or be queued explicitly with `a.sound(name)`.

## Example

`sounds/HELI2.wav`: a mono, 22 050 Hz, 16-bit WAV of half a second. `mod build` converts it to a 48 kHz Opus sound
that replaces the `bodyBlade` cue. This is the sound half of the `sound-texture` example ([Example-Mods](Example-Mods.md)).

## Messages you may see

```text
sounds/HELI2.wav: truncated WAV: `data` declares 88200 bytes, but only 956 are present
sample rate 0 Hz: use a rate from 1 to 192000 Hz
3 channels: only mono and stereo are supported
sound duration 700.0 s exceeds the 10-minute limit
```

See [Troubleshooting](Troubleshooting.md) for what to do with refusals.
