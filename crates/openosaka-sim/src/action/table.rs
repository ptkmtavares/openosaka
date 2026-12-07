//! The action scripts of expansion `00445990` as data: key -> [`Step`]s. [`run`] interprets them; a script lists its
//! commands, walks and RNG draws in the order the original performs them.
use super::{Arm, Blend, Cond, FACE_COMMAND, LAST, Layer, NonZeroU16, Params, Step, Target};

/// `FCOMPS 0.1` literal (binary32 `0x3dcccccd`): the `box03` branch, the third `furo` test, the first `kotatsu` arm.
const P10: f32 = 0.1;
/// `FCOMPS 0.4` literal (binary32 `0x3ecccccd`): the first `roll` arm.
const P40: f32 = 0.4;
/// `FCOMPS 0.5` literal (binary32 `0x3f000000`).
const P50: f32 = 0.5;
/// `FCOMPS 0.7` literal (binary32 `0x3f333333`).
const P70: f32 = 0.7;
/// `FCOMPS 0.8` literal (binary32 `0x3f4ccccd`).
const P80: f32 = 0.8;
/// `FCOMPS 0.9` literal (binary32 `0x3f666666`): the `segway` body choice.
const P90: f32 = 0.9;

/// Face 4: eyes of plain white circles and a small round mouth. No clip selects it. Source: the face textures
/// `OSAKA_FACE_1..12` rendered on the actor.
const FACE_ASTONISHED: f32 = 4.0;
/// Face 10: open eyes and a cat's "w" mouth. No clip selects it. Source: the face textures `OSAKA_FACE_1..12` rendered on
/// the actor.
const FACE_CAT_SMILE: f32 = 10.0;
/// Face 12: eyes ">" "<", an open mouth and the upper face in shadow. No clip selects it. Source: the face textures
/// `OSAKA_FACE_1..12` rendered on the actor.
const FACE_GLOOM: f32 = 12.0;
/// Milliseconds into `chairRide01` at which the face for the chair's fall starts, a little before the chair leaves upright
/// (frame 580 at 60 per second). Source: the `chair` rotation track of `osakaChairRide01`, which leaves 0 at frame 600.
const CHAIR_TIPS_MS: f32 = 9667.0;
/// Milliseconds from the face cue at frame 580 until the chair reaches the floor at frame 690.
/// Source: the `chair` rotation track of `osakaChairRide01`, which reaches its lowest at frame 690.
const CHAIR_FALL_MS: f32 = 1833.0;
/// Milliseconds into `chairRide01` at which the chair lies on the floor. Source: `CHAIR_TIPS_MS` plus `CHAIR_FALL_MS`.
const CHAIR_LANDS_MS: f32 = CHAIR_TIPS_MS + CHAIR_FALL_MS;
/// Milliseconds into `teleporter01` at which she appears again, five times (frames 189, 374, 529, 719 and 1179 at 60 per
/// second). Source: the `ESP_000` sound cues of `osakaTeleporter01`; the first is also the one of `osakaTeleporter00`.
const TELEPORT_ARRIVALS_MS: [f32; 5] = [3150.0, 6233.0, 8817.0, 11983.0, 19650.0];

/// The draw is below `chance`.
const fn below(chance: f32) -> Cond {
    Cond::Below(chance as f64)
}

/// The draw is at or above `chance`.
const fn at_least(chance: f32) -> Cond {
    Cond::AtLeast(chance as f64)
}

/// The draw is below the named gate of the ruleset.
const fn below_gate(gate: &'static str) -> Cond {
    Cond::BelowGate(gate)
}

/// The draw is at or above the named gate of the ruleset.
const fn at_least_gate(gate: &'static str) -> Cond {
    Cond::AtLeastGate(gate)
}

/// Every other draw: the last arm of a choice.
const OTHERWISE: Cond = Cond::Always;

const fn arm(when: Cond, then: &'static [Step]) -> Arm {
    Arm { when, then }
}

/// A command without parameters.
const fn cue(name: &'static str) -> Step {
    Step::Emit(name, Params::NONE)
}

/// A command with literal text tokens.
const fn emit(name: &'static str, params: &[&'static str]) -> Step {
    Step::Emit(name, Params::words(params))
}

/// The steps only when the OpenOsaka layer is played; the original has none there.
const fn hidden(steps: &'static [Step]) -> Step {
    Step::IfLayer(Layer::OpenOsaka, steps, &[])
}

/// A command with literal float parameters.
const fn floats(name: &'static str, values: &[f32]) -> Step {
    Step::Emit(name, Params::floats(values))
}

/// With hidden content, the `face` cue `[delay in ms, (face, ms)..]` when one draw is below the named gate. The draw is
/// made only with hidden content, so the original's stream is the same without it.
macro_rules! face_chance {
    ($gate:expr, [$($value:expr),+ $(,)?]) => {
        hidden(&[Step::Draw(&[arm(below_gate($gate), &[floats(FACE_COMMAND, &[$($value),+])])])])
    };
}

/// A walk to a literal room position.
const fn walk(x: f32, z: f32, blend: Blend) -> Step {
    Step::Walk(Target::At(x, z), blend)
}

/// A walk to a fresh random destination (X draw, then Z draw).
const fn walk_drawn(blend: Blend) -> Step {
    Step::Walk(Target::Drawn, blend)
}

/// A walk to the stored origin of a registered action object.
const fn walk_to(object: &'static str, blend: Blend) -> Step {
    Step::Walk(Target::Origin(object), blend)
}

/// A command whose parameter is a raw draw modulo `modulus`, plus `offset`; `modulus` must not be zero (a zero is a
/// build error: the table is evaluated at compile time).
#[expect(clippy::panic, reason = "evaluated at compile time: a zero modulus in the table is a build error")]
const fn rolled(name: &'static str, modulus: u16, offset: i32) -> Step {
    match NonZeroU16::new(modulus) {
        Some(modulus) => Step::Rolled(name, modulus, offset),
        None => panic!("a rolled step needs a nonzero modulus"),
    }
}

/// `blend 0 <frames>` as one step.
const BLEND_10: Step = floats("blend", &[0.0, 10.0]);
const BLEND_15: Step = floats("blend", &[0.0, 15.0]);
const BLEND_20: Step = floats("blend", &[0.0, 20.0]);
const BLEND_30: Step = floats("blend", &[0.0, 30.0]);
const BLEND_40: Step = floats("blend", &[0.0, 40.0]);
const BLEND_50: Step = floats("blend", &[0.0, 50.0]);

/// `eat` and `furo` (body `0044a610`) leave through the door first ...
const GO_OUT: &[Step] =
    &[walk_to("doorOut00", Blend::Both), cue("doorOut00"), emit("roomOut", &["out"]), cue("doorIn00")];
/// ... and come back the same way.
const COME_BACK: &[Step] = &[cue("doorOut00"), emit("roomOut", &["in"]), cue("doorIn00")];

/// `milk` and `iceCream` (shared body) open the refrigerator, take their handle clip, and sit down.
const REIZOUKO_OPEN: &[Step] = &[walk_to("reizoukoOn00", Blend::Both), cue("reizoukoOn00")];
const REIZOUKO_SIT: &[Step] =
    &[cue("reizoukoOn01"), walk(-100.0, 100.0, Blend::Before), walk_to("eatDown00", Blend::After), cue("eatDown00")];

/// `kotatsu` and `papaMakura` (`00449d87`) share the way in and the way out.
const KOTATSU_IN: &[Step] = &[
    walk(-100.0, 100.0, Blend::Before),
    walk_to("kotatsuIn00", Blend::After),
    face_chance!("kotatsu_purr", [2500.0, FACE_CAT_SMILE, 1500.0]),
    cue("kotatsuIn00"),
];
const KOTATSU_OUT: &[Step] =
    &[cue("kotatsuOut00"), walk(-150.0, 0.0, Blend::Before), walk(-150.0, 150.0, Blend::After)];

/// `japanet` and `japanet_ed` (`0044a272`) share the way to the television.
const TV_DOWN: &[Step] = &[walk_to("tvDown00", Blend::Both), cue("tvDown00"), cue("japanet")];

/// `halfsleeping` and `houchou` share the sleepOut prefix.
const SLEEP_OUT: &[Step] =
    &[cue("sleepOut01"), cue("sleepOut05"), cue("sleepOut06"), cue("sleepOut07"), cue("sleepOutL07")];

/// The flypan walk that `otama`, `change` and `houchou` open with and close with.
const KITCHEN_IN: &[Step] = &[walk(150.0, -150.0, Blend::Before), walk(150.0, -400.0, Blend::Neither)];

/// 00445a5e..00445af2
const STAND: &[Step] = &[emit("stand", &["10000t"])];

/// 00445c86..00445d74
const WASH: &[Step] = &[walk_drawn(Blend::Both), cue("washHands00"), emit("washHands01", &["15000t"])];

/// 00445d80..00445e52
const HIJI: &[Step] = &[cue("hiji00"), emit("wait", &["5000t"])];

/// 00445e5e..00445ece
const HECHYO: &[Step] = &[cue("hechyo01")];

/// 00445eda..00446024: FCOMPS 0.7, TEST AH,1.
const SENTI: &[Step] = &[
    Step::Draw(&[
        arm(below(P70), &[face_chance!("senti_gloom", [483.0, FACE_GLOOM, 4000.0]), cue("senti00")]),
        arm(OTHERWISE, &[face_chance!("senti_gloom", [2150.0, FACE_GLOOM, 3750.0]), cue("senti01")]),
    ]),
    emit("wait", &["3000t"]),
];

/// 00445b15..00445c81: below 0.2 takes the monkey pose, else a raw draw modulo three picks the teijin variant.
const DANCE: &[Step] = &[
    walk_drawn(Blend::Both),
    Step::Draw(&[
        arm(
            below_gate("dance_monkey"),
            &[face_chance!("gesture_purr", [0.0, FACE_CAT_SMILE, 10000.0]), emit("monkey", &["10000t"])],
        ),
        arm(OTHERWISE, &[face_chance!("gesture_purr", [0.0, FACE_CAT_SMILE, 10000.0]), rolled("teijin00", 3, 0)]),
    ]),
    emit("stand", &["5000t"]),
];

/// 00446513..00446700: numeric producer 0044c8b0, not action-object target 0044c840.
const BOX: &[Step] = &[
    walk_drawn(Blend::Both),
    cue("box00"),
    emit("box02", &["10"]),
    Step::Draw(&[arm(below(P10), &[cue("box03"), emit("box02", &["3"])]), arm(OTHERWISE, &[cue("box01")])]),
];

/// 00446030..004464df: action-object origin `roll00`, then one branch draw.
const ROLL: &[Step] = &[
    walk_to("roll00", Blend::Both),
    cue("roll00"),
    Step::Draw(&[
        arm(
            below(P40),
            &[
                emit("wait", &["20000t"]),
                cue("roll01"),
                emit("wait", &["5000t"]),
                cue("roll03"),
                emit("wait", &["5000t"]),
                cue("roll04"),
                emit("wait", &["5000t"]),
                cue("roll05"),
            ],
        ),
        arm(
            below(P80),
            &[
                emit("wait", &["5000t"]),
                cue("roll01"),
                emit("wait", &["30000t"]),
                cue("roll03"),
                emit("wait", &["5000t"]),
                cue("roll04"),
                emit("wait", &["5000t"]),
                cue("roll05"),
            ],
        ),
        arm(
            OTHERWISE,
            &[emit("wait", &["5000t"]), cue("roll01"), cue("roll04"), emit("wait", &["20000t"]), cue("roll05")],
        ),
    ]),
];

/// The original's `chair` (00447109..00447401): one draw picks the chair or the ride, a second the chair variant. After
/// `chairRide00` the ride draws once more: below 0.5 it queues `chairRide00` again, below 0.7 `chairRide01`, else
/// nothing. Source: `0044733d`.
const CHAIR: &[Step] = &[Step::Draw(&[
    arm(
        below(P50),
        &[
            walk_to("chairDown00", Blend::Both),
            cue("chairDown00"),
            Step::Draw(&[
                arm(
                    below(P50),
                    &[
                        face_chance!("desk_chair_gloom", [0.0, FACE_GLOOM, 6000.0]),
                        cue("chair02"),
                        floats("chair04", &[3.0]),
                        cue("chair03"),
                    ],
                ),
                arm(OTHERWISE, &[floats("chair01", &[6.0]), cue("chair00")]),
            ]),
            cue("chairUp00"),
        ],
    ),
    arm(
        OTHERWISE,
        &[
            walk_to("chairRideOn00", Blend::Both),
            cue("chairRideOn00"),
            cue("chairRide00"),
            Step::Draw(&[
                arm(below(P50), &[cue("chairRide00")]),
                arm(
                    below(P70),
                    &[
                        face_chance!("chair_fall_face", [CHAIR_TIPS_MS, FACE_ASTONISHED, CHAIR_FALL_MS]),
                        face_chance!("chair_floor_face", [CHAIR_LANDS_MS, FACE_GLOOM, 3000.0]),
                        cue("chairRide01"),
                    ],
                ),
            ]),
            cue("chairRideOff00"),
        ],
    ),
])];

/// Key 0x50d174 (eat), body 0044a610; no RNG.
const EAT: &[Step] = &[Step::Seq(GO_OUT), emit("wait", &["15000t"]), Step::Seq(COME_BACK)];

/// Key 0x50d16c (furo), body 0044a610; consumes one draw at each of four tests.
const FURO: &[Step] = &[
    Step::Seq(GO_OUT),
    emit("wait", &["4000t"]),
    cue("furo00"),
    emit("wait", &["3000t"]),
    Step::Draw(&[arm(below(P50), &[cue("furo01")])]),
    emit("wait", &["5000t"]),
    Step::Draw(&[arm(below(P80), &[cue("furo02")])]),
    emit("wait", &["1000t"]),
    Step::Draw(&[arm(below(P10), &[cue("furo03")])]),
    emit("wait", &["5000t"]),
    Step::Draw(&[arm(below(P50), &[cue("furo00")])]),
    emit("wait", &["3000t"]),
    Step::Seq(COME_BACK),
];

/// Key 0x50bed0 (punchingBag); body from 00447644; FCOMPS 0.5 with TEST AH,1.
const PUNCHING_BAG: &[Step] = &[Step::Draw(&[
    arm(
        below(P50),
        &[
            walk_to("punchingBagP03", Blend::Both),
            cue("punchingBagP03"),
            face_chance!("proud_purr", [2000.0, FACE_CAT_SMILE, 8000.0]),
            cue("punchingBag03"),
            emit("wait", &["20000t"]),
            emit("punchingBag03", &[LAST]),
            BLEND_30,
            cue("punchingBag05"),
        ],
    ),
    arm(OTHERWISE, &[walk_to("punchingBag04", Blend::Both), cue("punchingBag04"), emit("wait", &["10000t"])]),
])];

/// Key 0x50bf14 (bodyBlade); body from 00447847; the literal 0.3 draw chooses the short (`>=`) or numeric (`<`) body.
const BODY_BLADE: &[Step] = &[
    walk_to("bodyBladeHandleP01", Blend::Both),
    cue("bodyBladeHandleP01"),
    cue("bodyBladeHandle01"),
    cue("bodyBladeHandleL01"),
    walk(250.0, 100.0, Blend::Both),
    Step::Draw(&[
        arm(
            at_least_gate("body_blade_extra"),
            &[cue("bodyBlade00"), cue("bodyBlade01"), walk(0.0, 200.0, Blend::Both), cue("bodyBlade01")],
        ),
        arm(
            OTHERWISE,
            &[
                cue("bodyBlade02"),
                floats("bodyBlade03", &[250.0, -100.0]),
                floats("bodyBlade03", &[-200.0, -100.0]),
                floats("bodyBlade03", &[-200.0, 250.0]),
                floats("bodyBlade03", &[250.0, 100.0]),
                face_chance!("proud_purr", [6000.0, FACE_CAT_SMILE, 4000.0]),
                cue("bodyBlade04"),
            ],
        ),
    ]),
    walk_to("bodyBladeReleaseP00", Blend::Both),
    cue("bodyBladeReleaseP00"),
    cue("bodyBladeRelease00"),
];

/// Key 0x50be90 (lightSaber): handle pose, numeric walk (200,200), then the literal 0.5 draw adds one extra leg.
const LIGHT_SABER: &[Step] = &[
    walk_to("lightSaberHandle00", Blend::Both),
    cue("lightSaberHandle00"),
    cue("lightSaberHandleL00"),
    walk(200.0, 200.0, Blend::Both),
    face_chance!("light_saber_startle", [3000.0, FACE_ASTONISHED, 1500.0]),
    cue("lightSaber00"),
    face_chance!("proud_purr", [0.0, FACE_CAT_SMILE, 750.0]),
    emit("lightSaber01", &["10"]),
    BLEND_15,
    cue("lightSaber02"),
    emit("wait", &["10000t"]),
    emit("lightSaber02", &[LAST]),
    Step::Draw(&[arm(
        below(P50),
        &[
            walk(-100.0, 200.0, Blend::Both),
            cue("lightSaber02"),
            emit("wait", &["5000t"]),
            emit("lightSaber02", &[LAST]),
        ],
    )]),
    walk_to("lightSaberReleaseP00", Blend::Both),
    cue("lightSaberReleaseP00"),
    cue("lightSaberRelease00"),
];

/// Key 0x50be14 (bodyVibrator): one draw before the final pulse; no other RNG.
const BODY_VIBRATOR: &[Step] = &[
    walk_to("bodyVibratorOn00", Blend::Both),
    cue("bodyVibratorOn00"),
    emit("bodyVibrator00", &["10"]),
    emit("bodyVibrator01", &["20"]),
    emit("bodyVibrator00", &["10"]),
    Step::Draw(&[arm(below(P50), &[emit("bodyVibrator01", &["10"])])]),
    cue("bodyVibratorOff00"),
];

/// Key 0x50beb0 (bodyVac): handle pose, two numeric (310,30) walks, release pose; no RNG.
const BODY_VAC: &[Step] = &[
    walk_to("bodyVacHandle00", Blend::Both),
    cue("bodyVacHandle00"),
    cue("bodyVacHandleL00"),
    walk(310.0, 30.0, Blend::Before),
    walk_to("bodyVac00", Blend::After),
    cue("bodyVac00"),
    cue("bodyVac01"),
    cue("bodyVac01"),
    cue("bodyVac01"),
    cue("bodyVac02"),
    walk(310.0, 30.0, Blend::Before),
    walk_to("bodyVacReleaseP00", Blend::After),
    cue("bodyVacReleaseP00"),
    cue("bodyVacRelease00"),
];

/// Key 0x50bef0 (domohornWinkle): handle pose, numeric walks around two monkey pulses; no RNG.
const DOMOHORN_WINKLE: &[Step] = &[
    walk_to("domohornHandle00", Blend::Both),
    cue("domohornHandle00"),
    cue("domohornHandleL00"),
    walk(0.0, 200.0, Blend::Both),
    emit("monkey", &["10"]),
    walk(250.0, 100.0, Blend::Both),
    emit("monkey", &["5"]),
    walk_to("domohornReleaseP00", Blend::Both),
    cue("domohornReleaseP00"),
    cue("domohornRelease00"),
];

/// Key 0x50bdf4 (teleporter): the literal 0.7 draw picks teleporter01, or the teleporter00 pair with wait and doorIn00.
const TELEPORTER: &[Step] = &[
    walk_to("teleporterHandle00", Blend::Both),
    cue("teleporterHandle00"),
    cue("teleporterHandleL00"),
    Step::Draw(&[
        arm(
            at_least(P70),
            &[
                walk_to("teleporter01", Blend::Both),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[0], FACE_ASTONISHED, 1000.0]),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[1], FACE_ASTONISHED, 1000.0]),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[2], FACE_ASTONISHED, 1000.0]),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[3], FACE_ASTONISHED, 1000.0]),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[4], FACE_ASTONISHED, 1000.0]),
                cue("teleporter01"),
            ],
        ),
        arm(
            OTHERWISE,
            &[
                walk_to("teleporter00", Blend::Both),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[0], FACE_ASTONISHED, 1000.0]),
                cue("teleporter00"),
                walk_to("teleporter00", Blend::Both),
                face_chance!("teleport_startle", [TELEPORT_ARRIVALS_MS[0], FACE_ASTONISHED, 1000.0]),
                cue("teleporter00"),
                walk_to("teleporter02", Blend::Both),
                cue("teleporter02"),
                emit("wait", &["5000t"]),
                cue("doorIn00"),
            ],
        ),
    ]),
    walk_to("teleporterReleaseP00", Blend::Both),
    cue("teleporterReleaseP00"),
    cue("teleporterRelease00"),
];

/// Key 0x50bd4c (senpuki): on-pose walk, one literal 0.5 draw for the optional senpuki01 pulse.
const SENPUKI: &[Step] = &[
    walk_to("senpukiOn00", Blend::Both),
    cue("senpukiOn00"),
    cue("senpuki00"),
    Step::Draw(&[arm(below(P50), &[cue("senpuki01")])]),
    cue("senpukiOff00"),
];

/// Key 0x50bd30 (milk); the literal draw after eatDown00 picks the variant. The draw is made where the variant
/// is used (nothing between can fail).
const MILK: &[Step] = &[
    Step::Seq(REIZOUKO_OPEN),
    cue("milkHandle00"),
    Step::Seq(REIZOUKO_SIT),
    cue("milk00"),
    cue("milk01"),
    cue("milk01"),
    Step::Draw(&[arm(at_least(P50), &[cue("milk02")]), arm(OTHERWISE, &[emit("wait", &["2000t"]), cue("milk01")])]),
    cue("eatUp00"),
    emit("eaten", &["milk"]),
    cue("milkRelease00"),
    walk(-100.0, 100.0, Blend::Both),
];

/// Key 0x50bcf4 (iceCream); the literal draw after eatDown00 decides the extra `iceCream02` cue.
const ICE_CREAM: &[Step] = &[
    Step::Seq(REIZOUKO_OPEN),
    cue("iceCreamHandle00"),
    Step::Seq(REIZOUKO_SIT),
    face_chance!("ice_cream_purr", [0.0, FACE_CAT_SMILE, 5500.0]),
    cue("iceCream00"),
    cue("iceCream02"),
    face_chance!("ice_cream_freeze", [0.0, FACE_GLOOM, 2000.0]),
    cue("iceCream02"),
    emit("wait", &["3000t"]),
    cue("iceCream02"),
    Step::Draw(&[arm(below_gate("ice_cream_extra"), &[cue("iceCream02")])]),
    cue("iceCreamRelease00"),
    emit("wait", &["3000t"]),
    emit("eaten", &["iceCream"]),
    cue("eatUp01"),
    walk(-100.0, 100.0, Blend::Both),
];

/// Key 0x50bda0 (otama): three literal draws select otama00/otama01; the body walks around the flypan pair.
const OTAMA: &[Step] = &[
    Step::Seq(KITCHEN_IN),
    cue("otamaHandle00"),
    cue("flypanBHandle00"),
    walk(150.0, -150.0, Blend::Neither),
    walk_to("doorOut00", Blend::After),
    cue("doorOut00"),
    emit("roomOut", &["out"]),
    cue("doorIn00"),
    emit("roomOut", &["out2"]),
    emit("roomOut", &["in"]),
    Step::Draw(&[arm(at_least_gate("otama_variant"), &[cue("otama01")]), arm(OTHERWISE, &[cue("otama00")])]),
    Step::Draw(&[arm(at_least_gate("otama_variant"), &[cue("otama01")]), arm(OTHERWISE, &[cue("otama00")])]),
    emit("wait", &["3000t"]),
    Step::Draw(&[arm(at_least_gate("otama_third"), &[cue("otama01")]), arm(OTHERWISE, &[cue("otama00")])]),
    emit("wait", &["5000t"]),
    emit("roomOut", &["out"]),
    cue("doorOut00"),
    emit("roomOut", &["in"]),
    cue("doorIn00"),
    Step::Seq(KITCHEN_IN),
    cue("flypanBRelease00"),
    cue("otamaRelease00"),
    walk(150.0, -150.0, Blend::After),
];

/// Key 0x50be38 (segway): one literal 0.9 draw selects the segwayOn01 or segwayOn00 body; both share the tail.
const SEGWAY: &[Step] = &[
    Step::Draw(&[
        arm(
            at_least(P90),
            &[
                walk_to("segwayOn01", Blend::Both),
                cue("segwayOn01"),
                cue("segwayOnL01"),
                BLEND_20,
                floats("segway05", &[0.0, 200.0]),
                cue("segway06"),
                BLEND_20,
                floats("segway05", &[350.0, 250.0]),
                BLEND_10,
                cue("segwayOff03"),
            ],
        ),
        arm(
            OTHERWISE,
            &[
                walk_to("segwayOn00", Blend::Both),
                cue("segwayOn00"),
                cue("segwayOnL00"),
                cue("segwayOnLL00"),
                BLEND_30,
                Step::Draw(&[
                    arm(at_least(P70), &[floats("segway01", &[0.0, 200.0]), cue("segway04")]),
                    arm(
                        OTHERWISE,
                        &[
                            floats("segway02", &[-200.0, 200.0]),
                            BLEND_30,
                            floats("segway01", &[250.0, 200.0]),
                            BLEND_30,
                            floats("segway02", &[-200.0, 200.0]),
                            BLEND_30,
                            floats("segway01", &[170.0, 200.0]),
                            BLEND_15,
                            floats("segway02", &[170.0, -400.0]),
                            BLEND_30,
                            floats("segway03", &[170.0, 200.0]),
                            BLEND_15,
                            floats("segway01", &[-200.0, 200.0]),
                            BLEND_30,
                            floats("segway03", &[250.0, 200.0]),
                            BLEND_30,
                            floats("segway01", &[0.0, 200.0]),
                        ],
                    ),
                ]),
            ],
        ),
    ]),
    emit("segway00", &["2000t"]),
    BLEND_30,
    Step::AtOrigin("segway01", "segwayOffPP02"),
    BLEND_10,
    cue("segwayOffPP02"),
    cue("segwayOffP02"),
    cue("segwayOff02"),
];

/// The crawl while she lies with her head down, in place of the 15 s of lying still: `kotatsu08` poses her for it,
/// `kotatsu10` four times, `kotatsu09` poses her back. Source: `osakaKotatsu06`, 08, 10, 09 and `osakaKotatsu07` each
/// start in the pose the one before ends in.
const SNAIL: &[Step] =
    &[cue("kotatsu08"), cue("kotatsu10"), cue("kotatsu10"), cue("kotatsu10"), cue("kotatsu10"), cue("kotatsu09")];

/// 00449d87: kotatsu; its way in and out are shared with papaMakura, the draw after kotatsuIn00 picks the variant.
const KOTATSU: &[Step] = &[
    Step::Seq(KOTATSU_IN),
    Step::Draw(&[
        arm(
            below(P10),
            &[Step::IfLayer(
                Layer::OpenOsaka,
                &[cue("kotatsu00"), emit("wait", &["8000t"])],
                &[emit("wait", &["15000t"])],
            )],
        ),
        arm(below(P50), &[cue("kotatsu03"), emit("kotatsu04", &["10000t"]), cue("kotatsu05")]),
        arm(
            below(P80),
            &[
                cue("kotatsu06"),
                Step::IfLayer(Layer::OpenOsaka, SNAIL, &[emit("wait", &["15000t"])]),
                face_chance!("kotatsu_purr", [10000.0, FACE_CAT_SMILE, 5000.0]),
                cue("kotatsu07"),
            ],
        ),
        arm(
            OTHERWISE,
            &[
                emit("wait", &["10000t"]),
                cue("kotatsu01"),
                emit("wait", &["30000t"]),
                cue("kotatsu02"),
                emit("wait", &["10000t"]),
            ],
        ),
    ]),
    Step::Seq(KOTATSU_OUT),
];

/// 00449d87: papaMakura; the draw after kotatsuIn00 picks `papaMakura01` below 0.5, else `papaMakura03`.
const PAPA_MAKURA: &[Step] = &[
    Step::Seq(KOTATSU_IN),
    cue("papaMakura00"),
    Step::Draw(&[arm(below(P50), &[cue("papaMakura01")]), arm(OTHERWISE, &[cue("papaMakura03")])]),
    emit("wait", &["5000t"]),
    emit("papaMakura02", &["30000t"]),
    face_chance!("papa_makura_purr", [1667.0, FACE_CAT_SMILE, 6000.0]),
    cue("papaMakura04"),
    Step::Seq(KOTATSU_OUT),
];

/// Shared japanet body 0044a272: the plain key ends with `tvUp00`.
const JAPANET: &[Step] = &[Step::Seq(TV_DOWN), emit("wait", &["2000t"]), cue("tvUp00")];

/// Shared japanet body 0044a272: the `_ed` key runs the ending and the new television.
const JAPANET_ED: &[Step] = &[
    Step::Seq(TV_DOWN),
    emit("wait", &["1000t"]),
    cue("ending"),
    emit("wait", &["7000t"]),
    hidden(&[floats(FACE_COMMAND, &[0.0, FACE_ASTONISHED, 2500.0, FACE_GLOOM, 3000.0])]),
    cue("tvBroken00"),
    emit("wait", &["13000t"]),
    face_chance!("tv_new_purr", [5000.0, FACE_CAT_SMILE, 5500.0]),
    cue("tvNew00"),
];

/// Key 0x50d164 (change); body 00446e57..004470ae; byte +5d selects the callback sequence.
const CHANGE: &[Step] = &[
    Step::Seq(KITCHEN_IN),
    Step::IfInNightwear(
        &[Step::Draw(&[arm(below(P80), &[emit("changeAcce", &["select"])])]), cue("changeCloth")],
        &[cue("changeAcce"), emit("changeCloth", &["pajama"])],
    ),
    emit("wait", &["10000t"]),
    walk(150.0, -150.0, Blend::After),
];

/// 00446734..00446760: walk to the stored sleepIn origin, then blend in.
const BED_IN: &[Step] = &[walk_to("sleepIn", Blend::Both), BLEND_40, cue("sleepIn")];

/// Going to bed: with hidden content she sometimes cannot settle. She sits on the edge of the bed (`sleepIn` cut at
/// 2250 ms), stands up again (`sleepOut`), wanders to a spot of the room, stands there a moment and goes to bed as
/// usual. Source: frame 135 of `osakaSleepIn00` and frame 0 of `osakaSleepOut00` are the same pose.
const SLEEP: &[Step] = &[Step::IfLayer(
    Layer::OpenOsaka,
    &[Step::Draw(&[
        arm(
            below_gate("bed_hesitate"),
            &[
                walk_to("sleepIn", Blend::Both),
                BLEND_40,
                emit("sleepIn", &["2250t"]),
                cue("sleepOut"),
                walk_drawn(Blend::Before),
                face_chance!("bed_gloom", [0.0, FACE_GLOOM, 2000.0]),
                emit("stand", &["2000t"]),
                Step::Seq(BED_IN),
            ],
        ),
        arm(OTHERWISE, BED_IN),
    ])],
    BED_IN,
)];

/// Key 0x50d180 (resleep).
const RESLEEP: &[Step] = &[cue("sleepOut01"), emit("wait", &["10000t"]), cue("sleepOut02"), emit("sleep", &["10000t"])];

/// Key 0x50d178 (wakeup): two raw RNG draws reduced modulo five.
const WAKEUP: &[Step] = &[
    cue("sleepOut01"),
    rolled("sleepOut03", 5, 0),
    cue("sleepOut05"),
    cue("sleepOut06"),
    cue("sleepOut07"),
    rolled("sleepOut08", 5, 0),
    cue("sleepOut09"),
    cue("sleepOutL09"),
];

/// `doorbell` (hidden content): selecting it rings the bell (`Selection::Doorbell`); she stands a moment as if hearing
/// it, often astonished, goes out to answer and comes back. Out of the room she does neither the bath nor the kitchen, so
/// none of their sounds play.
const DOORBELL: &[Step] = &[
    face_chance!("doorbell_startle", [0.0, FACE_ASTONISHED, 1500.0]),
    emit("stand", &["1500t"]),
    Step::Seq(GO_OUT),
    emit("wait", &["6000t"]),
    Step::Seq(COME_BACK),
];

/// Key 0x50d1a8 (sleeping): asm 0x446828..0x446884 pushes one `sleep 20000t`; no RNG.
const SLEEPING: &[Step] = &[emit("sleep", &["20000t"])];

/// Key 0x50d198 (sleepingmove): the draw picks the `sleepUp00` sequence below 0.2, `sleep04` at or above 0.6, else
/// `sleep03`.
const SLEEPING_MOVE: &[Step] = &[
    emit("sleep", &["5000t"]),
    cue("sleep01"),
    Step::Draw(&[
        arm(below_gate("sleep_up"), &[cue("sleepUp00"), emit("wait", &["10000t"]), cue("sleepUp01")]),
        arm(at_least_gate("sleep_special"), &[floats("sleep04", &[5.0])]),
        arm(OTHERWISE, &[cue("sleep03")]),
    ]),
    cue("sleep02"),
    emit("sleep", &["10000t"]),
];

/// Key 0x50c274 (osageChiyo): the body of `sleepingmove` with the `sleepUp00` branch always taken. The original still
/// makes the draw, so it stays in the script as an arm that always holds.
const OSAGE_CHIYO: &[Step] = &[
    emit("sleep", &["5000t"]),
    cue("sleep01"),
    Step::Draw(&[arm(
        OTHERWISE,
        &[
            cue("sleepUp00"),
            cue("osageChiyoOn00"),
            floats("osageChiyo00", &[250.0, 100.0]),
            floats("osageChiyo00", &[-200.0, 250.0]),
            floats("osageChiyo00", &[-200.0, -100.0]),
            floats("osageChiyo00", &[250.0, -100.0]),
            Step::AtOrigin("osageChiyo00", "osageChiyoOff00"),
            cue("osageChiyoOff00"),
            cue("sleepUp01"),
        ],
    )]),
    cue("sleep02"),
    emit("sleep", &["10000t"]),
];

/// Key 0x50d188 (halfsleeping): the sleepOut prefix, two destinations, then sleep in.
const HALF_SLEEPING: &[Step] = &[
    Step::Seq(SLEEP_OUT),
    walk_drawn(Blend::Before),
    walk(-150.0, 100.0, Blend::Neither),
    walk_drawn(Blend::Neither),
    BLEND_50,
    walk_to("sleepInSleep00", Blend::After),
    cue("sleepInSleep00"),
    emit("sleep", &["10000t"]),
];

/// Key 0x50bdbc (houchou): the sleepOut prefix, the flypan walk, two destinations between monkey sleeps.
const HOUCHOU: &[Step] = &[
    Step::Seq(SLEEP_OUT),
    Step::Seq(KITCHEN_IN),
    cue("houchouHandle00"),
    walk(150.0, -150.0, Blend::Neither),
    walk_drawn(Blend::After),
    emit("monkeySleep00", &["10000t"]),
    walk_drawn(Blend::Both),
    emit("monkeySleep00", &["10000t"]),
    walk(150.0, -150.0, Blend::Neither),
    walk(150.0, -400.0, Blend::Neither),
    cue("houchouRelease00"),
    walk(150.0, -150.0, Blend::Neither),
];

/// 00449424..004496da: helper 452020 then source-order variants. The `conga05` arm compares in double precision.
const CONGA: &[Step] = &[
    walk_to("congaOn00", Blend::Both),
    cue("congaOn00"),
    cue("conga00"),
    Step::Draw(&[
        arm(below_gate("conga_02"), &[rolled("conga02", 4, 10)]),
        arm(below_gate("conga_05"), &[rolled("conga05", 2, 2), rolled("conga01", 4, 7)]),
        arm(OTHERWISE, &[rolled("conga05", 4, 7)]),
    ]),
    cue("conga06"),
    face_chance!("proud_purr", [0.0, FACE_CAT_SMILE, 2333.0]),
    cue("conga03"),
    cue("congaOff00"),
];

/// Every key the original's dispatch (`00445990`) builds a script for, and the hidden `doorbell`; any other key expands
/// to nothing.
pub(super) const SCRIPTS: &[(&str, &[Step])] = &[
    ("stand", STAND),
    ("wash", WASH),
    ("hiji", HIJI),
    ("hechyo", HECHYO),
    ("senti", SENTI),
    ("dance", DANCE),
    ("box", BOX),
    ("roll", ROLL),
    ("chair", CHAIR),
    ("eat", EAT),
    ("furo", FURO),
    ("punchingBag", PUNCHING_BAG),
    ("bodyBlade", BODY_BLADE),
    ("lightSaber", LIGHT_SABER),
    ("bodyVibrator", BODY_VIBRATOR),
    ("bodyVac", BODY_VAC),
    ("domohornWinkle", DOMOHORN_WINKLE),
    ("teleporter", TELEPORTER),
    ("senpuki", SENPUKI),
    ("milk", MILK),
    ("iceCream", ICE_CREAM),
    ("otama", OTAMA),
    ("segway", SEGWAY),
    ("kotatsu", KOTATSU),
    ("papaMakura", PAPA_MAKURA),
    ("japanet", JAPANET),
    ("japanet_ed", JAPANET_ED),
    ("change", CHANGE),
    ("sleep", SLEEP),
    ("resleep", RESLEEP),
    ("wakeup", WAKEUP),
    ("doorbell", DOORBELL),
    ("sleeping", SLEEPING),
    ("sleepingmove", SLEEPING_MOVE),
    ("osageChiyo", OSAGE_CHIYO),
    ("halfsleeping", HALF_SLEEPING),
    ("houchou", HOUCHOU),
    ("conga", CONGA),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use std::collections::BTreeSet;

    fn gates_of(steps: &'static [Step], out: &mut BTreeSet<&'static str>) {
        for step in steps {
            match *step {
                Step::Draw(arms) => {
                    for arm in arms {
                        if let Cond::BelowGate(gate) | Cond::AtLeastGate(gate) = arm.when {
                            out.insert(gate);
                        }
                        gates_of(arm.then, out);
                    }
                }
                Step::IfInNightwear(first, second) | Step::IfLayer(_, first, second) => {
                    gates_of(first, out);
                    gates_of(second, out);
                }
                Step::Seq(steps) => gates_of(steps, out),
                Step::Emit(..) | Step::AtOrigin(..) | Step::Walk(..) | Step::Rolled(..) => {}
            }
        }
    }

    /// The gates the engine reads outside the scripts: the supplier's guard and the draw that splits milk from ice cream.
    const ENGINE_GATES: [&str; 2] = [crate::rules::SUPPLIER_GUARD, "milk_split"];

    /// A script that names a gate the ruleset lacks would never take that branch; a gate no script and no choice names
    /// is dead data.
    #[test]
    fn the_scripts_and_the_engine_name_exactly_the_gates_of_the_built_in_ruleset() {
        let mut named = BTreeSet::new();
        for &(_, steps) in SCRIPTS {
            gates_of(steps, &mut named);
        }
        named.extend(ENGINE_GATES);
        let ruleset: BTreeSet<&str> = Rules::builtin().gates().map(|(name, _)| name).collect();
        assert_eq!(named, ruleset);
    }
}
