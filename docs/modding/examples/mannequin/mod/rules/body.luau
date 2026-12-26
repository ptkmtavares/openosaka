-- The game's clothes are drawn for her body. None of them fits the doll, so the wardrobe is what this file dresses it in.
data:extend { { type = "body", name = "mannequin" } }

-- Bare wood, the look the model has at rest. The game falls back to this garment, so it has to fit.
data:modify { type = "garment", name = "clothDefault", body = "mannequin", unset = { "node" } }
-- A coat of blue paint. Hirahira mode wears this one.
data:modify {
  type = "garment", name = "clothPink", body = "mannequin", unset = { "node" },
  pairs = { { "mannequin_wood", "MANNEQUIN_BLUE.tga" } },
}
