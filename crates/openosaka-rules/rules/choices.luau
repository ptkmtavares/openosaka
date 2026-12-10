-- The choices: the stages a pick may go through (the first whose `when` holds is used) and, in a stage, the records that
-- hold, in order, and one draw among them (the original's inclusive weighted scan). A function that draws (`f.shop_offer()`,
-- `f.draw(stream)`) draws where the original's code does, so the order of the records is the order of the draws.

-- The repetition factor of `key` is 1 (or not a number): the key was selected just once, or never.
local function once(f, key)
  local r = f.repetition(key)
  return r == 1 or r ~= r
end

-- A choice is three kinds of prototype: the `choice`, its `choice_stage`s (the first whose `when` holds is used) and the
-- `choice_record`s of each stage. Declaration order is meaning: the stages are tried in it and the records are scanned in
-- it, so the order of the records is the order of the draws. Each prototype has a name, so a mod can change, remove or
-- place one (`data:modify`, `data:remove`, `after`, `before`).

-- The script an actor with nothing queued starts. The doorbell is the OpenOsaka layer's: with a weight of 3 it follows
-- the original's records, and the inclusive scan gives a final record one fewer residual than its weight.
data:extend {
  { type = "choice", name = "fallback", source = "0044b970" },
  { type = "choice_stage", name = "fallback_asleep", choice = "fallback", draw = false, when = function(f) return f.sleeping end },
  { type = "choice_stage", name = "fallback_awake", choice = "fallback" },
}

data:extend {
  { type = "choice_record", name = "fallback_sleeping", stage = "fallback_asleep", key = "sleeping", weight = 1 },
  { type = "choice_record", name = "fallback_stand", stage = "fallback_awake", key = "stand", weight = 10 },
  { type = "choice_record", name = "fallback_dance", stage = "fallback_awake", key = "dance", weight = 50 },
  { type = "choice_record", name = "fallback_wash", stage = "fallback_awake", key = "wash", weight = 30 },
  { type = "choice_record", name = "fallback_box", stage = "fallback_awake", key = "box", weight = 30 },
  { type = "choice_record", name = "fallback_senti", stage = "fallback_awake", key = "senti", weight = 20 },
  { type = "choice_record", name = "fallback_chair", stage = "fallback_awake", key = "chair", weight = 30, when = function(f) return not f.latest_is("chair") end },
  { type = "choice_record", name = "fallback_hechyo", stage = "fallback_awake", key = "hechyo", weight = 20, when = function(f) return not f.latest_is("hechyo") end },
  { type = "choice_record", name = "fallback_hiji", stage = "fallback_awake", key = "hiji", weight = 30, when = function(f) return not f.latest_is("hiji") end },
  { type = "choice_record", name = "fallback_roll", stage = "fallback_awake", key = "roll", weight = 20, when = function(f) return (not f.latest_is("roll") and f.sleepiness > 10) end },
  { type = "choice_record", name = "fallback_doorbell", stage = "fallback_awake", key = "doorbell", weight = 3, layer = "openosaka" },
}

-- The timed script of a sleeping actor. Awake early it may wake up; otherwise it keeps sleeping, and from the second
-- sleep on it may also move, half wake, or (at night) reach for a receiver it owns.
data:extend {
  { type = "choice", name = "supplier_asleep", source = "0044e4b0, the sleeping branch" },
  { type = "choice_stage", name = "supplier_asleep_morning", choice = "supplier_asleep",
    when = function(f) return ((f.hour >= 6 and f.hour < 12) and f.sleepiness < 50) end },
  { type = "choice_stage", name = "supplier_asleep_rest", choice = "supplier_asleep" },
}

data:extend {
  { type = "choice_record", name = "asleep_resleep", stage = "supplier_asleep_morning", key = "resleep", weight = 10, when = function(f) return f.hour < 11 end },
  { type = "choice_record", name = "asleep_wakeup", stage = "supplier_asleep_morning", key = "wakeup", weight = 50 },
  { type = "choice_record", name = "asleep_sleeping", stage = "supplier_asleep_rest", key = "sleeping", weight = 100 },
  { type = "choice_record", name = "asleep_sleepingmove", stage = "supplier_asleep_rest", key = "sleepingmove", weight = 80, when = function(f) return f.latest_is("sleeping") end },
  { type = "choice_record", name = "asleep_halfsleeping", stage = "supplier_asleep_rest", key = "halfsleeping", weight = 40, when = function(f) return (f.latest_is("sleeping") and (f.hour >= 24 or f.hour < 3)) end },
  { type = "choice_record", name = "asleep_osageChiyo", stage = "supplier_asleep_rest", key = "osageChiyo", weight = 1000, when = function(f) return (f.latest_is("sleeping") and f.chiyo_mimi_worn and once(f, "osageChiyo") and (f.hour >= 24 or f.hour < 3)) end },
  { type = "choice_record", name = "asleep_houchou", stage = "supplier_asleep_rest", key = "houchou", weight = function(f) return f.repeated("houchou", 40) end, when = function(f) return (f.latest_is("sleeping") and f.active("houchou") and (f.hour >= 24 or f.hour < 3)) end },
}

-- The timed script of an awake actor, from its needs, the hour and the receivers it has.
data:extend {
  { type = "choice", name = "supplier_awake", source = "0044e4b0, the awake branch" },
  { type = "choice_stage", name = "supplier_awake_main", choice = "supplier_awake" },
}

data:extend {
  { type = "choice_record", name = "awake_sleep_evening", stage = "supplier_awake_main", key = "sleep", weight = 50, when = function(f) return (f.sleepiness > 60 and f.hour >= 21) end },
  { type = "choice_record", name = "awake_sleep_night", stage = "supplier_awake_main", key = "sleep", weight = 200, when = function(f) return (f.sleepiness > 60 and (f.hour >= 0 and f.hour < 6)) end },
  { type = "choice_record", name = "awake_eat_morning", stage = "supplier_awake_main", key = "eat", weight = 200, when = function(f) return (f.hunger > 60 and (f.hour >= 9 and f.hour < 11)) end },
  { type = "choice_record", name = "awake_eat_noon", stage = "supplier_awake_main", key = "eat", weight = 50, when = function(f) return (f.hunger > 60 and (f.hour >= 12 and f.hour < 15)) end },
  { type = "choice_record", name = "awake_eat_evening", stage = "supplier_awake_main", key = "eat", weight = 140, when = function(f) return (f.hunger > 60 and (f.hour >= 18 and f.hour < 21)) end },
  { type = "choice_record", name = "awake_furo", stage = "supplier_awake_main", key = "furo", weight = 10, when = function(f) return (f.hunger < 30 and (f.hour >= 19 and f.hour < 21)) end },
  { type = "choice_record", name = "awake_japanet_ed", stage = "supplier_awake_main", key = "japanet_ed", weight = 1000, when = function(f) return (not f.offline and not f.context_flag and f.hour >= 21 and not f.offers_suppressed and f.shop_offer() == "ending") end },
  { type = "choice_record", name = "awake_japanet", stage = "supplier_awake_main", key = "japanet", weight = 1000, when = function(f) return (not f.offline and not f.context_flag and f.hour >= 21 and not f.offers_suppressed and f.shop_offer() == "regular") end },
  { type = "choice_record", name = "awake_nothing", stage = "supplier_awake_main", key = "", weight = 15 },
  { type = "choice_record", name = "awake_kotatsu", stage = "supplier_awake_main", key = "kotatsu", weight = 40, when = function(f) return (f.active("kotatsu") and f.sleepiness > 20 and (f.hour >= 10 and f.hour < 20)) end },
  { type = "choice_record", name = "awake_papaMakura", stage = "supplier_awake_main", key = "papaMakura", weight = 20, when = function(f) return (f.active("papaMakura") and f.active("kotatsu") and f.sleepiness > 20 and (f.hour >= 10 and f.hour < 20)) end },
  { type = "choice_record", name = "awake_punchingBag", stage = "supplier_awake_main", key = "punchingBag", weight = function(f) return f.repeated("punchingBag", 30) end, when = function(f) return (f.active("punchingBag") and f.hunger < 50 and f.restlessness < 20) end },
  { type = "choice_record", name = "awake_bodyBlade", stage = "supplier_awake_main", key = "bodyBlade", weight = function(f) return f.repeated("bodyBlade", 20) end, when = function(f) return (f.active("bodyBlade") and f.hunger < 30) end },
  { type = "choice_record", name = "awake_lightSaber", stage = "supplier_awake_main", key = "lightSaber", weight = function(f) return f.repeated("lightSaber", 40) end, when = function(f) return (f.active("lightSaber") and f.hunger < 60 and f.restlessness > 10) end },
  { type = "choice_record", name = "awake_segway", stage = "supplier_awake_main", key = "segway", weight = function(f) return f.repeated("segway", 30) end, when = function(f) return (f.active("segway") and f.sleepiness > 30) end },
  { type = "choice_record", name = "awake_domohornWinkle", stage = "supplier_awake_main", key = "domohornWinkle", weight = function(f) return f.repeated("domohornWinkle", 10) end, when = function(f) return (f.active("domohornWinkle") and f.restlessness > 20) end },
  { type = "choice_record", name = "awake_bodyVac", stage = "supplier_awake_main", key = "bodyVac", weight = function(f) return f.repeated("bodyVac", 30) end, when = function(f) return (f.active("bodyVac") and f.hour >= 20 and f.restlessness > 10) end },
  { type = "choice_record", name = "awake_bodyVibrator", stage = "supplier_awake_main", key = "bodyVibrator", weight = function(f) return f.repeated("bodyVibrator", 20) end, when = function(f) return (f.active("bodyVibrator") and f.hunger > 50) end },
  { type = "choice_record", name = "awake_teleporter", stage = "supplier_awake_main", key = "teleporter", weight = function(f) return f.repeated("teleporter", 30) end, when = function(f) return (f.active("teleporter") and f.restlessness > 20) end },
  { type = "choice_record", name = "awake_otama", stage = "supplier_awake_main", key = "otama", weight = function(f) return f.repeated("otama", 30) end, when = function(f) return (f.active("otama") and f.active("flypanB") and (f.hour >= 6 and f.hour < 11)) end },
  { type = "choice_record", name = "awake_conga", stage = "supplier_awake_main", key = "conga", weight = function(f) return f.repeated("conga", 20) end, when = function(f) return (f.active("conga") and f.hunger < 50 and f.hour >= 15) end },
  { type = "choice_record", name = "awake_senpuki", stage = "supplier_awake_main", key = "senpuki", weight = function(f) return f.repeated("senpuki", 20) end, when = function(f) return (f.active("senpuki") and f.sleepiness > 30 and f.hour >= 17) end },
  { type = "choice_record", name = "awake_milk", stage = "supplier_awake_main", key = "milk", weight = function(f) return f.repeated("milk", 20) end, when = function(f) return (not f.offline and f.active("kotatsu") and f.active("reizouko") and f.draw("split") < gates.milk_split and f.active("milk") and f.hunger < 50 and f.hour < 15) end },
  { type = "choice_record", name = "awake_iceCream", stage = "supplier_awake_main", key = "iceCream", weight = function(f) return f.repeated("iceCream", 20) end, when = function(f) return (not f.offline and f.active("kotatsu") and f.active("reizouko") and not (f.draw("split") < gates.milk_split) and f.active("iceCream") and f.hunger < 50 and f.hour >= 12) end },
}

-- Replacements: a key the first supplier chose that another takes the place of, costing one draw. Those of a group are
-- tried in the order declared.
data:extend {
  { type = "replace", name = "eat_to_change", group = "second_supplier", from = "eat", when = function(f) return (f.in_nightwear and (f.hour >= 9 and f.hour < 15)) end, to = "change" },
  { type = "replace", name = "sleep_to_change", group = "second_supplier", from = "sleep", when = function(f) return not f.in_nightwear end, to = "change" },
}
