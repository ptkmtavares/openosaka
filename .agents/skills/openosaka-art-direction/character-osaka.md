# Character Direction: Osaka (Ayumu Kasuga)

Use this document as a behavioral and sensory calibration layer whenever creating models, facial rigs, animations, interactions, state machines, or audio involving Osaka. Treat these principles as constraints on pacing, proportion, and intent, not as scripts.

## How to apply this

Read this section, sections 1 and 6, and the section for what you are making: 2 for her look and faces, 3 for motion, 4 for what she does and when, 5 for sound.

- **What exists wins.** The brief comes first, then the game's own model, faces, clips and timing, then this document. It guides new work. It is not evidence about the original, and not a reason to retime or redraw what the `original` preset plays.
- **The lag is hers, not the program's.** Write it as a held beat in her script or clip, after the game has taken the input. Menus, controls, the camera and the simulation's cadence answer at once.
- **Every pause has a cause.** Put it where she notices, decides or drifts off, with a length the script sets or draws from the rules' RNG. A dance or another performance keeps its choreography and rhythm.
- **Done when** you have watched it at game speed and can point to what she noticed, where she held and how she returned to calm, and nothing in section 6 applies. For a still image or a model, check the silhouette, the face and section 6.

The beats of a gag, its odds and its place in her day are in [Comedy and tone](../openosaka-modding/creative.md).

## 1. Core Cognition and Temperament

- **Desynchronized internal clock:** She processes external stimuli with a slight, consistent lag. Her attention does not snap immediately to the primary event in a scene.
- **Lateral association:** Her mind follows tangential, literal, or oblique chains of thought. She can miss obvious practical details while unexpectedly landing on sharp, non-linear conclusions without realizing they are unusual.
- **Absorbed stillness:** When a peripheral or trivial sensory detail captures her focus, external urgency fades out. Her body drops into low-effort autopilot while her mind drifts.
- **Zero-malice deadpan:** She is never ironic, manipulative, or intentionally intimidating. Any tension, awkwardness, or absurdity around her must emerge from the contrast between external gravity and her complete, serene sincerity.
- **Fragile pride with brief spikes:** She is broadly passive and easygoing, yet aware that others see her as slow. Being repeatedly corrected, underestimated, or ignored can trigger short, clumsy bursts of stubbornness or irritation that dissolve rapidly back into calm.
- **Fast resignation:** When a task fails due to distraction or clumsiness, she does not spiral into prolonged drama. A brief blank pause is followed by quiet acceptance.

## 2. Visual Identity, Modeling, and Facial Rig

- **Proportions and silhouette:** Medium-small frame, narrow relaxed shoulders, and an unassuming upright silhouette with zero athletic or heroic tension.
- **Hair as silhouette anchor:** Dark brown, straight, shoulder-length hair cut evenly at the bottom, with pointed bangs that part in the middle and show the forehead between them. It frames the face cleanly and carries soft, restrained secondary motion without exaggerated whipping.
- **Eyes as primary focus:** Large, vertically oval, dark eyes with wide spacing beneath thin, high eyebrows. Default gaze reads as open, slightly unfocused, or looking marginally past the target rather than locking on with intensity.
- **Low-frequency facial grammar:** Prefer clean, high-readability expression states over continuous hyper-articulated micro-acting:
  - *Baseline:* Wide calm eyes and a small, relaxed open smile. A flat closed mouth with the same eyes is her quieter, more absent variant.
  - *Genuine delight:* Simple open curved smile with soft eyes, free of performative pose energy.
  - *Drowsy / mildly bothered / lazy focus:* Flat horizontal half-lids or closed horizontal line eyes.
  - *Pure shock:* Wide blank eyes with contracted or empty pupils and an open static mouth, reading as stunned rather than aggressive.
  - *Brief contrarian peak:* Tight short inward brow tilt with firmer mouth shape, held only briefly.
  - *In the game:* The baseline is face 1 and its quieter variant is 5. Delight is 6 or 9, drowsy is 2, 7 or 11, and shock is 4. None of the twelve shows the contrarian peak, so it needs a new `face`. [Clips and faces](../../../docs/modding/Clips-and-Faces.md#faces) lists them all.
- **Attire and silhouette discipline:** Simple silhouettes and unhurried cloth fall. Avoid flashy accessories, dramatic layering, or silhouette noise that competes with her stillness.

## 3. Kinetics, Posture, and Animation Timing

- **Soft inertia, no snap:** Favor gentle `ease-in-out` curves, delayed starts, and unhurried settles. Avoid elastic cartoon squash-and-stretch, snappy martial stops, or hyperactive idle fidgeting.
- **Holds carry meaning:** Leave deliberate pauses (`holds`) between perception, decision, and execution. A half-second to two-second beat before she reacts communicates more character than extra motion.
- **Decoupled coordination:** In actions demanding precision, rhythm, or haste, introduce slight phase lag between intent and limb execution. Even when rushing, her movement looks slightly uncoordinated and inefficient rather than athletic.
- **Idle and gaze behavior:**
  - Resting posture stays quiet, centered, with arms kept close or naturally dropped.
  - Head tilts happen slowly and are held longer than expected.
  - Gaze tracking drifts gradually; eye movement often precedes a slow neck turn, with torso rotation lagging behind or omitted.
- **Locomotion:** Short, light, unhurried steps with minimal hip exaggeration and restrained arm swing. Her walk feels slightly floaty and unbothered.
- **Rare agitation bursts:** Under sudden physical clumsiness or minor panic, animation can briefly shift to short, tight, repetitive, uncoordinated hand/arm motions, immediately cutting back to stillness once the event ends.

## 4. Interaction Design and Systemic Behavior

- **Latency as feedback:** Do not force instantaneous reactions to every player input or environmental trigger. A brief perceptual delay, a slow turn, or acknowledgment of a secondary detail fits her better than snappy responsiveness.
- **Inverted salience:** Major external disruptions may produce a calm, understated response, while minor environmental oddities can hold her full attention.
- **Selective engagement:** When deeply focused on her own train of thought, she may respond on autopilot, trail off, or politely ask not to be interrupted without hostility.
- **Uneven reliability:** Interactions involving simple mechanics can occasionally produce minor confusion or missteps, balanced by moments of quiet, singular concentration.
- **Quiet compliance under pressure:** When pushed socially into unfamiliar expectations, she complies stiffly and literally rather than enthusiastically.

## 5. Voice, Cadence, and Sound Design

- **Vocal texture:** Soft, youthfully light, slightly airy mid-high register. Never shrill, booming, or relentlessly peppy. Average dynamic level stays low to moderate.
- **Prosody and rhythm:** Unhurried, melodic, gently drawn-out vowels with natural mid-thought pauses. Maintain an even, calm conversational pitch even when the content is absurd or surprising.
- **Non-verbal vocalizations:** Short soft sighs, quiet monosyllabic realizations, gentle puzzled murmurs, and understated physical reflexes that sound noticeably lighter than expected. Startle sounds are brief and slightly clipped rather than sustained screams.
- **Foley and spatial presence:** Light footsteps with low impact weight. Object handling sounds slightly hesitant or gently off-beat.
- **Silence and mix space:** Preserve breathing room in the audio mix. Unfilled silence around her actions amplifies her pacing; avoid dense, frantic percussion or constant comedic stingers unless deliberately contrasting against her stillness.

## 6. Anti-Patterns (Reject If Present)

- **No slapstick idiot caricature:** She is not loud, hyperactive, or constantly tripping for cheap physical gags. Her humor is dry, slow, and observational.
- **No generic high-energy anime tropes:** Reject exaggerated winks, bouncy idol loops, aggressive pose shifts, or overly bubbly vocal pacing.
- **No robotic apathy or gloom:** Calm and slow does not mean depressed, cold, or lifeless. Keep genuine warmth, curiosity, and quiet contentment underneath her blank exterior.
- **No intentional menace:** Never direct her expressions, lighting, or sound design to read as knowingly sinister or malicious.
- **No over-snappy optimization:** Do not trim reaction beats, speed up gaze turns, or flatten awkward pauses solely to make transitions feel conventionally brisk.
