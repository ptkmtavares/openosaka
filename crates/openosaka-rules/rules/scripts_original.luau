-- The action scripts of expansion `00445990`: the commands, walks and draws of each key, in the order the original performs
-- them. `a.draw()` is a normalized draw (compared with `f32(x)` or a gate: the original's `FCOMPS` literals are binary32),
-- `a.rand()` and `a.rolled` take raw 15-bit draws. A missing action origin stops the script; the draws made before it stay
-- consumed, as in the original.
--
-- The word `last` is the timing token of the clip replay that holds the final pose of `punchingBag03` and `lightSaber02`:
-- the literal at `0x505338` that the `punchingBag` builder (`push` at `0x447702`) and the `lightSaber` builder (`0x447d7f`,
-- `0x447e54`) push before the action name. The clip setter (`004031f0`) compares it with `last` and starts on the final
-- frame. It is not `continue` (`0x50532c`), which only the walk paths push.

-- `eat` and `furo` (body `0044a610`) leave through the door first ...
function go_out(a)
  a.walk_to("doorOut00", "both")
  a.cue("doorOut00")
  a.emit("roomOut", "out")
  a.cue("doorIn00")
end

-- ... and come back the same way.
function come_back(a)
  a.cue("doorOut00")
  a.emit("roomOut", "in")
  a.cue("doorIn00")
end

-- `milk` and `iceCream` (shared body) open the refrigerator, take their handle clip, and sit down.
function reizouko_open(a)
  a.walk_to("reizoukoOn00", "both")
  a.cue("reizoukoOn00")
end

function reizouko_sit(a)
  a.cue("reizoukoOn01")
  a.walk(-100, 100, "before")
  a.walk_to("eatDown00", "after")
  a.cue("eatDown00")
end

-- The flypan walk that `otama`, `change` and `houchou` open with and close with.
function kitchen_in(a)
  a.walk(150, -150, "before")
  a.walk(150, -400, "neither")
end

-- `kotatsu` and `papaMakura` (`00449d87`) share the way in and the way out.
function kotatsu_in(a)
  a.walk(-100, 100, "before")
  a.walk_to("kotatsuIn00", "after")
  if a.layer("openosaka") then
    local d1 = a.draw()
    if d1 < gates.kotatsu_purr then
      a.emit("face", 2500, 10, 1500)
    end
  end
  a.cue("kotatsuIn00")
end

function kotatsu_out(a)
  a.cue("kotatsuOut00")
  a.walk(-150, 0, "before")
  a.walk(-150, 150, "after")
end

-- `japanet` and `japanet_ed` (`0044a272`) share the way to the television.
function tv_down(a)
  a.walk_to("tvDown00", "both")
  a.cue("tvDown00")
  a.cue("japanet")
end

-- 00446734..00446760: walk to the stored sleepIn origin, then blend in.
function bed_in(a)
  a.walk_to("sleepIn", "both")
  a.emit("blend", 0, 40)
  a.cue("sleepIn")
end

-- `halfsleeping` and `houchou` share the sleepOut prefix.
function sleep_out(a)
  a.cue("sleepOut01")
  a.cue("sleepOut05")
  a.cue("sleepOut06")
  a.cue("sleepOut07")
  a.cue("sleepOutL07")
end

-- 00445a5e..00445af2
data:extend {
  { type = "script", name = "stand", run = function(a)
    a.emit("stand", "10000t")
  end },
}

-- 00445c86..00445d74
data:extend {
  { type = "script", name = "wash", run = function(a)
    a.walk_drawn("both")
    a.cue("washHands00")
    a.emit("washHands01", "15000t")
  end },
}

-- 00445d80..00445e52
data:extend {
  { type = "script", name = "hiji", run = function(a)
    a.cue("hiji00")
    a.emit("wait", "5000t")
  end },
}

-- 00445e5e..00445ece
data:extend {
  { type = "script", name = "hechyo", run = function(a)
    a.cue("hechyo01")
  end },
}

-- 00445eda..00446024: FCOMPS 0.7, TEST AH,1.
data:extend {
  { type = "script", name = "senti", run = function(a)
    local d1 = a.draw()
    if d1 < f32(0.7) then
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.senti_gloom then
          a.emit("face", 483, 12, 4000)
        end
      end
      a.cue("senti00")
    else
      if a.layer("openosaka") then
        local d3 = a.draw()
        if d3 < gates.senti_gloom then
          a.emit("face", 2150, 12, 3750)
        end
      end
      a.cue("senti01")
    end
    a.emit("wait", "3000t")
  end },
}

-- 00445b15..00445c81: below 0.2 takes the monkey pose, else a raw draw modulo three picks the teijin variant.
data:extend {
  { type = "script", name = "dance", run = function(a)
    a.walk_drawn("both")
    local d1 = a.draw()
    if d1 < gates.dance_monkey then
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.gesture_purr then
          a.emit("face", 0, 10, 10000)
        end
      end
      a.emit("monkey", "10000t")
    else
      if a.layer("openosaka") then
        local d3 = a.draw()
        if d3 < gates.gesture_purr then
          a.emit("face", 0, 10, 10000)
        end
      end
      a.rolled("teijin00", 3, 0)
    end
    a.emit("stand", "5000t")
  end },
}

-- 00446513..00446700: numeric producer 0044c8b0, not action-object target 0044c840.
data:extend {
  { type = "script", name = "box", run = function(a)
    a.walk_drawn("both")
    a.cue("box00")
    a.emit("box02", "10")
    local d1 = a.draw()
    if d1 < f32(0.1) then
      a.cue("box03")
      a.emit("box02", "3")
    else
      a.cue("box01")
    end
  end },
}

-- 00446030..004464df: action-object origin `roll00`, then one branch draw.
data:extend {
  { type = "script", name = "roll", effect = "roll", run = function(a)
    a.walk_to("roll00", "both")
    a.cue("roll00")
    local d1 = a.draw()
    if d1 < f32(0.4) then
      a.emit("wait", "20000t")
      a.cue("roll01")
      a.emit("wait", "5000t")
      a.cue("roll03")
      a.emit("wait", "5000t")
      a.cue("roll04")
      a.emit("wait", "5000t")
      a.cue("roll05")
    elseif d1 < f32(0.8) then
      a.emit("wait", "5000t")
      a.cue("roll01")
      a.emit("wait", "30000t")
      a.cue("roll03")
      a.emit("wait", "5000t")
      a.cue("roll04")
      a.emit("wait", "5000t")
      a.cue("roll05")
    else
      a.emit("wait", "5000t")
      a.cue("roll01")
      a.cue("roll04")
      a.emit("wait", "20000t")
      a.cue("roll05")
    end
  end },
}

-- The original's `chair` (00447109..00447401): one draw picks the chair or the ride, a second the chair variant. After
-- `chairRide00` the ride draws once more: below 0.5 it queues `chairRide00` again, below 0.7 `chairRide01`, else
-- nothing. Source: `0044733d`.
data:extend {
  { type = "script", name = "chair", run = function(a)
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.walk_to("chairDown00", "both")
      a.cue("chairDown00")
      local d2 = a.draw()
      if d2 < f32(0.5) then
        if a.layer("openosaka") then
          local d3 = a.draw()
          if d3 < gates.desk_chair_gloom then
            a.emit("face", 0, 12, 6000)
          end
        end
        a.cue("chair02")
        a.emit("chair04", 3)
        a.cue("chair03")
      else
        a.emit("chair01", 6)
        a.cue("chair00")
      end
      a.cue("chairUp00")
    else
      a.walk_to("chairRideOn00", "both")
      a.cue("chairRideOn00")
      a.cue("chairRide00")
      local d4 = a.draw()
      if d4 < f32(0.5) then
        a.cue("chairRide00")
      elseif d4 < f32(0.7) then
        if a.layer("openosaka") then
          local d5 = a.draw()
          if d5 < gates.chair_fall_face then
            a.emit("face", 9667, 4, 1833)
          end
        end
        if a.layer("openosaka") then
          local d6 = a.draw()
          if d6 < gates.chair_floor_face then
            a.emit("face", 11500, 12, 3000)
          end
        end
        a.cue("chairRide01")
      end
      a.cue("chairRideOff00")
    end
  end },
}

-- Key 0x50d174 (eat), body 0044a610; no RNG.
data:extend {
  { type = "script", name = "eat", effect = "eat", run = function(a)
    go_out(a)
    a.emit("wait", "15000t")
    come_back(a)
  end },
}

-- Key 0x50d16c (furo), body 0044a610; consumes one draw at each of four tests.
data:extend {
  { type = "script", name = "furo", run = function(a)
    go_out(a)
    a.emit("wait", "4000t")
    a.cue("furo00")
    a.emit("wait", "3000t")
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.cue("furo01")
    end
    a.emit("wait", "5000t")
    local d2 = a.draw()
    if d2 < f32(0.8) then
      a.cue("furo02")
    end
    a.emit("wait", "1000t")
    local d3 = a.draw()
    if d3 < f32(0.1) then
      a.cue("furo03")
    end
    a.emit("wait", "5000t")
    local d4 = a.draw()
    if d4 < f32(0.5) then
      a.cue("furo00")
    end
    a.emit("wait", "3000t")
    come_back(a)
  end },
}

-- Key 0x50bed0 (punchingBag); body from 00447644; FCOMPS 0.5 with TEST AH,1.
data:extend {
  { type = "script", name = "punchingBag", run = function(a)
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.walk_to("punchingBagP03", "both")
      a.cue("punchingBagP03")
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.proud_purr then
          a.emit("face", 2000, 10, 8000)
        end
      end
      a.cue("punchingBag03")
      a.emit("wait", "20000t")
      a.emit("punchingBag03", "last")
      a.emit("blend", 0, 30)
      a.cue("punchingBag05")
    else
      a.walk_to("punchingBag04", "both")
      a.cue("punchingBag04")
      a.emit("wait", "10000t")
    end
  end },
}

-- Key 0x50bf14 (bodyBlade); body from 00447847; the literal 0.3 draw chooses the short (`>=`) or numeric (`<`) body.
data:extend {
  { type = "script", name = "bodyBlade", run = function(a)
    a.walk_to("bodyBladeHandleP01", "both")
    a.cue("bodyBladeHandleP01")
    a.cue("bodyBladeHandle01")
    a.cue("bodyBladeHandleL01")
    a.walk(250, 100, "both")
    local d1 = a.draw()
    if d1 >= gates.body_blade_extra then
      a.cue("bodyBlade00")
      a.cue("bodyBlade01")
      a.walk(0, 200, "both")
      a.cue("bodyBlade01")
    else
      a.cue("bodyBlade02")
      a.emit("bodyBlade03", 250, -100)
      a.emit("bodyBlade03", -200, -100)
      a.emit("bodyBlade03", -200, 250)
      a.emit("bodyBlade03", 250, 100)
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.proud_purr then
          a.emit("face", 6000, 10, 4000)
        end
      end
      a.cue("bodyBlade04")
    end
    a.walk_to("bodyBladeReleaseP00", "both")
    a.cue("bodyBladeReleaseP00")
    a.cue("bodyBladeRelease00")
  end },
}

-- Key 0x50be90 (lightSaber): handle pose, numeric walk (200,200), then the literal 0.5 draw adds one extra leg.
data:extend {
  { type = "script", name = "lightSaber", run = function(a)
    a.walk_to("lightSaberHandle00", "both")
    a.cue("lightSaberHandle00")
    a.cue("lightSaberHandleL00")
    a.walk(200, 200, "both")
    if a.layer("openosaka") then
      local d1 = a.draw()
      if d1 < gates.light_saber_startle then
        a.emit("face", 3000, 4, 1500)
      end
    end
    a.cue("lightSaber00")
    if a.layer("openosaka") then
      local d2 = a.draw()
      if d2 < gates.proud_purr then
        a.emit("face", 0, 10, 750)
      end
    end
    a.emit("lightSaber01", "10")
    a.emit("blend", 0, 15)
    a.cue("lightSaber02")
    a.emit("wait", "10000t")
    a.emit("lightSaber02", "last")
    local d3 = a.draw()
    if d3 < f32(0.5) then
      a.walk(-100, 200, "both")
      a.cue("lightSaber02")
      a.emit("wait", "5000t")
      a.emit("lightSaber02", "last")
    end
    a.walk_to("lightSaberReleaseP00", "both")
    a.cue("lightSaberReleaseP00")
    a.cue("lightSaberRelease00")
  end },
}

-- Key 0x50be14 (bodyVibrator): one draw before the final pulse; no other RNG.
data:extend {
  { type = "script", name = "bodyVibrator", run = function(a)
    a.walk_to("bodyVibratorOn00", "both")
    a.cue("bodyVibratorOn00")
    a.emit("bodyVibrator00", "10")
    a.emit("bodyVibrator01", "20")
    a.emit("bodyVibrator00", "10")
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.emit("bodyVibrator01", "10")
    end
    a.cue("bodyVibratorOff00")
  end },
}

-- Key 0x50beb0 (bodyVac): handle pose, two numeric (310,30) walks, release pose; no RNG.
data:extend {
  { type = "script", name = "bodyVac", effect = "grooming", run = function(a)
    a.walk_to("bodyVacHandle00", "both")
    a.cue("bodyVacHandle00")
    a.cue("bodyVacHandleL00")
    a.walk(310, 30, "before")
    a.walk_to("bodyVac00", "after")
    a.cue("bodyVac00")
    a.cue("bodyVac01")
    a.cue("bodyVac01")
    a.cue("bodyVac01")
    a.cue("bodyVac02")
    a.walk(310, 30, "before")
    a.walk_to("bodyVacReleaseP00", "after")
    a.cue("bodyVacReleaseP00")
    a.cue("bodyVacRelease00")
  end },
}

-- Key 0x50bef0 (domohornWinkle): handle pose, numeric walks around two monkey pulses; no RNG.
data:extend {
  { type = "script", name = "domohornWinkle", effect = "grooming", run = function(a)
    a.walk_to("domohornHandle00", "both")
    a.cue("domohornHandle00")
    a.cue("domohornHandleL00")
    a.walk(0, 200, "both")
    a.emit("monkey", "10")
    a.walk(250, 100, "both")
    a.emit("monkey", "5")
    a.walk_to("domohornReleaseP00", "both")
    a.cue("domohornReleaseP00")
    a.cue("domohornRelease00")
  end },
}

-- Key 0x50bdf4 (teleporter): the literal 0.7 draw picks teleporter01, or the teleporter00 pair with wait and doorIn00.
data:extend {
  { type = "script", name = "teleporter", effect = "teleporter", run = function(a)
    a.walk_to("teleporterHandle00", "both")
    a.cue("teleporterHandle00")
    a.cue("teleporterHandleL00")
    local d1 = a.draw()
    if d1 >= f32(0.7) then
      a.walk_to("teleporter01", "both")
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.teleport_startle then
          a.emit("face", 3150, 4, 1000)
        end
      end
      if a.layer("openosaka") then
        local d3 = a.draw()
        if d3 < gates.teleport_startle then
          a.emit("face", 6233, 4, 1000)
        end
      end
      if a.layer("openosaka") then
        local d4 = a.draw()
        if d4 < gates.teleport_startle then
          a.emit("face", 8817, 4, 1000)
        end
      end
      if a.layer("openosaka") then
        local d5 = a.draw()
        if d5 < gates.teleport_startle then
          a.emit("face", 11983, 4, 1000)
        end
      end
      if a.layer("openosaka") then
        local d6 = a.draw()
        if d6 < gates.teleport_startle then
          a.emit("face", 19650, 4, 1000)
        end
      end
      a.cue("teleporter01")
    else
      a.walk_to("teleporter00", "both")
      if a.layer("openosaka") then
        local d7 = a.draw()
        if d7 < gates.teleport_startle then
          a.emit("face", 3150, 4, 1000)
        end
      end
      a.cue("teleporter00")
      a.walk_to("teleporter00", "both")
      if a.layer("openosaka") then
        local d8 = a.draw()
        if d8 < gates.teleport_startle then
          a.emit("face", 3150, 4, 1000)
        end
      end
      a.cue("teleporter00")
      a.walk_to("teleporter02", "both")
      a.cue("teleporter02")
      a.emit("wait", "5000t")
      a.cue("doorIn00")
    end
    a.walk_to("teleporterReleaseP00", "both")
    a.cue("teleporterReleaseP00")
    a.cue("teleporterRelease00")
  end },
}

-- Key 0x50bd4c (senpuki): on-pose walk, one literal 0.5 draw for the optional senpuki01 pulse.
data:extend {
  { type = "script", name = "senpuki", run = function(a)
    a.walk_to("senpukiOn00", "both")
    a.cue("senpukiOn00")
    a.cue("senpuki00")
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.cue("senpuki01")
    end
    a.cue("senpukiOff00")
  end },
}

-- Key 0x50bd30 (milk); the literal draw after eatDown00 picks the variant. The draw is made where the variant
-- is used (nothing between can fail).
data:extend {
  { type = "script", name = "milk", run = function(a)
    reizouko_open(a)
    a.cue("milkHandle00")
    reizouko_sit(a)
    a.cue("milk00")
    a.cue("milk01")
    a.cue("milk01")
    local d1 = a.draw()
    if d1 >= f32(0.5) then
      a.cue("milk02")
    else
      a.emit("wait", "2000t")
      a.cue("milk01")
    end
    a.cue("eatUp00")
    a.emit("eaten", "milk")
    a.cue("milkRelease00")
    a.walk(-100, 100, "both")
  end },
}

-- Key 0x50bcf4 (iceCream); the literal draw after eatDown00 decides the extra `iceCream02` cue.
data:extend {
  { type = "script", name = "iceCream", run = function(a)
    reizouko_open(a)
    a.cue("iceCreamHandle00")
    reizouko_sit(a)
    if a.layer("openosaka") then
      local d1 = a.draw()
      if d1 < gates.ice_cream_purr then
        a.emit("face", 0, 10, 5500)
      end
    end
    a.cue("iceCream00")
    a.cue("iceCream02")
    if a.layer("openosaka") then
      local d2 = a.draw()
      if d2 < gates.ice_cream_freeze then
        a.emit("face", 0, 12, 2000)
      end
    end
    a.cue("iceCream02")
    a.emit("wait", "3000t")
    a.cue("iceCream02")
    local d3 = a.draw()
    if d3 < gates.ice_cream_extra then
      a.cue("iceCream02")
    end
    a.cue("iceCreamRelease00")
    a.emit("wait", "3000t")
    a.emit("eaten", "iceCream")
    a.cue("eatUp01")
    a.walk(-100, 100, "both")
  end },
}

-- Key 0x50bda0 (otama): three literal draws select otama00/otama01; the body walks around the flypan pair.
data:extend {
  { type = "script", name = "otama", effect = "relax", run = function(a)
    kitchen_in(a)
    a.cue("otamaHandle00")
    a.cue("flypanBHandle00")
    a.walk(150, -150, "neither")
    a.walk_to("doorOut00", "after")
    a.cue("doorOut00")
    a.emit("roomOut", "out")
    a.cue("doorIn00")
    a.emit("roomOut", "out2")
    a.emit("roomOut", "in")
    local d1 = a.draw()
    if d1 >= gates.otama_variant then
      a.cue("otama01")
    else
      a.cue("otama00")
    end
    local d2 = a.draw()
    if d2 >= gates.otama_variant then
      a.cue("otama01")
    else
      a.cue("otama00")
    end
    a.emit("wait", "3000t")
    local d3 = a.draw()
    if d3 >= gates.otama_third then
      a.cue("otama01")
    else
      a.cue("otama00")
    end
    a.emit("wait", "5000t")
    a.emit("roomOut", "out")
    a.cue("doorOut00")
    a.emit("roomOut", "in")
    a.cue("doorIn00")
    kitchen_in(a)
    a.cue("flypanBRelease00")
    a.cue("otamaRelease00")
    a.walk(150, -150, "after")
  end },
}

-- Key 0x50be38 (segway): one literal 0.9 draw selects the segwayOn01 or segwayOn00 body; both share the tail.
data:extend {
  { type = "script", name = "segway", run = function(a)
    local d1 = a.draw()
    if d1 >= f32(0.9) then
      a.walk_to("segwayOn01", "both")
      a.cue("segwayOn01")
      a.cue("segwayOnL01")
      a.emit("blend", 0, 20)
      a.emit("segway05", 0, 200)
      a.cue("segway06")
      a.emit("blend", 0, 20)
      a.emit("segway05", 350, 250)
      a.emit("blend", 0, 10)
      a.cue("segwayOff03")
    else
      a.walk_to("segwayOn00", "both")
      a.cue("segwayOn00")
      a.cue("segwayOnL00")
      a.cue("segwayOnLL00")
      a.emit("blend", 0, 30)
      local d2 = a.draw()
      if d2 >= f32(0.7) then
        a.emit("segway01", 0, 200)
        a.cue("segway04")
      else
        a.emit("segway02", -200, 200)
        a.emit("blend", 0, 30)
        a.emit("segway01", 250, 200)
        a.emit("blend", 0, 30)
        a.emit("segway02", -200, 200)
        a.emit("blend", 0, 30)
        a.emit("segway01", 170, 200)
        a.emit("blend", 0, 15)
        a.emit("segway02", 170, -400)
        a.emit("blend", 0, 30)
        a.emit("segway03", 170, 200)
        a.emit("blend", 0, 15)
        a.emit("segway01", -200, 200)
        a.emit("blend", 0, 30)
        a.emit("segway03", 250, 200)
        a.emit("blend", 0, 30)
        a.emit("segway01", 0, 200)
      end
    end
    a.emit("segway00", "2000t")
    a.emit("blend", 0, 30)
    a.at_origin("segway01", "segwayOffPP02")
    a.emit("blend", 0, 10)
    a.cue("segwayOffPP02")
    a.cue("segwayOffP02")
    a.cue("segwayOff02")
  end },
}

-- 00449d87: kotatsu; its way in and out are shared with papaMakura, the draw after kotatsuIn00 picks the variant.
data:extend {
  { type = "script", name = "kotatsu", effect = "relax", run = function(a)
    kotatsu_in(a)
    local d1 = a.draw()
    if d1 < f32(0.1) then
      if a.layer("openosaka") then
        a.cue("kotatsu00")
        a.emit("wait", "8000t")
      else
        a.emit("wait", "15000t")
      end
    elseif d1 < f32(0.5) then
      a.cue("kotatsu03")
      a.emit("kotatsu04", "10000t")
      a.cue("kotatsu05")
    elseif d1 < f32(0.8) then
      a.cue("kotatsu06")
      if a.layer("openosaka") then
        a.cue("kotatsu08")
        a.cue("kotatsu10")
        a.cue("kotatsu10")
        a.cue("kotatsu10")
        a.cue("kotatsu10")
        a.cue("kotatsu09")
      else
        a.emit("wait", "15000t")
      end
      if a.layer("openosaka") then
        local d2 = a.draw()
        if d2 < gates.kotatsu_purr then
          a.emit("face", 10000, 10, 5000)
        end
      end
      a.cue("kotatsu07")
    else
      a.emit("wait", "10000t")
      a.cue("kotatsu01")
      a.emit("wait", "30000t")
      a.cue("kotatsu02")
      a.emit("wait", "10000t")
    end
    kotatsu_out(a)
  end },
}

-- 00449d87: papaMakura; the draw after kotatsuIn00 picks `papaMakura01` below 0.5, else `papaMakura03`.
data:extend {
  { type = "script", name = "papaMakura", effect = "relax", run = function(a)
    kotatsu_in(a)
    a.cue("papaMakura00")
    local d1 = a.draw()
    if d1 < f32(0.5) then
      a.cue("papaMakura01")
    else
      a.cue("papaMakura03")
    end
    a.emit("wait", "5000t")
    a.emit("papaMakura02", "30000t")
    if a.layer("openosaka") then
      local d2 = a.draw()
      if d2 < gates.papa_makura_purr then
        a.emit("face", 1667, 10, 6000)
      end
    end
    a.cue("papaMakura04")
    kotatsu_out(a)
  end },
}

-- Shared japanet body 0044a272: the plain key ends with `tvUp00`.
data:extend {
  { type = "script", name = "japanet", run = function(a)
    tv_down(a)
    a.emit("wait", "2000t")
    a.cue("tvUp00")
  end },
}

-- Shared japanet body 0044a272: the `_ed` key runs the ending and the new television.
data:extend {
  { type = "script", name = "japanet_ed", run = function(a)
    tv_down(a)
    a.emit("wait", "1000t")
    a.cue("ending")
    a.emit("wait", "7000t")
    if a.layer("openosaka") then
      a.emit("face", 0, 4, 2500, 12, 3000)
    end
    a.cue("tvBroken00")
    a.emit("wait", "13000t")
    if a.layer("openosaka") then
      local d1 = a.draw()
      if d1 < gates.tv_new_purr then
        a.emit("face", 5000, 10, 5500)
      end
    end
    a.cue("tvNew00")
  end },
}

-- Key 0x50d164 (change); body 00446e57..004470ae; byte +5d selects the callback sequence.
data:extend {
  { type = "script", name = "change", effect = "change", run = function(a)
    kitchen_in(a)
    if a.in_nightwear then
      local d1 = a.draw()
      if d1 < f32(0.8) then
        a.emit("changeAcce", "select")
      end
      a.cue("changeCloth")
    else
      a.cue("changeAcce")
      a.emit("changeCloth", "pajama")
    end
    a.emit("wait", "10000t")
    a.walk(150, -150, "after")
  end },
}

-- Going to bed: with hidden content she sometimes cannot settle. She sits on the edge of the bed (`sleepIn` cut at
-- 2250 ms), stands up again (`sleepOut`), wanders to a spot of the room, stands there a moment and goes to bed as
-- usual. Source: frame 135 of `osakaSleepIn00` and frame 0 of `osakaSleepOut00` are the same pose.
data:extend {
  { type = "script", name = "sleep", effect = "sleep", run = function(a)
    if a.layer("openosaka") then
      local d1 = a.draw()
      if d1 < gates.bed_hesitate then
        a.walk_to("sleepIn", "both")
        a.emit("blend", 0, 40)
        a.emit("sleepIn", "2250t")
        a.cue("sleepOut")
        a.walk_drawn("before")
        if a.layer("openosaka") then
          local d2 = a.draw()
          if d2 < gates.bed_gloom then
            a.emit("face", 0, 12, 2000)
          end
        end
        a.emit("stand", "2000t")
        bed_in(a)
      else
        a.walk_to("sleepIn", "both")
        a.emit("blend", 0, 40)
        a.cue("sleepIn")
      end
    else
      a.walk_to("sleepIn", "both")
      a.emit("blend", 0, 40)
      a.cue("sleepIn")
    end
  end },
}

-- Key 0x50d180 (resleep).
data:extend {
  { type = "script", name = "resleep", run = function(a)
    a.cue("sleepOut01")
    a.emit("wait", "10000t")
    a.cue("sleepOut02")
    a.emit("sleep", "10000t")
  end },
}

-- Key 0x50d178 (wakeup): two raw RNG draws reduced modulo five.
data:extend {
  { type = "script", name = "wakeup", effect = "wakeup", run = function(a)
    a.cue("sleepOut01")
    a.rolled("sleepOut03", 5, 0)
    a.cue("sleepOut05")
    a.cue("sleepOut06")
    a.cue("sleepOut07")
    a.rolled("sleepOut08", 5, 0)
    a.cue("sleepOut09")
    a.cue("sleepOutL09")
  end },
}

-- Key 0x50d1a8 (sleeping): asm 0x446828..0x446884 pushes one `sleep 20000t`; no RNG.
data:extend {
  { type = "script", name = "sleeping", run = function(a)
    a.emit("sleep", "20000t")
  end },
}

-- Key 0x50d198 (sleepingmove): the draw picks the `sleepUp00` sequence below 0.2, `sleep04` at or above 0.6, else
-- `sleep03`.
data:extend {
  { type = "script", name = "sleepingmove", run = function(a)
    a.emit("sleep", "5000t")
    a.cue("sleep01")
    local d1 = a.draw()
    if d1 < gates.sleep_up then
      a.cue("sleepUp00")
      a.emit("wait", "10000t")
      a.cue("sleepUp01")
    elseif d1 >= gates.sleep_special then
      a.emit("sleep04", 5)
    else
      a.cue("sleep03")
    end
    a.cue("sleep02")
    a.emit("sleep", "10000t")
  end },
}

-- Key 0x50c274 (osageChiyo): the body of `sleepingmove` with the `sleepUp00` branch always taken. The original still
-- makes the draw, so it stays in the script as an arm that always holds.
data:extend {
  { type = "script", name = "osageChiyo", run = function(a)
    a.emit("sleep", "5000t")
    a.cue("sleep01")
    a.draw() -- consumed and ignored
    a.cue("sleepUp00")
    a.cue("osageChiyoOn00")
    a.emit("osageChiyo00", 250, 100)
    a.emit("osageChiyo00", -200, 250)
    a.emit("osageChiyo00", -200, -100)
    a.emit("osageChiyo00", 250, -100)
    a.at_origin("osageChiyo00", "osageChiyoOff00")
    a.cue("osageChiyoOff00")
    a.cue("sleepUp01")
    a.cue("sleep02")
    a.emit("sleep", "10000t")
  end },
}

-- Key 0x50d188 (halfsleeping): the sleepOut prefix, two destinations, then sleep in.
data:extend {
  { type = "script", name = "halfsleeping", run = function(a)
    sleep_out(a)
    a.walk_drawn("before")
    a.walk(-150, 100, "neither")
    a.walk_drawn("neither")
    a.emit("blend", 0, 50)
    a.walk_to("sleepInSleep00", "after")
    a.cue("sleepInSleep00")
    a.emit("sleep", "10000t")
  end },
}

-- Key 0x50bdbc (houchou): the sleepOut prefix, the flypan walk, two destinations between monkey sleeps.
data:extend {
  { type = "script", name = "houchou", run = function(a)
    sleep_out(a)
    kitchen_in(a)
    a.cue("houchouHandle00")
    a.walk(150, -150, "neither")
    a.walk_drawn("after")
    a.emit("monkeySleep00", "10000t")
    a.walk_drawn("both")
    a.emit("monkeySleep00", "10000t")
    a.walk(150, -150, "neither")
    a.walk(150, -400, "neither")
    a.cue("houchouRelease00")
    a.walk(150, -150, "neither")
  end },
}

-- 00449424..004496da: helper 452020 then source-order variants. The `conga05` arm compares in double precision.
data:extend {
  { type = "script", name = "conga", run = function(a)
    a.walk_to("congaOn00", "both")
    a.cue("congaOn00")
    a.cue("conga00")
    local d1 = a.draw()
    if d1 < gates.conga_02 then
      a.rolled("conga02", 4, 10)
    elseif d1 < gates.conga_05 then
      a.rolled("conga05", 2, 2)
      a.rolled("conga01", 4, 7)
    else
      a.rolled("conga05", 4, 7)
    end
    a.cue("conga06")
    if a.layer("openosaka") then
      local d2 = a.draw()
      if d2 < gates.proud_purr then
        a.emit("face", 0, 10, 2333)
      end
    end
    a.cue("conga03")
    a.cue("congaOff00")
  end },
}

