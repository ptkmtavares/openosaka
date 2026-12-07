-- The overlay scenes: the constants every overlay draw carries, the light owner of the room, and the settings menu.

-- Overlay constants captured on every overlay draw (`vs_c74_c84`). Their source in the shop or room lighting state is UNKNOWN,
-- so they are held as measured values (identical at noon and at the late clock). `ambient` is `c74`, `diffuse` `c75` and
-- `direction` the world light direction `c84.xyz` (`c82` is derived per draw from it). `balloon_anchor` is the fixed point
-- the speech balloon's tip is projected from, in world units (`00466780`).
data:extend {
  {
    type = "overlay_light",
    name = "overlay",
    ambient = { 0.35, 0.35, 0.35, 2.0 },
    diffuse = { 0.8, 0.8, 0.8, 1.0 },
    direction = { 0.5, 0.70710665, 0.5000002 },
    balloon_anchor = { 0, 75, -145 },
  },
}

-- Light-point transform owner (`00452d30`): attached under `renderRootMain`, translation Y literal `0x43960000` at
-- `0045313d`, no model roots. `root_scalars` are its TRS: translation (0, 300, 0), no rotation, unit scale.
data:extend {
  { type = "light_owner", name = "renderPntLightTransRoom", root_scalars = { 0, 300, 0, 0, 0, 0, 1, 1, 1 } },
}

-- CONFIGMENU panel (`model/model02.bin`): hit rectangles are CONFIRMED against `0042a950` (stars +-8, buttons +-(55, 16),
-- dialog buttons +-(24, 11)), half-open `[min, max)`, in model units about the node translation. `reference_width` is the
-- authored layout's width (`0042a8b0` scales the root by `width * 0.15625`). `dialog_cancel` and `dialog_ok` are the dialog
-- button node translations relative to their dialog node (`InitializecancelOVER` and `InitializeokOVER`; the `Quit_*` nodes
-- are identical). Numbers are laid out right to left from `money_right` and `percent_right` (model X, Z), digits advance
-- 12 and the point and comma glyphs 6; the `yen_at` and `percent_sign_at` nodes sit beside them (`0042b460`).
data:extend {
  {
    type = "menu_layout",
    name = "menu",
    reference_width = 640,
    star_half = { 8, 8 },
    button_half = { 55, 16 },
    dialog_button_half = { 24, 11 },
    dialog_cancel = { 64.908516, -21.636171 },
    dialog_ok = { 64.908516, 5.409043 },
    money_right = { 80, 75 },
    percent_right = { 80, 95 },
    yen_at = { 92, 75 },
    percent_sign_at = { 92, 95 },
    digit_advance = 12,
    punctuation_advance = 6,
    balance_max = 100000000,
    digit_nodes = { "n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9" },
    point_node = "nConma",
    comma_node = "nKanma",
  },
}

-- `star..star15` in node order. The entry order of each setting is `0042a7c0`/`00428f60`: the resolution lists `star2`,
-- `star1`, `star` (value 0 is the right-most star), the others list their nodes left to right. `setting` is `resolution`,
-- `shape` (value 0 to 2) or `fix`, `topmost`, `camera`, `hirahira`, `sound` (value true or false); `centre` is the node
-- translation (model X, Z).
data:extend {
  { type = "menu_star", name = "star", setting = "resolution", value = 2, centre = { -5.647149, -109.308464 } },
  { type = "menu_star", name = "star1", setting = "resolution", value = 1, centre = { 16.941446, -107.13648 } },
  { type = "menu_star", name = "star2", setting = "resolution", value = 0, centre = { 38.66125, -109.308464 } },
  { type = "menu_star", name = "star3", setting = "shape", value = 0, centre = { -6.515941, -65.00006 } },
  { type = "menu_star", name = "star4", setting = "shape", value = 1, centre = { 16.507051, -67.60644 } },
  { type = "menu_star", name = "star5", setting = "shape", value = 2, centre = { 38.66125, -66.30325 } },
  { type = "menu_star", name = "star6", setting = "fix", value = false, centre = { 138.57234, -108.00527 } },
  { type = "menu_star", name = "star7", setting = "fix", value = true, centre = { 162.02974, -106.26769 } },
  { type = "menu_star", name = "star8", setting = "topmost", value = false, centre = { 139.87553, -68.04083 } },
  { type = "menu_star", name = "star9", setting = "topmost", value = true, centre = { 162.02974, -68.90963 } },
  { type = "menu_star", name = "star10", setting = "camera", value = false, centre = { 140.30994, -23.732437 } },
  { type = "menu_star", name = "star11", setting = "camera", value = true, centre = { 163.33292, -25.904417 } },
  { type = "menu_star", name = "star12", setting = "hirahira", value = false, centre = { 139.00674, 6.240891 } },
  { type = "menu_star", name = "star13", setting = "hirahira", value = true, centre = { 163.33292, 5.806495 } },
  { type = "menu_star", name = "star14", setting = "sound", value = false, centre = { 138.13795, 38.820595 } },
  { type = "menu_star", name = "star15", setting = "sound", value = true, centre = { 160.29214, 37.951805 } },
}

-- `00428f60` binds quit (`+0x44`), initialize (`+0x48`) and ok (`+0x4c`); the layout is left to right. The name is the
-- target (`initialize`, `quit` or `decide`); `normal` and `over` are the nodes drawn without and with the pointer in the
-- rectangle.
data:extend {
  { type = "menu_button", name = "initialize", normal = "initialize0", over = "initialize1", centre = { -108, 136 } },
  { type = "menu_button", name = "quit", normal = "quit0", over = "quit1", centre = { 8, 136 } },
  { type = "menu_button", name = "decide", normal = "ok0", over = "ok1", centre = { 124, 136 } },
}

-- The two confirmation dialogs, named by the button that opens them (`quit` or `initialize`). `centre` is the dialog node X
-- and Z set by the constructor (`00428c70(70, 90, ..)` for quit, `(-45, 90, ..)` for initialize); `cancel` and `ok` are the
-- nodes of each button drawn off and over.
data:extend {
  {
    type = "menu_dialog",
    name = "quit",
    frame = "dialogQuit",
    centre = { 70, 90 },
    cancel = { "Quit_cancelOFF", "Quit_cancelOVER" },
    ok = { "Quit_okOFF", "Quit_okOVER" },
  },
  {
    type = "menu_dialog",
    name = "initialize",
    frame = "dialogInitialize",
    centre = { -45, 90 },
    cancel = { "InitializecancelOFF", "InitializecancelOVER" },
    ok = { "InitializeokOFF", "InitializeokOVER" },
  },
}
