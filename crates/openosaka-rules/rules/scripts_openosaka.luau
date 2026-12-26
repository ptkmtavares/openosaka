-- The OpenOsaka layer's scripts: what the fallback picks only with `game.hidden_content`.

-- `doorbell` (hidden content): selecting it rings the bell (`Selection::Doorbell`); she stands a moment as if hearing
-- it, often astonished, goes out to answer and comes back. Out of the room she does neither the bath nor the kitchen, so
-- none of their sounds play.
data:extend {
  { type = "script", name = "doorbell", effect = "doorbell", run = function(a)
    maybe_face(a, gates.doorbell_startle, 0, 4, 1500)
    a.emit("stand", "1500t")
    go_out(a)
    a.emit("wait", "6000t")
    come_back(a)
  end },
}

