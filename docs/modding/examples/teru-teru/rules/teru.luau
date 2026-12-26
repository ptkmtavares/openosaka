-- A teru teru bozu answers the wish of whoever rings its golden bell. It answers it at once, and with the sun.
data:extend {
  { type = "prop", name = "teru-teru:doll", model = "TERUBOZU", element = "teruBozu_root" },
  { type = "prop", name = "teru-teru:bell", model = "GOLDBELL", element = "goldBell_root" },
  { type = "prop", name = "teru-teru:sun", model = "TERUSUN", element = "teruSun_root" },
  { type = "prop", name = "teru-teru:sparks", model = "SUNSPARKS", element = "sunSparks_root" },

  { type = "camera_shot", name = "teru-teru:pair", x = 90, z = 152, y = 75, zoom = 850 },
  { type = "camera_shot", name = "teru-teru:close", y = 75, zoom = 800 },
  { type = "audio_event", name = "teru-teru:ring", sound = "teruBell", trigger = "manual" },

  { type = "action", name = "teru-teru:appear", kind = "clip", group = "teruAppear", zero_root = true },
  { type = "action", name = "teru-teru:reach", kind = "clip", group = "teruReach", zero_root = true },
  -- The bell goes into her hand as this clip starts, where the reach left her fingers.
  { type = "action", name = "teru-teru:ring", kind = "wrapper", group = "teruRing", zero_root = true,
    parent = "osakaHandlingR", child = "goldBellHandling", at_set = true,
    events = {
      { frame = 44, sound = "teru-teru:ring" },
      { frame = 60, sound = "teru-teru:ring" },
      { frame = 76, sound = "teru-teru:ring" },
      -- The counter holds the wish of this visit.
      { frame = 112, run = function(a) a.say("teru-teru:ask" .. a.count("teru-teru:wish"), 3000) end },
    } },
  { type = "action", name = "teru-teru:sunrise", kind = "clip", group = "teruSunrise", zero_root = true,
    events = {
      -- The room darkens as the doll gathers itself, so the sun lights it alone.
      { frame = 6, run = function(a) a.roomlight(0.35, 0.35, 0.5, 4600) end },
      { frame = 98, sound = "teru-teru:ring" },
    } },
  -- And back on the stool when this one is over.
  { type = "action", name = "teru-teru:put", kind = "wrapper", group = "teruPutBack", zero_root = true,
    parent = "goldBellInit", child = "goldBellHandling", at_set = false },
  { type = "action", name = "teru-teru:bye", kind = "clip", group = "teruBye", zero_root = true },
}

-- What she asks for, and what she makes of the answer.
local wishes = {
  { ask = { "Make tomorrow sunny?" }, answer = { "I said tomorrow..." } },
  { ask = { "Make tomorrow Sunday?" }, answer = { "That was the sun.", "I need the day." } },
  { ask = { "Make tomorrow takoyaki?" }, answer = { "It was round.", "So close..." } },
}
for i, wish in ipairs(wishes) do
  data:extend {
    { type = "speech", name = "teru-teru:ask" .. i, lines = wish.ask },
    { type = "speech", name = "teru-teru:answer" .. i, lines = wish.answer, style = "think" },
  }
end

data:extend {
  { type = "counter", name = "teru-teru:wish", max = #wishes },
  { type = "counter", name = "teru-teru:today", max = 1, reset = "day" },
  { type = "script", name = "teru-teru:visit", run = function(a)
    -- Never the wish of the last time.
    local wish = a.another("teru-teru:wish", #wishes)
    a.count("teru-teru:today", 1)
    a.walk(places.her.x, places.her.z, "both")
    a.shot("teru-teru:pair", 14500)
    a.show("teru-teru:sparks")
    a.cue("teru-teru:appear")
    a.cue("teru-teru:reach")
    a.cue("teru-teru:ring")
    a.cue("teru-teru:sunrise")
    a.cue("teru-teru:put")
    a.cue("teru-teru:bye")
    a.hide("teru-teru:sparks")
    a.hide("teru-teru:sun")
    a.hide("teru-teru:bell")
    a.hide("teru-teru:doll")
    -- She thinks it over somewhere else, turned to the player wherever that is.
    a.shot("teru-teru:close", 8000)
    a.walk_drawn("both")
    a.say("teru-teru:answer" .. wish, 3500)
    a.emit("blend", 0, 20)
    a.emit("stand", "3500t", "toward", 950, 850)
  end },
  -- Once a day at most, while she is awake with nothing to do.
  { type = "choice_record", name = "teru-teru:visit", stage = "fallback_awake", key = "teru-teru:visit", weight = 12,
    when = function(f) return f.count("teru-teru:today") == 0 end },
}
