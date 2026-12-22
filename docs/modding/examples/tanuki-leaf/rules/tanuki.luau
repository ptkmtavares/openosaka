-- A tanuki changes shape with a leaf on its head. Osaka has a leaf and a head.
data:extend {
  -- The leaf: sold by the TV shop, worn on a joint of her head with a model of the mod's own.
  { type = "item", name = "tanukiLeaf", class = "accessory", price = 300 },
  { type = "accessory", name = "tanukiLeaf", bucket = 0, model = "TANUKILEAF", joint = "head",
    position = { 0, 2.05, 0.6 }, rotation = { 0.3, 0.6, 0 } },
  { type = "shop_card", name = "tanukiLeaf", texture = "TV_ITEM_TANUKILEAF" },

  -- The two clips compiled from seal.clip.json and check.clip.json.
  { type = "action", name = "tanuki-leaf:seal", kind = "clip", group = "tanukiSeal", zero_root = false },
  { type = "action", name = "tanuki-leaf:check", kind = "clip", group = "tanukiCheck", zero_root = false },

  -- The puff of smoke there is not: a game sound on the frame where she opens her eyes.
  { type = "audio_event", name = "tanuki-leaf:poof", sound = "ESP_000", trigger = "manual" },
  { type = "animation_marker", name = "tanuki-leaf:open", clip = "tanukiSeal", frame = 120 },
  { type = "script", name = "tanuki-leaf:pop", run = function(a)
    a.sound("tanuki-leaf:poof")
  end },
  { type = "marker_script", name = "tanuki-leaf:open", marker = "tanuki-leaf:open", script = "tanuki-leaf:pop" },
}

-- Puts the leaf on, waits for it to settle and makes the seal.
local function transform(a)
  a.wear("tanukiLeaf")
  a.emit("stand", "900t")
  a.cue("tanuki-leaf:seal")
  a.emit("stand", "700t")
end

data:extend {
  -- Most times she looks down at herself, then around, and takes the leaf off.
  { type = "script", name = "tanuki-leaf:nothing", run = function(a)
    transform(a)
    a.cue("tanuki-leaf:check")
    a.emit("stand", "1200t")
    a.unwear("tanukiLeaf")
  end },
  -- Sometimes she is sure it worked: she keeps the leaf and does the monkey's dance with a cat's mouth.
  { type = "script", name = "tanuki-leaf:monkey", run = function(a)
    transform(a)
    a.emit("face", 0, 10, 4000)
    for _ = 1, 4 do
      a.cue("monkey")
    end
    a.emit("stand", "1500t")
    a.unwear("tanukiLeaf")
  end },

  -- The mod takes one place in the pick of what she does with nothing queued, and picks the outcome itself.
  { type = "choice", name = "tanuki-leaf:outcome", source = "tanuki-leaf" },
  { type = "choice_stage", name = "tanuki-leaf:outcome", choice = "tanuki-leaf:outcome" },
  { type = "choice_record", name = "tanuki-leaf:nothing", stage = "tanuki-leaf:outcome",
    key = "tanuki-leaf:nothing", weight = 4 },
  { type = "choice_record", name = "tanuki-leaf:monkey", stage = "tanuki-leaf:outcome",
    key = "tanuki-leaf:monkey", weight = 1 },
  { type = "choice_record", name = "tanuki-leaf:try", stage = "fallback_awake", choice = "tanuki-leaf:outcome",
    weight = 30, when = function(f)
      return f.active("tanukiLeaf") and not f.latest_is("tanuki-leaf:nothing")
        and not f.latest_is("tanuki-leaf:monkey")
    end },
}
