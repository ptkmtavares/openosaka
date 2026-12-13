-- The scene's asset catalogs: which models the scene loads, which model and scene element each item receiver owns, and which
-- textures the shop and the ending bind. Names are the content's catalog names (uppercase) or the registry's keys.

data:extend {
  { type = "face", name = "face_1", slot = 1, texture = "OSAKA_FACE_1" },
  { type = "face", name = "face_2", slot = 2, texture = "OSAKA_FACE_2" },
  { type = "face", name = "face_3", slot = 3, texture = "OSAKA_FACE_3" },
  { type = "face", name = "face_4", slot = 4, texture = "OSAKA_FACE_4" },
  { type = "face", name = "face_5", slot = 5, texture = "OSAKA_FACE_5" },
  { type = "face", name = "face_6", slot = 6, texture = "OSAKA_FACE_6" },
  { type = "face", name = "face_7", slot = 7, texture = "OSAKA_FACE_7" },
  { type = "face", name = "face_8", slot = 8, texture = "OSAKA_FACE_8" },
  { type = "face", name = "face_9", slot = 9, texture = "OSAKA_FACE_9" },
  { type = "face", name = "face_10", slot = 10, texture = "OSAKA_FACE_10" },
  { type = "face", name = "face_11", slot = 11, texture = "OSAKA_FACE_11" },
  { type = "face", name = "face_12", slot = 12, texture = "OSAKA_FACE_12" },
}

-- Models the reference (fixture replay) scene loads; the garment models installed for the autonomous simulation's
-- appearance; and the source models the autonomous scene uses, which include every `004e550c` item model, all loaded at
-- startup by the original (`0042cd60`).
data:extend {
  { type = "model_set", name = "selected", models = { "ROOM", "OSAKA", "CHAIR", "CONGA", "DOMOHORNWINKLE", "DOOR", "DYNAMICSCLOTHPINK", "KOTATSU", "TV" } },
  { type = "model_set", name = "garments", models = { "CLOTH", "OSAKANAGASODE", "DYNAMICSCLOTHPINK", "DYNAMICSCLOTHBLUE", "CHUCHU", "KATAHIMO", "MINISKIRT", "NAGASODE", "TIGHTSKIRT", "ETONADRESS" } },
}
data:extend {
  { type = "model_set", name = "autonomous", models = {
    "ROOM",
    "OSAKA",
    "CHAIR",
    "CONGA",
    "DOMOHORNWINKLE",
    "DOOR",
    "DYNAMICSCLOTHPINK",
    "KOTATSU",
    "TV",
    "CLOTH",
    "OSAKANAGASODE",
    "DYNAMICSCLOTHBLUE",
    "CHUCHU",
    "KATAHIMO",
    "MINISKIRT",
    "NAGASODE",
    "TIGHTSKIRT",
    "ETONADRESS",
    "BODYBLADE",
    "BODYVAC",
    "BELTVIBRATOR",
    "DIABOLOS",
    "FLYPANB",
    "FURIN",
    "HOUCHOU",
    "ICECREAM",
    "LIGHTSABER",
    "MILK",
    "OTAMA",
    "PAPAMAKURA",
    "PUNCHINGBAG",
    "REIZOUKO",
    "SEGWAY",
    "SENPUKI",
    "TELEPORTER"
  } },
}

-- Item receivers (`004e550c`) as `name` (the receiver key), `model` and `element` (the instance root). The element is the
-- instance root; the model's HGM root `<key>Root` attaches under it and carries the model's own `*Init` placement and HGM
-- attribute gates.
data:extend {
  { type = "item_model", name = "door", model = "DOOR", element = "door_root" },
  { type = "item_model", name = "chair", model = "CHAIR", element = "chair_root" },
  { type = "item_model", name = "tv", model = "TV", element = "tv_root" },
  { type = "item_model", name = "kotatsu", model = "KOTATSU", element = "kotatsu_root" },
  { type = "item_model", name = "bodyBlade", model = "BODYBLADE", element = "bodyBlade_root" },
  { type = "item_model", name = "domohornWinkle", model = "DOMOHORNWINKLE", element = "domohornWinkle_root" },
  { type = "item_model", name = "punchingBag", model = "PUNCHINGBAG", element = "punchingBag_root" },
  { type = "item_model", name = "bodyVac", model = "BODYVAC", element = "bodyVac_root" },
  { type = "item_model", name = "lightSaber", model = "LIGHTSABER", element = "lightSaber_root" },
  { type = "item_model", name = "papaMakura", model = "PAPAMAKURA", element = "papaMakura_root" },
  { type = "item_model", name = "segway", model = "SEGWAY", element = "segway_root" },
  { type = "item_model", name = "bodyVibrator", model = "BELTVIBRATOR", element = "bodyVibrator_root" },
  { type = "item_model", name = "teleporter", model = "TELEPORTER", element = "teleporter_root" },
  { type = "item_model", name = "conga", model = "CONGA", element = "conga_root" },
  { type = "item_model", name = "houchou", model = "HOUCHOU", element = "houchou_root" },
  { type = "item_model", name = "otama", model = "OTAMA", element = "otama_root" },
  { type = "item_model", name = "flypanB", model = "FLYPANB", element = "flypanB_root" },
  { type = "item_model", name = "reizouko", model = "REIZOUKO", element = "reizouko_root" },
  { type = "item_model", name = "senpuki", model = "SENPUKI", element = "senpuki_root" },
  { type = "item_model", name = "milk", model = "MILK", element = "milk_root" },
  { type = "item_model", name = "iceCream", model = "ICECREAM", element = "iceCream_root" },
  { type = "item_model", name = "furin", model = "FURIN", element = "furin_root" },
  { type = "item_model", name = "diabolos", model = "DIABOLOS", element = "diabolos_root" },
}

-- Clip group of the items whose handle pose is held at its first frame: the model and its clip group. The group is the
-- source member `OSAKALIGHTSABERHANDLE00` of `animation00.bin`; LIGHTSABER's captured `ha` scale is 0.154287 at the first
-- hold.
data:extend {
  { type = "item_handle", name = "LIGHTSABER", group = "osakaLightSaberHandle00" },
}

-- Registry key to the `TV_ITEM` card texture the constructor pairs with it (79 static pairs; uppercase catalog names).
data:extend {
  { type = "shop_card", name = "clothBlue", texture = "TV_ITEM57_BLUECLOTH" },
  { type = "shop_card", name = "clothPink2", texture = "TV_ITEM59_ORANGECLOTH" },
  { type = "shop_card", name = "clothCheerLeader", texture = "TV_ITEM66_CHEERLEADER" },
  { type = "shop_card", name = "clothHatan", texture = "TV_ITEM68_HATAN" },
  { type = "shop_card", name = "clothAzmanga", texture = "TV_ITEM69_AZMANGA" },
  { type = "shop_card", name = "clothYamayuri", texture = "TV_ITEM67_LILIAN" },
  { type = "shop_card", name = "swimNoSholder2", texture = "TV_ITEM75_SWIMBIKINIA" },
  { type = "shop_card", name = "swimNoSholder1", texture = "TV_ITEM74_SWIMONPIECEA" },
  { type = "shop_card", name = "leotard", texture = "TV_ITEM73_LEOTARD" },
  { type = "shop_card", name = "clothTrainingA", texture = "TV_ITEM76_TRAININGA" },
  { type = "shop_card", name = "clothTrainingB", texture = "TV_ITEM77_TRAININGB" },
  { type = "shop_card", name = "swim", texture = "TV_ITEM79_SWIMSCHOOL" },
  { type = "shop_card", name = "swimSholder1", texture = "TV_ITEM80_EXCERSISE" },
  { type = "shop_card", name = "swimSholder2", texture = "TV_ITEM78_SWIMBIKINIB" },
  { type = "shop_card", name = "etona", texture = "TV_ITEM71_ETONADRESS" },
  { type = "shop_card", name = "chuchu", texture = "TV_ITEM72_CHUCHU" },
  { type = "shop_card", name = "momo", texture = "TV_ITEM70_MOMODRESS" },
  { type = "shop_card", name = "jazi", texture = "TV_ITEM64_JAZIRED" },
  { type = "shop_card", name = "jaziYellow", texture = "TV_ITEM65_JAZIYELLOW" },
  { type = "shop_card", name = "pajamaOrange", texture = "TV_ITEM63_PAJAMAORANGE" },
  { type = "shop_card", name = "mugiwaraCap", texture = "TV_ITEM10_CAPMUGIWARA" },
  { type = "shop_card", name = "nurseCap", texture = "TV_ITEM11_CAPNURSE" },
  { type = "shop_card", name = "maidCap", texture = "TV_ITEM12_CAPMAID" },
  { type = "shop_card", name = "chiyoCap", texture = "TV_ITEM37_CAPCHIYOPAPA" },
  { type = "shop_card", name = "shampooCap", texture = "TV_ITEM22_SHAMPOOHAT" },
  { type = "shop_card", name = "nenekoCap", texture = "TV_ITEM40_CAPNENEKO" },
  { type = "shop_card", name = "helmetCap", texture = "TV_ITEM44_CAPHELMET" },
  { type = "shop_card", name = "alianCap", texture = "TV_ITEM41_CAPALIAN" },
  { type = "shop_card", name = "osageCap", texture = "TV_ITEM43_OSAGESPIN" },
  { type = "shop_card", name = "summerCap", texture = "TV_ITEM42_CAPSUMMER" },
  { type = "shop_card", name = "aoringoCap", texture = "TV_ITEM58_CAPAORINGO" },
  { type = "shop_card", name = "greenCap", texture = "TV_ITEM60_CAPGREENBERET" },
  { type = "shop_card", name = "kurobuchiMegane", texture = "TV_ITEM13_KUROBUCHI" },
  { type = "shop_card", name = "starMegane", texture = "TV_ITEM23_GLASSSTAR" },
  { type = "shop_card", name = "nekoMimi", texture = "TV_ITEM14_MIMINEKO" },
  { type = "shop_card", name = "kumaMimi", texture = "TV_ITEM15_MIMIKUMA" },
  { type = "shop_card", name = "usaMimi", texture = "TV_ITEM16_MIMIUSA" },
  { type = "shop_card", name = "asukaMimi", texture = "TV_ITEM17_MIMIASUKA" },
  { type = "shop_card", name = "multiMimi", texture = "TV_ITEM24_MULTISENSOR" },
  { type = "shop_card", name = "chiyoMimi", texture = "TV_ITEM30_OSAGECHIYO" },
  { type = "shop_card", name = "saruMimi", texture = "TV_ITEM38_MIMISARU" },
  { type = "shop_card", name = "nekoShippo", texture = "TV_ITEM18_TAILNEKO" },
  { type = "shop_card", name = "saruShippo", texture = "TV_ITEM39_SIPPOSARU" },
  { type = "shop_card", name = "haibane", texture = "TV_ITEM26_ANGELWING" },
  { type = "shop_card", name = "haibaneRing", texture = "TV_ITEM25_ANGELRING" },
  { type = "shop_card", name = "antenaCap", texture = "TV_ITEM86_CAPANTENA" },
  { type = "shop_card", name = "reiMimi", texture = "TV_ITEM88_MIMIAYANAMI" },
  { type = "shop_card", name = "witchCap", texture = "TV_ITEM87_CAPWITCH" },
  { type = "shop_card", name = "akazukinCap", texture = "TV_ITEM85_CAPAKAZUKIN" },
  { type = "shop_card", name = "henshinBelt", texture = "TV_ITEM81_HENSHINBELT" },
  { type = "shop_card", name = "ribbonDeFronCap", texture = "TV_ITEM92_RIBBONDEFRON" },
  { type = "shop_card", name = "momoMimi", texture = "TV_ITEM89_CAPMOMO" },
  { type = "shop_card", name = "kosmosCap", texture = "TV_ITEM90_CAPKOSMOS" },
  { type = "shop_card", name = "kitarouCap", texture = "TV_ITEM20_KITAROU" },
  { type = "shop_card", name = "etonaOsage", texture = "TV_ITEM91_ETONAOSAGE" },
  { type = "shop_card", name = "etonaWing", texture = "TV_ITEM82_ETONAWING" },
  { type = "shop_card", name = "etonaKubiwa", texture = "TV_ITEM84_ETONAKUBIWA" },
  { type = "shop_card", name = "etonaBraceletR", texture = "TV_ITEM83_ETONABRACELET" },
  { type = "shop_card", name = "etonaBraceletL", texture = "TV_ITEM95_ETONABRACELET2" },
  { type = "shop_card", name = "kotatsu", texture = "TV_ITEM01_KOTATSU" },
  { type = "shop_card", name = "bodyBlade", texture = "TV_ITEM02_BODYBLADE" },
  { type = "shop_card", name = "domohornWinkle", texture = "TV_ITEM03_DOMOHO" },
  { type = "shop_card", name = "punchingBag", texture = "TV_ITEM04_PUNCHINGBAG" },
  { type = "shop_card", name = "bodyVac", texture = "TV_ITEM05_HOUKYOU" },
  { type = "shop_card", name = "lightSaber", texture = "TV_ITEM07_LIGHTSAVER" },
  { type = "shop_card", name = "papaMakura", texture = "TV_ITEM06_SUTEKIMAKURA" },
  { type = "shop_card", name = "segway", texture = "TV_ITEM08_GINGER" },
  { type = "shop_card", name = "bodyVibrator", texture = "TV_ITEM19_BURUBURU" },
  { type = "shop_card", name = "teleporter", texture = "TV_ITEM27_TELEPORTER" },
  { type = "shop_card", name = "conga", texture = "TV_ITEM33_CONGA" },
  { type = "shop_card", name = "houchou", texture = "TV_ITEM28_HOUCHOU" },
  { type = "shop_card", name = "otama", texture = "TV_ITEM35_OTAMA" },
  { type = "shop_card", name = "flypanB", texture = "TV_ITEM29_FLYPANB" },
  { type = "shop_card", name = "reizouko", texture = "TV_ITEM46_REIZOUKO" },
  { type = "shop_card", name = "senpuki", texture = "TV_ITEM47_SENPUKI" },
  { type = "shop_card", name = "milk", texture = "TV_ITEM53_MILK" },
  { type = "shop_card", name = "iceCream", texture = "TV_ITEM51_ICECREAM" },
  { type = "shop_card", name = "furin", texture = "TV_ITEM45_FURIN" },
  { type = "shop_card", name = "diabolos", texture = "TV_ITEM93_DIABOLOS" },
}

-- Clothing receivers (registry flag `v08`, class 004e54c8) and the `clothR_*` sprite their constructor passes. Decoded
-- from the literal strings pushed before each constructor call (the `clothR_` literal two positions before the key
-- literal); the sprite is per receiver, not derived from the card name. Uppercase catalog names; the loader drops names
-- absent from the catalog.
data:extend {
  { type = "clothing_sprite", name = "clothDefault", sprite = "CLOTHR_SWIMSCHOOL" },
  { type = "clothing_sprite", name = "clothPink", sprite = "CLOTHR_CLOTHPINK" },
  { type = "clothing_sprite", name = "clothBlue", sprite = "CLOTHR_CLOTHBLUE" },
  { type = "clothing_sprite", name = "clothPink2", sprite = "CLOTHR_CLOTHORANGE" },
  { type = "clothing_sprite", name = "clothCheerLeader", sprite = "CLOTHR_CHEERLEADER" },
  { type = "clothing_sprite", name = "clothHatan", sprite = "CLOTHR_HATAN" },
  { type = "clothing_sprite", name = "clothAzmanga", sprite = "CLOTHR_AZMANGA" },
  { type = "clothing_sprite", name = "clothYamayuri", sprite = "CLOTHR_YAMAYURI" },
  { type = "clothing_sprite", name = "swimNoSholder2", sprite = "CLOTHR_SWIMBIKINIA" },
  { type = "clothing_sprite", name = "swimNoSholder1", sprite = "CLOTHR_SWIMWANPIA" },
  { type = "clothing_sprite", name = "leotard", sprite = "CLOTHR_LEOTARD" },
  { type = "clothing_sprite", name = "clothTrainingA", sprite = "CLOTHR_TRAININGA" },
  { type = "clothing_sprite", name = "clothTrainingB", sprite = "CLOTHR_TRAININGB" },
  { type = "clothing_sprite", name = "swim", sprite = "CLOTHR_SWIMSCHOOL" },
  { type = "clothing_sprite", name = "swimSholder1", sprite = "CLOTHR_EXERSISE" },
  { type = "clothing_sprite", name = "swimSholder2", sprite = "CLOTHR_SWIMBIKINIB" },
  { type = "clothing_sprite", name = "etona", sprite = "CLOTHR_ETONADRESS" },
  { type = "clothing_sprite", name = "chuchu", sprite = "CLOTHR_CHUCHU" },
  { type = "clothing_sprite", name = "momo", sprite = "CLOTHR_MOMO" },
  { type = "clothing_sprite", name = "jazi", sprite = "CLOTHR_JAZIRED" },
  { type = "clothing_sprite", name = "jaziYellow", sprite = "CLOTHR_JAJIYELLOW" },
  { type = "clothing_sprite", name = "pajamaOrange", sprite = "CLOTHR_PAJAMAORANGE" },
}

-- The four end images that replace the HGM's `dummy_end_*` resources at scene creation (`00469cb0`), in load order
-- (`model/texture03.bin`), and the credits material each one is bound to (the 13-material table of `00469cb0`). Materials
-- not listed keep their HGM resource (`black` stays untextured).
data:extend {
  { type = "end_texture", name = "END_CONGRATULATIONS" },
  { type = "end_texture", name = "END_GRADATION" },
  { type = "end_texture", name = "END_STAFF1" },
  { type = "end_texture", name = "END_STAFF2" },
}
data:extend {
  { type = "end_material", name = "gradation", texture = "END_GRADATION" },
  { type = "end_material", name = "congraturations", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "congraturationsB1", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "congraturationsB2", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "TITLE", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "TITLE_Blur", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "LOGO_MOTO", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "LOGO_Blur1", texture = "END_CONGRATULATIONS" },
  { type = "end_material", name = "project1", texture = "END_STAFF1" },
  { type = "end_material", name = "STAFFA", texture = "END_STAFF1" },
  { type = "end_material", name = "STAFFB", texture = "END_STAFF2" },
  { type = "end_material", name = "aeeYouNextTime", texture = "END_STAFF2" },
  { type = "end_material", name = "URL1", texture = "END_STAFF2" },
}

-- The models the scene finds by role rather than by list: the actor, the room (with the element its instance hangs under),
-- the TV shop's three models, the ending's two and the settings menu's panel (`model/model01.bin` to `model03.bin`). The
-- shop, ending and menu model sets are these roles in this order.
data:extend {
  { type = "model_role", name = "actor", model = "OSAKA" },
  { type = "model_role", name = "room", model = "ROOM", element = "room_root" },
  { type = "model_role", name = "tv", model = "TSU_HANTV" },
  { type = "model_role", name = "tv_animate", model = "TVANIMATETEXTURE" },
  { type = "model_role", name = "money_dial", model = "MONEYDIAL" },
  { type = "model_role", name = "ending_roll", model = "ENDROLL" },
  { type = "model_role", name = "ending_smoke", model = "SMOKE" },
  { type = "model_role", name = "menu", model = "CONFIGMENU" },
}
