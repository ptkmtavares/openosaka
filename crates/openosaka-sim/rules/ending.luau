-- The ending scene (`engine+0x230`), the G5 credits: factory `0041b4f0`, FSM `004e53d4` (`0041d150`, `0041dd80`,
-- `0040e320`). The scales that shape the smoke particles' random draws stay in code: they are the original's arithmetic.
data:extend {
  {
    type = "ending",
    name = "ending",

    -- The end-roll clip group (source `animation/ending/endRoll.hga`, member `ENDROLL`).
    roll_group = "endRoll",
    -- EndRoll `animParam` constructor literal (`0x3f8ed917`).
    roll_speed = 1.116,

    -- Init constructor defaults `cameraDist` and `counterConst`.
    camera_distance = 1000,
    init_duration_ms = 21000,
    -- Eye override written by Init.enter (`0040d260`).
    camera_eye = { 0, 100, -100 },

    -- FadeOut defaults: `maskStartTime`, `maskEndTime`, `endTime`.
    fade_out_mask_start_ms = 3000,
    fade_out_mask_end_ms = 10000,
    fade_out_end_ms = 10000,
    -- FadeIn defaults: `maskStartTime`, `maskEndTime`.
    fade_in_mask_start_ms = 1000,
    fade_in_mask_end_ms = 4000,

    -- EndRoll freezes from its fourth update on (`counter > 3`); Exit finishes on its sixth update (`counter > 5`).
    freeze_from_roll_update = 4,
    exit_last_update = 6,

    -- Emission segment of the smoke particles (`0041d1b0`).
    emission_start = { -35, 93, -150 },
    emission_end = { 35, 93, -150 },
    -- Age written to every particle by Init.enter; respawn happens above `lifetime`.
    spawn_age = 11,
    lifetime = 10,
    -- Puff size (`0x38d1b717`) while a particle has not started.
    hidden_size = 0.0001,
  },
}
