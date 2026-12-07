-- The TV shop (`00425ad0`): its clips, its timing and the money dial. The geometry of the TV's click region and the
-- digit extraction of the dial stay in code: they are integer arithmetic tied to the original's layout.
data:extend {
  {
    type = "shop",
    name = "shop",

    -- TV presentation clips (source members `TSU_HANTV`, `TSU_HANTVENDING`, `TVANIMATETEXTURE`); the third is the sale
    -- board clip `S+90` (`004257a0` queues `TVAnimateTexture`).
    normal_clip = "tsu_hanTV",
    ending_clip = "tsu_hanTVEnding",
    animate_clip = "TVAnimateTexture",

    -- Rate at which the displayed balance approaches the wallet, in money units per millisecond. Source: `00425d4f`,
    -- `004e5640`.
    countdown_rate = 14.2497,
    -- Delay in milliseconds before closing the completed or expired offer. Source: `00425df1`, `004e563c`.
    close_after_ms = 2000,
    -- The item spin global `0x51d554` gains this per shop update (`4e4374`).
    spin_step = 0.01,

    -- Rate assigned to each dial wheel when it is loaded.
    dial_initial_rate = 1000,
    -- Scale of a wheel's elapsed time into the easing phase. Source: `004244f0`, `004e5608`.
    dial_ease_rate = 0.030002998,
    -- Phase at which a wheel reaches its target without easing. Source: `004244f0`, `004e560c`.
    dial_ease_limit = 3.5,
    -- Initial amplitude of the wheel's eased offset. Source: `004244f0`, `004e5618`.
    dial_ease_base = 0.3,
    -- Decrease in the wheel's eased offset amplitude per phase unit. Source: `004244f0`, `004e5614`.
    dial_ease_curve_rate = 0.05,
    -- Angular scale of the wheel's easing cosine. Source: `004244f0`, `004e5610`.
    dial_ease_angle = 3.1415925,

    -- Local translation of the TV element chain stored at the TV clip object's construction (`00403040` copies `00402c10`
    -- into object `+18`): `TVwaku`'s HGM local translation `(-16000, 11919.09375, 10000)` with identity rotation (live
    -- words `c67a0000 463a3c60 461c4000` at `+0x48..+0x50`).
    chain_translation = { -16000, 11919.094, 10000 },
  },
}
