-- The choices: the stages a pick may go through (the first whose `when` holds is used) and, in a stage, the records that
-- hold, in order, and one draw among them (the original's inclusive weighted scan). A function that draws (`f.shop_offer()`,
-- `f.draw(stream)`) draws where the original's code does, so the order of the records is the order of the draws.

-- The repetition factor of `key` is 1 (or not a number): the key was selected just once, or never.
local function once(f, key)
  local r = f.repetition(key)
  return r == 1 or r ~= r
end

-- The script an actor with nothing queued starts. The doorbell is the OpenOsaka layer's: with a weight of 3 it follows
-- the original's records, and the inclusive scan gives a final record one fewer residual than its weight.
data:extend {
  { type = "choice", name = "fallback", source = "0044b970", stages = {
    {
      when = function(f) return f.sleeping end,
      draw = false,
      records = {
        { key = "sleeping", weight = 1 },
      },
    },
    {
      records = {
        { key = "stand", weight = 10 },
        { key = "dance", weight = 50 },
        { key = "wash", weight = 30 },
        { key = "box", weight = 30 },
        { key = "senti", weight = 20 },
        { key = "chair", weight = 30, when = function(f) return not (f.latest == "chair") end },
        { key = "hechyo", weight = 20, when = function(f) return not (f.latest == "hechyo") end },
        { key = "hiji", weight = 30, when = function(f) return not (f.latest == "hiji") end },
        { key = "roll", weight = 20, when = function(f) return (not (f.latest == "roll") and f.sleepiness > 10) end },
        { key = "doorbell", weight = 3, layer = "openosaka" },
      },
    },
  } },
}

-- The timed script of a sleeping actor. Awake early it may wake up; otherwise it keeps sleeping, and from the second
-- sleep on it may also move, half wake, or (at night) reach for a receiver it owns.
data:extend {
  { type = "choice", name = "supplier_asleep", source = "0044e4b0, the sleeping branch", stages = {
    {
      when = function(f) return ((f.hour >= 6 and f.hour < 12) and f.sleepiness < 50) end,
      records = {
        { key = "resleep", weight = 10, when = function(f) return f.hour < 11 end },
        { key = "wakeup", weight = 50 },
      },
    },
    {
      records = {
        { key = "sleeping", weight = 100 },
        { key = "sleepingmove", weight = 80, when = function(f) return f.latest == "sleeping" end },
        { key = "halfsleeping", weight = 40, when = function(f) return (f.latest == "sleeping" and (f.hour >= 24 or f.hour < 3)) end },
        { key = "osageChiyo", weight = 1000, when = function(f) return (f.latest == "sleeping" and f.chiyo_mimi_worn and once(f, "osageChiyo") and (f.hour >= 24 or f.hour < 3)) end },
        { key = "houchou", weight = function(f) return f.repeated("houchou", 40) end, when = function(f) return (f.latest == "sleeping" and f.active("houchou") and (f.hour >= 24 or f.hour < 3)) end },
      },
    },
  } },
}

-- The timed script of an awake actor, from its needs, the hour and the receivers it has.
data:extend {
  { type = "choice", name = "supplier_awake", source = "0044e4b0, the awake branch", stages = {
    {
      records = {
        { key = "sleep", weight = 50, when = function(f) return (f.sleepiness > 60 and f.hour >= 21) end },
        { key = "sleep", weight = 200, when = function(f) return (f.sleepiness > 60 and (f.hour >= 0 and f.hour < 6)) end },
        { key = "eat", weight = 200, when = function(f) return (f.hunger > 60 and (f.hour >= 9 and f.hour < 11)) end },
        { key = "eat", weight = 50, when = function(f) return (f.hunger > 60 and (f.hour >= 12 and f.hour < 15)) end },
        { key = "eat", weight = 140, when = function(f) return (f.hunger > 60 and (f.hour >= 18 and f.hour < 21)) end },
        { key = "furo", weight = 10, when = function(f) return (f.hunger < 30 and (f.hour >= 19 and f.hour < 21)) end },
        { key = "japanet_ed", weight = 1000, when = function(f) return (not f.offline and not f.context_flag and f.hour >= 21 and not f.offers_suppressed and f.shop_offer() == "ending") end },
        { key = "japanet", weight = 1000, when = function(f) return (not f.offline and not f.context_flag and f.hour >= 21 and not f.offers_suppressed and f.shop_offer() == "regular") end },
        { key = "", weight = 15 },
        { key = "kotatsu", weight = 40, when = function(f) return (f.active("kotatsu") and f.sleepiness > 20 and (f.hour >= 10 and f.hour < 20)) end },
        { key = "papaMakura", weight = 20, when = function(f) return (f.active("papaMakura") and f.active("kotatsu") and f.sleepiness > 20 and (f.hour >= 10 and f.hour < 20)) end },
        { key = "punchingBag", weight = function(f) return f.repeated("punchingBag", 30) end, when = function(f) return (f.active("punchingBag") and f.hunger < 50 and f.restlessness < 20) end },
        { key = "bodyBlade", weight = function(f) return f.repeated("bodyBlade", 20) end, when = function(f) return (f.active("bodyBlade") and f.hunger < 30) end },
        { key = "lightSaber", weight = function(f) return f.repeated("lightSaber", 40) end, when = function(f) return (f.active("lightSaber") and f.hunger < 60 and f.restlessness > 10) end },
        { key = "segway", weight = function(f) return f.repeated("segway", 30) end, when = function(f) return (f.active("segway") and f.sleepiness > 30) end },
        { key = "domohornWinkle", weight = function(f) return f.repeated("domohornWinkle", 10) end, when = function(f) return (f.active("domohornWinkle") and f.restlessness > 20) end },
        { key = "bodyVac", weight = function(f) return f.repeated("bodyVac", 30) end, when = function(f) return (f.active("bodyVac") and f.hour >= 20 and f.restlessness > 10) end },
        { key = "bodyVibrator", weight = function(f) return f.repeated("bodyVibrator", 20) end, when = function(f) return (f.active("bodyVibrator") and f.hunger > 50) end },
        { key = "teleporter", weight = function(f) return f.repeated("teleporter", 30) end, when = function(f) return (f.active("teleporter") and f.restlessness > 20) end },
        { key = "otama", weight = function(f) return f.repeated("otama", 30) end, when = function(f) return (f.active("otama") and f.active("flypanB") and (f.hour >= 6 and f.hour < 11)) end },
        { key = "conga", weight = function(f) return f.repeated("conga", 20) end, when = function(f) return (f.active("conga") and f.hunger < 50 and f.hour >= 15) end },
        { key = "senpuki", weight = function(f) return f.repeated("senpuki", 20) end, when = function(f) return (f.active("senpuki") and f.sleepiness > 30 and f.hour >= 17) end },
        { key = "milk", weight = function(f) return f.repeated("milk", 20) end, when = function(f) return (not f.offline and f.active("kotatsu") and f.active("reizouko") and f.draw("split") < gates.milk_split and f.active("milk") and f.hunger < 50 and f.hour < 15) end },
        { key = "iceCream", weight = function(f) return f.repeated("iceCream", 20) end, when = function(f) return (not f.offline and f.active("kotatsu") and f.active("reizouko") and not (f.draw("split") < gates.milk_split) and f.active("iceCream") and f.hunger < 50 and f.hour >= 12) end },
      },
    },
  } },
}

-- Replacements: a key the first supplier chose that another takes the place of, costing one draw.
data:extend {
  { type = "replace", name = "second_supplier", from = "eat", when = function(f) return (f.in_nightwear and (f.hour >= 9 and f.hour < 15)) end, to = "change" },
  { type = "replace", name = "second_supplier", from = "sleep", when = function(f) return not f.in_nightwear end, to = "change" },
}
