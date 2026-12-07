-- The gates of the rules: a normalized draw is compared with the bound. `chance` is read as binary32, as the original's
-- `FCOMPS` tests compare; `chance_f64` is the one bound the original compares in double precision.

data:extend {
  { type = "gate", name = "dance_monkey", chance = 0.2, layer = "original",
    source = "Draw below which the dance branch uses the monkey pose (original branch comment: FCOMPS 0.2)." },
}

data:extend {
  { type = "gate", name = "body_blade_extra", chance = 0.3, layer = "original",
    source = "Draw at or above which the body-blade branch adds an extra bodyBlade00 cue." },
}

data:extend {
  { type = "gate", name = "ice_cream_extra", chance = 0.3, layer = "original",
    source = "Draw below which the ice-cream branch adds a second iceCream02 cue." },
}

data:extend {
  { type = "gate", name = "otama_variant", chance = 0.5, layer = "original",
    source = "Draw at or above which an otama step plays otama01 instead of otama00 (first and second steps)." },
}

data:extend {
  { type = "gate", name = "otama_third", chance = 0.2, layer = "original",
    source = "Draw at or above which the third otama step plays otama01 instead of otama00." },
}

data:extend {
  { type = "gate", name = "sleep_up", chance = 0.2, layer = "original",
    source = "Draw below which the sleep branch plays the sleepUp00 sequence." },
}

data:extend {
  { type = "gate", name = "sleep_special", chance = 0.6, layer = "original",
    source = "Draw at or above which the sleep branch uses the sleep04 sequence with its parameter." },
}

data:extend {
  { type = "gate", name = "conga_02", chance = 0.3, layer = "original",
    source = "Draw below which the conga branch selects conga02 with a random index." },
}

data:extend {
  { type = "gate", name = "conga_05", chance_f64 = 0.6, layer = "original",
    source = "Upper bound of the conga branch that selects conga05: the original compares in double precision there, so the bound is a double and not the widened binary32 0.6." },
}

data:extend {
  { type = "gate", name = "bed_hesitate", chance = 0.2, layer = "openosaka",
    source = "Draw below which going to bed first sits on the edge of the bed, stands up and wanders a moment. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "doorbell_startle", chance = 0.6, layer = "openosaka",
    source = "Draw below which the doorbell startles her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "bed_gloom", chance = 0.7, layer = "openosaka",
    source = "Draw below which she hesitates at the bed gloomily. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "ice_cream_purr", chance = 0.5, layer = "openosaka",
    source = "Draw below which the ice cream makes her smile like a cat. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "ice_cream_freeze", chance = 0.15, layer = "openosaka",
    source = "Draw below which a lick of ice cream is a brain freeze. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "chair_fall_face", chance = 0.5, layer = "openosaka",
    source = "Draw below which the chair tipping over astonishes her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "chair_floor_face", chance = 0.5, layer = "openosaka",
    source = "Draw below which she is gloomy on the floor after the chair fell. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "tv_new_purr", chance = 0.8, layer = "openosaka",
    source = "Draw below which the new television pleases her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "teleport_startle", chance = 0.35, layer = "openosaka",
    source = "Draw below which one arrival of the teleporter startles her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "light_saber_startle", chance = 0.4, layer = "openosaka",
    source = "Draw below which the blade of the light saber lighting up astonishes her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "desk_chair_gloom", chance = 0.3, layer = "openosaka",
    source = "Draw below which the desk chair makes her gloomy. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "senti_gloom", chance = 0.2, layer = "openosaka",
    source = "Draw below which the senti look upwards makes her gloomy. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "papa_makura_purr", chance = 0.4, layer = "openosaka",
    source = "Draw below which the pillow of papaMakura pleases her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "kotatsu_purr", chance = 0.35, layer = "openosaka",
    source = "Draw below which settling in at the kotatsu or rising from it pleases her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "proud_purr", chance = 0.3, layer = "openosaka",
    source = "Draw below which she is pleased with herself after a pose, an exercise or a hug. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "gesture_purr", chance = 0.25, layer = "openosaka",
    source = "Draw below which a gesture of dance pleases her. Chosen; the original has no such draw." },
}

data:extend {
  { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original",
    source = "Draw at or above which the first supplier answers while one command is still queued (0044e4b0)." },
}

data:extend {
  { type = "gate", name = "milk_split", chance = 0.5, layer = "original",
    source = "Draw below which the first supplier offers the milk, at or above which the ice cream (0044e4b0)." },
}
