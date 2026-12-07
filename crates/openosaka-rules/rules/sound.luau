-- Sound cues: which scene nodes fire a cue, the order the walker visits the scene models in, and the cue keys the
-- simulation raises by itself. Cue keys are the literal strings of the original's audio dispatch.

-- HGA `Sound` property nodes: the 18 cue handles of `FUN_0042d8c0`, `name` being the property base and `cue` the cue key,
-- in handle-slot order (`439e6d..43adf2`, slots `+0x164..+0x1a8`). A Sound node is an HGM transform whose render gate
-- (component 13, `+0x124`) an HGA control writes; a nonzero gate fires the cue handle (`00464dc0`) when the draw-tree
-- walker reaches the node through slot 5 (`00462f80`).
data:extend {
  { type = "sound_cue", name = "lightSaberSound", cue = "lightSaber" },
  { type = "sound_cue", name = "teleporterSound0", cue = "teleporterIn" },
  { type = "sound_cue", name = "teleporterSound1", cue = "teleporterOut" },
  { type = "sound_cue", name = "congaSound0", cue = "conga0" },
  { type = "sound_cue", name = "congaSound1", cue = "conga1" },
  { type = "sound_cue", name = "congaSound2", cue = "conga2" },
  { type = "sound_cue", name = "congaSound3", cue = "conga3" },
  { type = "sound_cue", name = "otamaSound", cue = "otama" },
  { type = "sound_cue", name = "bodyBladeSound", cue = "bodyBlade" },
  { type = "sound_cue", name = "doorOutSound", cue = "doorOut" },
  { type = "sound_cue", name = "doorInSound", cue = "doorIn" },
  { type = "sound_cue", name = "chairSound0", cue = "chair0" },
  { type = "sound_cue", name = "chairSound1", cue = "chair1" },
  { type = "sound_cue", name = "furoSound0", cue = "furo0" },
  { type = "sound_cue", name = "furoSound1", cue = "furo1" },
  { type = "sound_cue", name = "furoSound2", cue = "furo2" },
  { type = "sound_cue", name = "furoSound3", cue = "furo3" },
  { type = "sound_cue", name = "tvBrokenSound", cue = "tvBroken" },
}

-- Children of `renderRootMain` (the instance elements, one per model) in list order, read from the live original's rest
-- tree. The walker visits them in this order, so it is the cross-model order of simultaneous cues. Each element parents
-- its model root (`<item>Root`, the OSAKA model's `osaka2002`).
data:extend {
  { type = "sound_element", name = "room_root" },
  { type = "sound_element", name = "osaka_mdl_root" },
  { type = "sound_element", name = "door_root" },
  { type = "sound_element", name = "chair_root" },
  { type = "sound_element", name = "tv_root" },
  { type = "sound_element", name = "kotatsu_root" },
  { type = "sound_element", name = "bodyBlade_root" },
  { type = "sound_element", name = "domohornWinkle_root" },
  { type = "sound_element", name = "punchingBag_root" },
  { type = "sound_element", name = "bodyVac_root" },
  { type = "sound_element", name = "lightSaber_root" },
  { type = "sound_element", name = "papaMakura_root" },
  { type = "sound_element", name = "segway_root" },
  { type = "sound_element", name = "bodyVibrator_root" },
  { type = "sound_element", name = "teleporter_root" },
  { type = "sound_element", name = "conga_root" },
  { type = "sound_element", name = "houchou_root" },
  { type = "sound_element", name = "otama_root" },
  { type = "sound_element", name = "flypanB_root" },
  { type = "sound_element", name = "reizouko_root" },
  { type = "sound_element", name = "senpuki_root" },
  { type = "sound_element", name = "milk_root" },
  { type = "sound_element", name = "iceCream_root" },
  { type = "sound_element", name = "furin_root" },
  { type = "sound_element", name = "diabolos_root" },
}

-- The cues the simulation raises itself, by the event that raises them: the TV shop's jingle on its first active update
-- and its register on the purchase, and the doorbell chime.
data:extend {
  { type = "cue", name = "shop_open", key = "tvJingle" },
  { type = "cue", name = "shop_pay", key = "tvRegi" },
  { type = "cue", name = "doorbell", key = "chime" },
}
