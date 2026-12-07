-- The world clock (`engine+0x220`, constructor `0045af90`) and its time-of-day lighting. The hour logic that blends the
-- palettes stays in code (it is a `switch` on the hour of the original's tick); the numbers it blends are here.

-- Day-clock value and rate at construction: binary32 64800.0 (18:00, `477d2000`) and 120.0 (`42f00000`).
data:extend {
  { type = "world", name = "world", start_seconds = 64800, start_ratio = 120 },
}

-- Palettes `P[index][vector]` used by `00453e70` (words checked against the original's world tick): four colour vectors
-- each, for the point light owner `render+238` (`00474b30`), the ambient owner `+44c` (`00474890`) and the owners at
-- `+490` and `+6a4`. The tick blends the two palettes of the hour; index 3 is the night palette of an awake actor and 4 the
-- one of a sleeping actor. The names are labels, the order is the meaning.
data:extend {
  { type = "palette", name = "dawn", vectors = { { 0.8, 0.8, 0.95, 1.0 }, { 0.5, 0.5, 0.8, 1.0 }, { 0.35, 0.35, 0.35, 1.0 }, { 0.65, 0.65, 0.7, 1.0 } } },
  { type = "palette", name = "noon", vectors = { { 1.0, 1.0, 1.0, 1.0 }, { 0.45, 0.4, 0.55, 1.0 }, { 0.5, 0.5, 0.5, 1.0 }, { 0.7, 0.7, 0.7, 1.0 } } },
  { type = "palette", name = "evening", vectors = { { 0.9, 0.9, 0.5, 1.0 }, { 0.4, 0.3, 0.55, 1.0 }, { 0.5, 0.4, 0.3, 1.0 }, { 0.6, 0.6, 0.6, 1.0 } } },
  { type = "palette", name = "night", vectors = { { 0.8, 0.8, 0.8, 1.0 }, { 0.2, 0.2, 0.3, 1.0 }, { 0.75, 0.7, 0.6, 1.0 }, { 0.5, 0.5, 0.5, 1.0 } } },
  { type = "palette", name = "night_asleep", vectors = { { 0.3, 0.3, 0.6, 1.0 }, { 0.2, 0.2, 0.5, 1.0 }, { 0.3, 0.3, 0.3, 1.0 }, { 0.3, 0.3, 0.3, 1.0 } } },
}

-- World owner keys written through the gate and material fades, in world-pointer order (live name join, checked against a
-- live run of the original): gates `+20..+34` and their material pairs `+38..+64`. Slot `i` sets the gate `+0x124` to 1.0
-- when its fade is positive (else 0) and both materials to colour `(1, 1, 1, fade)` (`00469cd0`: `+40 = 1 - fade`,
-- `+61 = fade != 1`).
data:extend {
  { type = "time_fade", name = "skyCilinderDay", materials = { "skyCilinderDay_m0", "skyCilinderDay_m1" } },
  { type = "time_fade", name = "skyCilinderEvening", materials = { "skyCilinderEvening_m0", "skyCilinderEvening_m1" } },
  { type = "time_fade", name = "skyCilinderNight", materials = { "skyCilinderNight_m0", "skyCilinderNight_m1" } },
  { type = "time_fade", name = "room_mado1_Day", materials = { "room_mado1_Day_m0", "room_mado1_Day_m1" } },
  { type = "time_fade", name = "room_mado2_evening", materials = { "room_mado2_evening_m0", "room_mado2_evening_m1" } },
  { type = "time_fade", name = "room_mado0_Night", materials = { "room_mado0_Night_m0", "room_mado0_Night_m1" } },
}
