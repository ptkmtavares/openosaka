-- Clothing selection and appearance installation.

-- The body node variants a garment can select, and the textures of each.
data:extend {
  { type = "alternative", name = "osaka2003E", pairs = { { "osaka2003E_m0", "osaka_skinArm.tga" }, { "osaka2003E_m1", "osaka_skinBody.tga" }, { "osaka2003E_m4", "osaka_skinLeg.tga" }, { "osaka2003E_m5", "osaka_skinNeck.tga" } } },
  { type = "alternative", name = "osaka2003ENagasode" },
}

-- The wardrobe in the original's registry order (source `0042d8c0`); `ordinary_excluded` marks clothing left out in ordinary
-- mode. The install inputs of each garment (the node it shows, the body variant it selects and the material textures it sets)
-- are CONFIRMED, recorded from a live run of the original.
data:extend {
  { type = "garment", name = "chuchu", ordinary_excluded = true, node = "chuchu", alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodyChuchu.tga" }, { "osaka2003E_m4", "osaka_legChuchu.tga" } } },
  { type = "garment", name = "clothAzmanga", ordinary_excluded = true, node = "miniSkirt", alternative = 0, pairs = { { "miniSkirt_m4", "clothAzmanga.tga" }, { "osaka2003E_m0", "osaka_armAzmanga.tga" }, { "osaka2003E_m1", "osaka_skinAzmanga.tga" }, { "osaka2003E_m4", "osaka_legAzmanga.tga" } } },
  { type = "garment", name = "clothBlue", ordinary_excluded = true, node = "clothBlue", alternative = 0 },
  { type = "garment", name = "clothCheerLeader", ordinary_excluded = true, node = "miniSkirt", alternative = 0, pairs = { { "miniSkirt_m4", "clothCheerLeader.tga" }, { "osaka2003E_m0", "osaka_armCheerLeader.tga" }, { "osaka2003E_m1", "osaka_skinCheerLeader.tga" }, { "osaka2003E_m4", "osaka_legCheerLeader.tga" }, { "osaka2003E_m5", "osaka_neckCheerLeader.tga" } } },
  { type = "garment", name = "clothDefault", ordinary_excluded = false, node = "osaka_clothStandard", alternative = 0 },
  { type = "garment", name = "clothHatan", ordinary_excluded = true, node = "miniSkirt", alternative = 0, pairs = { { "miniSkirt_m4", "clothHatan.tga" }, { "osaka2003E_m0", "osaka_armHatan.tga" }, { "osaka2003E_m1", "osaka_skinHatan.tga" }, { "osaka2003E_m4", "osaka_legHatan.tga" }, { "osaka2003E_m5", "osaka_neckHatan.tga" } } },
  { type = "garment", name = "clothPink", ordinary_excluded = true, node = "clothPink2", alternative = 0, pairs = { { "clothPink2_clothPink_m0", "clothPink.tga" }, { "clothPink2m0", "clothPink.tga" } } },
  { type = "garment", name = "clothPink2", ordinary_excluded = true, node = "clothPink2", alternative = 0, pairs = { { "clothPink2_clothPink_m0", "clothOrange.tga" }, { "clothPink2m0", "clothOrange.tga" } } },
  { type = "garment", name = "clothTrainingA", ordinary_excluded = false, alternative = 0, pairs = { { "osaka2003E_m0", "osaka_armTrainingA.tga" }, { "osaka2003E_m1", "osaka_skinBodyTrainingA.tga" }, { "osaka2003E_m4", "osaka_legTrainingApsd.tga" }, { "osaka2003E_m5", "osaka_neckTrainingA.tga" } } },
  { type = "garment", name = "clothTrainingB", ordinary_excluded = false, alternative = 0, pairs = { { "osaka2003E_m0", "osaka_armTrainingB.tga" }, { "osaka2003E_m1", "osaka_skinBodyTrainingB.tga" }, { "osaka2003E_m4", "osaka_legTrainingBpsd.tga" }, { "osaka2003E_m5", "osaka_neckTrainingB.tga" } } },
  { type = "garment", name = "clothYamayuri", ordinary_excluded = true, node = "miniSkirt", alternative = 0, pairs = { { "miniSkirt_m4", "clothYamayuri.tga" }, { "osaka2003E_m0", "osaka_armYamayuri.tga" }, { "osaka2003E_m1", "osaka_skinYamayuri.tga" }, { "osaka2003E_m4", "osaka_legYamayuri.tga" } } },
  { type = "garment", name = "etona", ordinary_excluded = true, node = "etonaDress", alternative = 0, pairs = { { "osaka2003E_m0", "osaka_armEtona.tga" }, { "osaka2003E_m4", "osaka_legEtona.tga" }, { "osaka2003E_m5", "osaka_neckEtona.tga" } } },
  { type = "garment", name = "jazi", ordinary_excluded = false, node = "clothNagasode", alternative = 1, pairs = { { "clothNagasode_m0", "jazi.tga" }, { "clothNagasode_m1", "jazi.tga" } } },
  { type = "garment", name = "jaziYellow", ordinary_excluded = false, node = "clothNagasode", alternative = 1, pairs = { { "clothNagasode_m0", "jaziYellow.tga" }, { "clothNagasode_m1", "jaziYellow.tga" } } },
  { type = "garment", name = "leotard", ordinary_excluded = false, alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodyLeotard.tga" }, { "osaka2003E_m4", "osaka_legLeotard.tga" } } },
  { type = "garment", name = "momo", ordinary_excluded = true, node = "tightSkirt", alternative = 0, pairs = { { "osaka2003E_m0", "osaka_armMomo.tga" }, { "osaka2003E_m1", "osaka_skinMomo.tga" }, { "osaka2003E_m4", "osaka_legMomo.tga" }, { "osaka2003E_m5", "osaka_neckMomo.tga" } } },
  { type = "garment", name = "pajamaOrange", ordinary_excluded = false, node = "clothNagasode", alternative = 1, pairs = { { "clothNagasode_m0", "pajamaOrange.tga" }, { "clothNagasode_m1", "pajamaOrange.tga" } } },
  { type = "garment", name = "swim", ordinary_excluded = false, node = "katahimo", alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodySwim.tga" } } },
  { type = "garment", name = "swimNoSholder1", ordinary_excluded = false, alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodySwimNS1.tga" } } },
  { type = "garment", name = "swimNoSholder2", ordinary_excluded = false, alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodySwimNS2.tga" } } },
  { type = "garment", name = "swimSholder1", ordinary_excluded = false, node = "katahimo", alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodySwimSholder1.tga" }, { "osaka2003E_m4", "osaka_legSwimSholder1.tga" } } },
  { type = "garment", name = "swimSholder2", ordinary_excluded = false, node = "katahimo", alternative = 0, pairs = { { "osaka2003E_m1", "osaka_skinBodySwimSholder2.tga" } } },
}
