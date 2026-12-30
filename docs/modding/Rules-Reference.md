# Rules reference

The types of rules a mod may declare, change and remove, and what a rule function sees. `openosaka debug rules reference` prints this page from the game's own tables, and [Rules](Rules.md) explains how the files work.

## Types

Every rule has a `type` and a `name`. A mod names what it adds `<mod-id>:<slug>` for the types `gate`, `choice`, `choice_stage`, `choice_record`, `replace`, `script`, `decor_visibility`, `ambience`, `wind`, `reaction`, `obstacle`, `counter`, `camera_shot`, `option`, `prop`, `speech`, `screen_effect`, `action`, `face`, `animation_marker`, `marker_script`, `audio_event`; the names of the other types are keys the game looks up. `data:modify` takes `unset`, a list of the fields to remove.

`data:extend` takes `after` or `before`, the name of a rule of the same type to place the new one next to, for the types `choice_stage`, `choice_record`, `replace`, `reaction`, `accessory`, `garment`, `body`, `sound_cue`, `sound_element`, `palette`, `time_fade`, `end_texture`, whose order the game reads.

### `gate`

A named probability. A draw is compared with its bound, and a function reads it as `gates.<name>`, or `gates["<mod-id>:<slug>"]` for a mod's. The game reads the gate `supplier_guard`, which must exist, and its own functions read the other gates they name, so no gate the game's rules declare can be removed: change its `chance` instead.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `chance` | number | no | The bound, read as a 32-bit float, from 0 to 1. Give exactly one of `chance` and `chance_f64`. |
| `chance_f64` | number | no | The bound as a double, from 0 to 1, for the comparisons the original makes in double precision. |
| `layer` | `"original"` or `"openosaka"` | yes | Whose draw it is. |
| `source` | string | yes | Where the value comes from, in words. |

### `choice`

A weighted pick made of stages. The game reads the choices `fallback`, `supplier_asleep` and `supplier_awake`, which must exist. A mod adds its own, `<mod-id>:<slug>`, for a `choice_record` to pick from; one that no pick reaches is refused.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Where the pick comes from, in words. |

### `choice_stage`

A stage of a choice. The first stage, in declaration order, whose `when` returns true is the one used. A choice has 1 to 8 stages.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `choice` | the name of a `choice` | yes | The choice the stage belongs to. |
| `when` | `(f: Facts) -> boolean` | no | The stage is used while this returns true. Every stage except the last has one, and the last has none. |
| `draw` | boolean | no | Whether the pick draws. A stage that does not draw answers its first candidate. The default is true. |

### `choice_record`

A candidate of a stage, scanned in declaration order. A stage has 1 to 128 records, the fixed weights add up to at most 32767, and one record of the original layer has no `when` and a fixed weight.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `stage` | the name of a `choice_stage` | yes | The stage the record belongs to. |
| `key` | the name of a `script` | no | The script picked, or an empty string for none. Give it or `choice`. |
| `choice` | the name of a `choice` | no | A choice to pick from when this record is picked, with another draw. Give it or `key`. |
| `weight` | whole number, or `(f: Facts) -> number` | yes | A whole number from 1 to 32767, or a function of the facts that returns one. |
| `when` | `(f: Facts) -> boolean` | no | The record is a candidate only while this returns true. |
| `layer` | `"original"` or `"openosaka"` | no | The layer the record is played in. The default is `original`. |

### `replace`

A script that takes the place of another while a condition holds. The replacement costs one draw.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `group` | `"second_supplier"` | yes | The set the replacement belongs to: the game applies `second_supplier`, to the timed script it chose. |
| `from` | the name of a `script` | yes | The script that is replaced. |
| `to` | the name of a `script` | yes | The script that takes its place. |
| `when` | `(f: Facts) -> boolean` | no | The replacement applies only while this returns true. |

### `script`

The commands one key queues, and what picking the key does to the actor. The name may have capitals.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `run` | `(a: Actor) -> ()` | yes | Queues the commands of the script. |
| `effect` | `"eat"`, `"wakeup"`, `"sleep"`, `"roll"`, `"relax"`, `"change"`, `"grooming"`, `"teleporter"`, `"doorbell"`, `"other"` | no | What picking the script does to the actor. The default is `other`. |

### `decor_visibility`

When a room decoration a mod adds is shown. The name is the decoration's id, `<mod-id>:<slug>`; a decoration without one is always shown. The condition is read after every update and draws nothing from the game: `f.draw` answers a value that changes with the hour, and `f.shop_offer` is refused.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `when` | `(f: Facts) -> boolean` | yes | The decoration is shown while this returns true. |

### `ambience`

A sound that plays over and over, such as rain or a ticking clock, while its condition holds. It mixes with every other sound, holds still with the game and follows the volume. The condition is read as that of `decor_visibility`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `sound` | string | yes | The sound to loop, a file of the mod's `sounds/` without extension. |
| `when` | `(f: Facts) -> boolean` | no | It plays while this returns true; always when there is none. |
| `fade` | number | no | Milliseconds it takes to rise from nothing and to sink back, 0 to 60000. The default 0 starts and stops it at once. |

### `wind`

Air that moves her hair, as the fan's does, while its condition holds: a draught through the window, a storm, a fan of the mod's own. It moves nothing else, and only with `modern.secondary_physics` on. The condition is read as that of `decor_visibility`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `yaw` | number | yes | Where it blows toward, in degrees around the vertical: 0 toward +z, 90 toward +x. |
| `strength` | number | no | From 0 to 1, 1 by default, which the fan reaches at full speed. |
| `x` | number | no | Room X of the point a stream like the fan's starts from, with `y` and `z`: it opens as a cone and fades with the distance. Without the three it blows the same everywhere. |
| `y` | number | no | Height of that point in room units. |
| `z` | number | no | Room Z of that point. |
| `when` | `(f: Facts) -> boolean` | no | It blows while this returns true; always when there is none. |

### `reaction`

A script she runs after an event, as soon as no command waits behind the action she is doing. An event whose reaction already waits, or whose script is still queued, is ignored. Reactions waiting together run one after the other, in the order their events happened.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `trigger` | `"action-start"`, `"shop-offer"`, `"shop-purchase"`, `"item-worn"`, `"item-shown"`, `"decor-cycle"`, `"poke"` | yes | The event it waits for. |
| `action` | the name of a `action` | no | The registered action for an action trigger. |
| `item` | the name of a `item` | no | The item for a shop or item trigger. |
| `decor` | string | no | The qualified decoration name for a decor-cycle trigger. |
| `clip` | string | no | The clip slug for a decor-cycle trigger. |
| `node` | name of a scene node | no | For a poke: the scene node the player clicks, with what hangs under it. Without it, the actor. |
| `script` | the name of a `script` | yes | The script to run. |
| `at_once` | boolean | no | Run the script beside what she is doing, instead of after it. |
| `when` | `(f: Facts) -> boolean` | no | Read when the script is about to run: a false answer drops the reaction. |

### `obstacle`

A circle of the floor her walks go around, so that a mod's furniture is not walked through: `walk`, `walkSleep00` and the walks mods add. She goes past its side, as she goes past the room's own furniture. A walk that ends or starts inside it goes straight, so a mod's own script can still walk her up to the furniture.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `x` | number | yes | Room X of its middle, within 1000 of the middle of the room. |
| `z` | number | yes | Room Z of its middle, within 1000 of the middle of the room. |
| `radius` | number | yes | Its radius in room units, from 1 to 200. |
| `item` | the name of a `item` | no | The room item that stands there: the circle is there only while the room shows it. Without it the circle is always there, as for a decoration. |

### `counter`

A number the scripts of a mod count, which the save keeps from run to run: `a.count` changes it and `f.count` reads it. It stays in the save while the mod is off.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `max` | whole number | yes | The most it holds, from 1 to 16777216; counting past it stops there. |
| `reset` | `"never"`, `"wake"`, `"day"` | no | When it goes back to 0 by itself: `never`, the default; `wake`, when the actor wakes up; `day`, once the calendar date is another than that of its last change. |

### `camera_shot`

A framing of the camera that `a.shot` shows for a while. The camera glides to it and back. It is not shown while the player's camera is in control, and the ending scene wins over it.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `x` | number | no | Room X of the point it looks at, with `z`. Without the two it follows her. |
| `z` | number | no | Room Z of the point it looks at. |
| `y` | number | no | Height it looks at in room units, above the floor or, when it follows her, above her feet. 30 by default. |
| `zoom` | number | yes | How wide it frames, from 100 (part of a face) to 2700 (the whole room). The game's own camera frames 800 and wider. |

### `option`

A choice a mod offers the player: the Mods page of the menu shows it under the mod, the settings file keeps it in `[mod_options]`, and `f.option` and `a.option` read it. It takes effect from the next start. Without `values` it is a toggle, which reads as a boolean; with them it reads as the word chosen.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `label` | string | yes | What the menu calls it, 1 to 64 characters. |
| `values` | list of strings | no | The words offered, 2 to 8 different ones of 1 to 32 characters. Absent for a toggle. |
| `default` | boolean or string | yes | What is in effect until the player chooses: `true` or `false` for a toggle, else one of `values`. |

### `item`

Something the shop sells and the actor can own: an accessory, a piece of clothing, a room object or the ending. The game keeps items in key order, as the original keeps its registry. The items `chair`, `door`, `tv`, `kotatsu`, `clothDefault`, `clothPink`, `nenekoCap`, `chiyoMimi` and `ending` must stay, with their classes. A room item shows a model and a card in the shop and the room when `item_model` and `shop_card` give it them.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `class` | `"accessory"`, `"clothing"`, `"room"`, `"ending"` | yes | What the item is. An accessory item needs an `accessory` of its name and a piece of clothing a `garment` of its name. Only the item `ending` is of the class `ending`. |
| `price` | whole number | no | The balance the actor needs before the shop offers the item, which is also what it costs. Needed unless `offered` is false. |
| `offered` | boolean | no | `false` keeps the item out of the shop, the completion percent and what the ending waits for: she owns it only when a script gives it with `a.give`. `true` when absent; the item `ending` cannot be. |
| `start` | boolean | no | `true` makes the item hers when a game starts. A start item counts in neither the completion percent nor the menu's shelf. The item `ending` cannot be one. `false` when absent. |
| `label` | string | no | The name the menus show, up to 64 characters of any script, such as a Japanese one; the menu draws Latin, kana and the common kanji. When absent the menus spell the key out. The save keeps the key, so a label can change. |

### `accessory`

How an accessory item looks on the actor. Every item of the class `accessory` has exactly one, and the accessories keep their declaration order. It shows either a `node` of the actor's model or a `model` of its own on a `joint`, which moves with that joint in every clip.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `node` | name of a scene node | no | The scene node of the actor's model shown while the accessory is worn. Give it, or `model` and `joint`. |
| `model` | name of a model | no | A rigid model shown while the accessory is worn. No other accessory or item may use it. |
| `joint` | string | no | The node of the actor's model that carries `model`, such as `koshi`. For the head it is `headAcce`, which a mod with another head fits to it. |
| `position` | list of 3 numbers | no | Where the model's origin sits from the joint, along the joint's axes, in rig units. The default is `{ 0, 0, 0 }`. |
| `rotation` | list of 3 numbers | no | The model's turn about the joint's axes, in radians, composed `Rz · Ry · Rx` as in a clip. The default is `{ 0, 0, 0 }`. |
| `scale` | list of 3 numbers | no | The model's scale, above zero. The default is `{ 1, 1, 1 }`. |
| `bucket` | whole number | yes | The group the accessory changes within: 0 caps, 1 ears, 2 glasses, 3 tails and belts. 4 is the two sets the game wears together (`haibane` and `etonaOsage` with their pieces), which no other accessory can join. |
| `set` | string | no | A name of your own, `<mod-id>:<slug>`. Accessories of the same set are worn and taken off together by `a.wear` and `a.unwear`, and a `changeAcce` that draws one of them wears the others she owns. |

### `garment`

A piece of clothing in the wardrobe. Every item of the class `clothing` has exactly one, the wardrobe keeps their declaration order and holds at most 32.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `ordinary_excluded` | boolean | yes | Whether ordinary play, without hirahira mode, leaves the garment out of the wardrobe. |
| `node` | name of a scene node | no | The scene node the garment shows, if it has one. |
| `alternative` | whole number | yes | The body variant the garment selects: 0 is `osaka2003E` and 1 is `osaka2003ENagasode`. While a `body` is in force it is always 0. |
| `pairs` | list of `{ material, texture }` pairs | no | The textures the garment sets, as `{ material, texture }` pairs. A texture is a file name such as `osaka_armEtona.tga` whose image the content holds. |
| `body` | string | no | The name of the `body` the garment was made for; without it, the game's own. The garment fits while that body is in force. One that does not fit is never drawn, the shop does not offer it, it does not count for completion or the ending, and its node stays hidden. |

### `body`

Another body for the actor: a mod whose `OSAKA` model is not the game's body declares one. The last one declared, in load order, is the body in force, and only the garments made for it fit. The garment `clothDefault`, which the game falls back to, must be one of them. While a body is in force, the textures of the body variants (`alternative`) are not set, each garment starts from the textures of the model, and the nodes of the game's garments stay hidden unless a garment that fits shows them.

It has no fields besides `type` and `name`.

### `shop`

The TV shop: its clips, its timing and the money dial. There is one, named `shop`; change it with `data:modify`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `normal_clip` | name of a clip group | yes | The clip group of the normal offer pose. |
| `ending_clip` | name of a clip group | yes | The clip group of the open frame at the start of an offer. |
| `animate_clip` | name of a clip group | yes | The clip group of the sale board. |
| `countdown_rate` | number | yes | Money units per millisecond at which the displayed balance approaches the wallet. Above zero. |
| `close_after_ms` | number | yes | Milliseconds before a completed or expired offer closes. Not negative. |
| `spin_step` | number | yes | What the spin of the offered item gains per shop update. |
| `dial_initial_rate` | number | yes | The rate each wheel of the money dial has when it loads. |
| `dial_ease_rate` | number | yes | The scale of a wheel's elapsed time into its easing phase. Above zero. |
| `dial_ease_limit` | number | yes | The phase at which a wheel reaches its target without easing. |
| `dial_ease_base` | number | yes | The initial amplitude of a wheel's eased offset. |
| `dial_ease_curve_rate` | number | yes | How much the amplitude of the eased offset falls per phase unit. |
| `dial_ease_angle` | number | yes | The angular scale of the easing cosine. |

### `ending`

The ending scene: its clip, timers, counters and smoke. There is one, named `ending`; change it with `data:modify`. Times are milliseconds.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `roll_group` | name of a clip group | yes | The clip group of the credits roll. |
| `roll_speed` | number | yes | The animation speed of the roll. Above zero. |
| `camera_distance` | number | yes | The camera distance the opening sets. |
| `init_duration_ms` | number | yes | How long the opening lasts. |
| `camera_eye` | list of 3 numbers | yes | The eye position the opening writes. |
| `fade_out_mask_start_ms` | number | yes | When the mask of the fade out starts. |
| `fade_out_mask_end_ms` | number | yes | When the mask of the fade out ends. After `fade_out_mask_start_ms`. |
| `fade_out_end_ms` | number | yes | When the fade out ends. |
| `fade_in_mask_start_ms` | number | yes | When the mask of the fade in starts. |
| `fade_in_mask_end_ms` | number | yes | When the mask of the fade in ends, and the fade in with it. After `fade_in_mask_start_ms`. |
| `freeze_from_roll_update` | whole number | yes | The roll update from which the scene freezes. |
| `exit_last_update` | whole number | yes | The exit update that finishes the scene. |
| `emission_start` | list of 3 numbers | yes | The start of the segment the smoke is emitted along. |
| `emission_end` | list of 3 numbers | yes | The end of that segment. |
| `hidden_size` | number | yes | The size of a puff of smoke before its particle starts. |

### `sound_cue`

A scene node that fires a sound cue while its gate is open: `name` is the node. The nodes keep their declaration order, which is the slot order of the cue handles. A node no model has never fires. Each cue key belongs to at most one node, and at least one node must remain.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `cue` | cue key: `tvJingle`, `tvRegi`, `chime`, `lightSaber`, `teleporterIn`, `teleporterOut`, `conga0`, `conga1`, `conga2`, `conga3`, `otama`, `bodyBlade`, `doorOut`, `doorIn`, `chair0`, `chair1`, `furo0`, `furo1`, `furo2`, `furo3`, `kettei`, `cancel`, `open`, `tvBroken` | yes | The cue the node fires. |

### `sound_element`

A scene element the sound walker visits, named `<item>_root`. The elements keep their declaration order, which is the order simultaneous cues play in. A model whose element is not listed is visited last. The actor's element `osaka_mdl_root` must stay.

It has no fields besides `type` and `name`.

### `cue`

The sound cue the simulation raises for an event. There is one per event, named `shop_open` (the TV shop's jingle on its first active update), `shop_pay` (its register on the purchase) and `doorbell` (the chime). Change them with `data:modify`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `key` | cue key: `tvJingle`, `tvRegi`, `chime`, `lightSaber`, `teleporterIn`, `teleporterOut`, `conga0`, `conga1`, `conga2`, `conga3`, `otama`, `bodyBlade`, `doorOut`, `doorIn`, `chair0`, `chair1`, `furo0`, `furo1`, `furo2`, `furo3`, `kettei`, `cancel`, `open`, `tvBroken` | yes | The cue to play. |

### `world`

The world clock at the start. There is one, named `world`; change it with `data:modify`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `start_seconds` | number | yes | The second of the day the clock starts at, from 0 up to but not including 86400. 64800 is 18:00. |
| `start_ratio` | number | yes | Game seconds that pass per real second. Not negative. |

### `palette`

The four colour vectors of one lighting palette: the point light, the ambient light and the other two light owners. The lighting blends five palettes, in the order dawn, noon, evening, night and the night of a sleeping actor: the order is the meaning and the names are labels. Exactly five must remain.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `vectors` | list of 4 lists of 4 numbers | yes | Four vectors of four numbers each, every one from 0 to 1. |

### `time_fade`

A scene node gate and two materials that the hour fades: `name` is the node. The world drives six, in order, and exactly six must remain. A node or a material no model has does nothing. A material follows one fade only.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `materials` | list of 2 strings | yes | The names of the two materials the fade colours. |

### `item_model`

The model of a room item and the scene element it hangs under: `name` is the item, which must be of the class `room`. The model joins the models the scene loads, after the ones the game lists. A model belongs to one item, and it may not be one the scene already uses for something else, such as the actor, the room, the shop, the ending or a garment. Removing an item removes its model, card and sprite as well.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `model` | name of a model | yes | The model the item shows in the room. |
| `element` | string | yes | The scene element the model's root hangs under, such as `bodyBlade_root`. Each item has its own, and the room's `room_root` is taken. |

### `prop`

A thing of a mod's own in the room that nobody owns, hidden until it is shown: `a.show` and `a.hide` show and hide it from a script, and a clip does with a render-gate track on its `element`. A shown prop is drawn wherever its nodes are, so a `wrapper` action can put one of them in her hand. It stays shown until something hides it. With `clip` it moves by itself, whatever she does. The model is rigid or skinned to joints of its own, joins the models the scene loads and belongs to this prop alone, and no other model may have a node with the name of one of its nodes.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `model` | name of a model | yes | The model of the prop. |
| `element` | string | yes | The scene element the model's root hangs under, such as `pick_root`: a name no node of a model and no other element has. |
| `clip` | name of a clip group | no | The clip of its own nodes that it plays from the moment it shows, one frame an update. |
| `loop_from` | whole number | no | The frame `clip` goes back to after its last, so the frames before it play once. Without it the last frame holds. |
| `leave` | name of a clip group | no | The clip it plays when `a.hide` hides it. It is gone when that ends. |
| `moves` | list of strings | no | Other clips of its own nodes, which `a.play` has it play once. |

### `speech`

What she says or thinks: `a.say` shows it over her head for a time, on top of the room. One shows at a time, the latest. It has `texture`, an image, or `lines`, which the game writes in a balloon.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `texture` | catalog name of an image | no | The catalog name of the image, such as `TAKO_YUM` for `textures/TAKO_YUM.png`. It is drawn at its own size on a canvas 480 pixels high (800 in a clipped window), its bottom edge above her head. |
| `lines` | list of strings | no | 1 to 3 lines of 1 to 40 characters, without control characters, in the game's font: Latin, kana and the common kanji. The balloon takes the size of the text. |
| `style` | `"say"`, `"think"` | no | The balloon of `lines`: `say`, the default, is a rounded box with a tail, `think` a cloud with small circles. |

### `screen_effect`

A WGSL effect of a mod's shader over the room picture, below the interface: `a.screen` runs it for a time, easing in and out. One runs at a time, the latest. `graphics.mod_shaders = false` draws none.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `shader` | string | yes | The shader, `<mod>--<slug>` of `shaders/<mod>--<slug>.wgsl`, the mod's or an earlier one's. |

### `item_handle`

A clip the shop holds at its first frame while it shows an item: `name` is the model of an item model and the clip poses it.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `group` | name of a clip group | yes | The clip group posed. |

### `shop_card`

The card on the shop's plate: `name` is the item. It has `texture`, an image, or `lines`, which the game composes with the item's price. An item with no card shows the TV model's own.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `texture` | catalog name of an image | no | The catalog name of the image, such as `TV_ITEM57_BLUECLOTH`. |
| `lines` | list of strings | no | The name in 1 or 2 lines of 1 to 32 characters; the game draws Latin, kana and the common kanji. |

### `clothing_sprite`

The sprite the shop shows for a piece of clothing: `name` is the item, which must be of the class `clothing`. A garment with no sprite shows its card.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `sprite` | catalog name of an image | yes | The catalog name of the image, such as `CLOTHR_CLOTHBLUE`. |

### `end_texture`

An image the ending loads: `name` is its catalog name, such as `END_STAFF1`. The ending loads them in declaration order.

It has no fields besides `type` and `name`.

### `end_material`

Binds a material of the credits to an end image: `name` is the material. A material the credits do not have does nothing, and a material not listed keeps the image of its model.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `texture` | the name of a `end_texture` | yes | The end image the material shows. |

### `overlay_light`

The light every overlay draw carries and the point the speech balloon's tip is projected from. There is one, named `overlay`; change it with `data:modify`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `ambient` | list of 4 numbers | yes | The ambient light, four numbers. |
| `diffuse` | list of 4 numbers | yes | The diffuse light, four numbers. |
| `direction` | list of 3 numbers | yes | The direction the light comes from, in the world. |
| `balloon_anchor` | list of 3 numbers | yes | The point, in world units, that the tip of the speech balloon is projected from. |

### `light_owner`

The scene root that carries the room's point light. There is one, named `renderPntLightTransRoom`; change it with `data:modify`.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `root_scalars` | list of 9 numbers | yes | The root's translation, rotation and scale, three numbers each, in that order. |

### `action`

An actor action. A mod adds one under its own name or edits the clip group of a registered action. A `clip` plays its clip group; a `walk` plays it while she moves to the `x`, `z` of the command, around the furniture as the game's `walk` does; a `wrapper` plays it and moves a node of a room object under another one, to take the object in her hand or to put it back.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `kind` | `"clip"`, `"walk"`, `"wrapper"` | yes | The kind of an action added by a mod. |
| `group` | name of a clip group | yes | The animation clip group. |
| `zero_root` | boolean | no | For a `clip` or a `wrapper`, which need it: use the clip's own root, a position of the room, instead of starting at the actor's position. |
| `rate` | number | no | For a `walk`, which needs it: the room units she moves per tick, above 0. The game's walk is 0.936292 and the sleepy one 0.4355638. |
| `parent` | string | no | For a `wrapper`, which needs it: the node that takes `child`, a hand such as `osakaHandlingR`, a node of a room object to put it back, or the actor's element `osaka_mdl_root`. |
| `child` | string | no | For a `wrapper`, which needs it: the node of a room object that is moved, with its translation and rotation set to zero. |
| `at_set` | boolean | no | For a `wrapper`, which needs it: move the node when the action starts, instead of when the next action takes over. |
| `teleports` | boolean | no | Cut the presentation at the transition. |
| `events` | list of `{ frame = number, sound = string }` or `{ frame = number, run = (a: Actor) -> () }` | no | For a `clip` or a `wrapper`: what happens at frames of the clip while this action plays, in each repetition. `sound` names a manual `audio_event`; `run` queues commands like the `run` of a `script`. `frame` is above 0 and below the period of the clip. At most 256. |
| `layer` | `"original"` or `"openosaka"` | no | When the action is available. |

### `face`

An expression texture, which a script shows by name with the `face` command. The twelve built-in slots stay available.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `slot` | whole number | no | The selector value, 13 through 255 for a new expression. Without it the face takes the first free one from 13 in load order, which can move when the mods change. A clip track selects by number, so a face a clip selects states its slot. |
| `texture` | catalog name of an image | yes | The image in the textures catalog. |

### `animation_marker`

A named point on a character animation clip.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `clip` | name of a clip group | yes | The exact character clip group. |
| `frame` | whole number | yes | A positive frame strictly below the clip period. |

### `marker_script`

A script invoked when an animation marker is reached.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `marker` | the name of a `animation_marker` | yes | The qualified animation marker. |
| `script` | the name of a `script` | yes | The qualified script. |

### `audio_event`

A sound played by a script or by a supported event.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `sound` | string | yes | The sound member name without the sounds/ prefix. |
| `trigger` | `"manual"`, `"action-start"`, `"shop-offer"`, `"shop-purchase"`, `"item-worn"`, `"item-shown"`, `"decor-cycle"`, `"poke"` | yes | The event that plays it, or `manual` for a script. |
| `action` | the name of a `action` | no | The registered action for an action trigger. |
| `item` | the name of a `item` | no | The item for a shop or item trigger. |
| `decor` | string | no | The qualified decoration name for a decor-cycle trigger. |
| `clip` | string | no | The clip slug for a decor-cycle trigger. |
| `node` | name of a scene node | no | For a poke: the scene node the player clicks, with what hangs under it. Without it, the actor. |

## Facts and actor

A condition, a weight and a stage receive the facts `f`, and the `run` function of a script receives the actor `a`. Both have these members, none of which draws from the random stream.

| Member | Type | Meaning |
|---|---|---|
| `hour` | `number` | The hour of the game day, 0 to 23. |
| `minute` | `number` | The minute of the hour, 0 to 59. |
| `month` | `number` | The month of the session's calendar date, 1 to 12. |
| `day` | `number` | The day of the month, 1 to 31. |
| `weekday` | `number` | The day of the week, 1 for Sunday to 7 for Saturday. |
| `money` | `number` | The money the actor has, which the shop takes from. |
| `hunger` | `number` | The hunger of the actor, 0 to 100, which eating resets. |
| `sleepiness` | `number` | The sleepiness of the actor, 0 to 100. |
| `restlessness` | `number` | The restlessness of the actor, 0 to 100, which waking up resets and grooming lowers. |
| `sleeping` | `boolean` | The actor is asleep. |
| `in_nightwear` | `boolean` | The actor wears nightwear. |
| `context_flag` | `boolean` | The context flag of the session, which the original never sets. |
| `offers_suppressed` | `boolean` | A shop offer was shown since the actor last woke up. |
| `offline` | `boolean` | The rules run while catching up offline: the original makes some draws only for a live session. |
| `chiyo_mimi_worn` | `boolean` | The accessory `chiyoMimi` is worn. |
| `active` | `(key: string) -> boolean` | Whether the item `key` is owned, for example `kotatsu`. |
| `worn` | `(key: string) -> boolean` | Whether she wears the accessory or the garment `key` now. |
| `clothing` | `() -> string` | The item key of the garment she wears. |
| `layer` | `(name: Layer) -> boolean` | Whether the layer `"original"` or `"openosaka"` is played. |
| `repetition` | `(key: string) -> number` | `1` for a script that has not run since the actor last woke up, `0` for the latest one, and `0.1`, `0.05` or `0.02` for one that ran once, twice or more. |
| `repeated` | `(key: string, factor: number) -> number` | `repetition(key)` times `factor`, truncated. |
| `latest_is` | `(key: string) -> boolean` | Whether the latest script was `key`. |
| `option` | `(name: string) -> any` | What is chosen for the `option` `name`: a boolean for a toggle, else one of its words. |

## Facts only

Only `f` has these, which draw.

| Member | Type | Meaning |
|---|---|---|
| `shop_offer` | `() -> string?` | The kind of offer the shop would make, `"regular"` or `"ending"`, or `nil`. It is drawn once per pick. |
| `count` | `(name: string) -> number` | The value of the `counter` `name`. |
| `draw` | `(stream: string) -> number` | A draw from 0 to 1, taken once per pick for each stream name and then reused. A pick, or one condition of a decoration, uses at most 16 streams. |

## Actor only

Only `a` has these, which queue commands and draw.

| Member | Type | Meaning |
|---|---|---|
| `kotatsu_active` | `boolean` | The kotatsu is active. |
| `emit` | `(name: string, ...(string | number)) -> ()` | Queues the command `name` with parameters, which are strings or numbers. |
| `cue` | `(name: string) -> ()` | Queues the command `name` without parameters. |
| `sound` | `(name: string) -> ()` | Queues a manual `audio_event` for playback in command order. |
| `wear` | `(accessory: string) -> ()` | Queues putting on the accessory, with the pieces of its `set`, in command order; she takes off the others of its bucket. Nothing happens to one she does not own. |
| `unwear` | `(accessory: string) -> ()` | Queues taking off the accessory and the pieces of its `set`. |
| `show` | `(prop: string) -> ()` | Queues showing the `prop`, in command order. |
| `hide` | `(prop: string) -> ()` | Queues hiding the `prop`, in command order. One with a `leave` plays it first. |
| `play` | `(prop: string, clip: string) -> ()` | Queues having the `prop` play once `clip`, one of its `moves`, in command order. Its own `clip` goes on afterwards. Nothing happens to one that is hidden or leaving. |
| `shot` | `(shot: string, ms: number) -> ()` | Queues framing the camera as the `camera_shot` says for `ms` milliseconds of the game, up to 60000, in command order. It replaces the one showing, and the player's own camera wins over it. |
| `say` | `(speech: string, ms: number) -> ()` | Queues showing the balloon of the `speech` over her head for `ms` milliseconds of the game, up to 60000, in command order. It replaces the one showing. |
| `roomlight` | `(r: number, g: number, b: number, ms: number) -> ()` | Queues multiplying the room's own light by `r`, `g` and `b`, each 0 to 4, for `ms` milliseconds of the game, up to 60000, in command order. It eases in and out over half a second and then ends by itself, and it replaces the one holding. The lights of mods, the TV shop, the speech balloon and the menu keep theirs. `a.emit("roomlight", r, g, b, ms)` queues the same. |
| `clock` | `(hour: number, minute: number?) -> ()` | Queues putting the room's clock on `hour`, 0 to 23, and `minute`, 0 to 59 and 0 when left out, in command order. The daylight is that hour's at once and time goes on from there. Hunger, sleepiness, money and the calendar date stay as they are. |
| `screen` | `(effect: string, ms: number) -> ()` | Queues running the `screen_effect` over the room picture, below the interface, for `ms` milliseconds of the game, up to 60000, in command order. It eases in and out over half a second and then ends by itself, and it replaces the one running. `a.emit("screen", effect, ms)` queues the same. |
| `give` | `(item: string) -> ()` | Queues giving her the item, in command order, as a purchase that costs nothing would. Nothing happens to one she already owns. |
| `walk` | `(x: number, z: number, blend: Blend) -> ()` | Queues a walk to the room position `x`, `z`. `blend` is `"both"`, `"before"`, `"after"` or `"neither"`. |
| `walk_drawn` | `(blend: Blend) -> ()` | Queues a walk to a position drawn from the random stream. |
| `walk_to` | `(object: string, blend: Blend) -> ()` | Queues a walk to the stored origin of the action object `object`. |
| `at_origin` | `(command: string, object: string) -> ()` | Queues `command` with the stored origin of the action object `object` as its `x` and `z`. |
| `count` | `(name: string, delta: number?) -> number?` | With `delta`, a whole number, queues adding it to the `counter` `name`, in command order; the value stays from 0 to its `max`. Without it, answers the value as it is now, before what is queued. |
| `draw` | `() -> number` | A draw from 0 to 1 from the random stream. |
| `rand` | `() -> number` | A raw 15-bit draw from the random stream. |
| `another` | `(counter: string, ways: number) -> number` | Draws a whole number from 1 to `ways`, never the one it answered last, which the `counter` remembers from one run to the next. Its `max` is at least `ways`, up to 32767. |
| `rolled` | `(command: string, modulus: number, offset: number) -> ()` | Queues `command` with a draw modulo `modulus`, plus `offset`, as its parameter. `modulus` is not zero. |

## Helpers

Functions of the game's own rules that a script calls with its `a`.

| Member | Type | Meaning |
|---|---|---|
| `go_out` | `(a: Actor) -> ()` | Queues the walk to the front door and out of it: she is out of the room until she comes back. |
| `come_back` | `(a: Actor) -> ()` | Queues her return through the front door, after `go_out`. |

## Commands

The names `a.emit`, `a.cue`, `a.at_origin` and `a.rolled` take: an action of the game or of a mod, whose parameters are those of its kind, or `blend` and `face`. A parameter is a number or a word.

### Clips

Optionally how long the clip plays, once without: a number of times, `"500t"` for milliseconds, `"infinit"` until something interrupts it, or `"last"` for its last frame alone. Then optionally `"continue"`, to go on from where the command last stopped. After the length, `"heading"` and degrees turn her on her spot as the clip starts, 0 looking along `z` and 90 along `x`, or `"toward"`, an `x` and a `z` turn her to that point; a clip with `zero_root` keeps its own place.

| Command | Clip group |
|---|---|
| `stand` | `osakaStand01` |
| `sleepIn` | `osakaSleepIn00` |
| `sleepInSleep00` | `osakaSleepIn01` |
| `sleepOut` | `osakaSleepOut00` |
| `sleepOut01` | `osakaSleepOut01` |
| `sleepOut02` | `osakaSleepOut02` |
| `sleepOut03` | `osakaSleepOut03` |
| `sleepOut05` | `osakaSleepOut05` |
| `sleepOut06` | `osakaSleepOut06` |
| `sleepOut07` | `osakaSleepOut07` |
| `sleepOutL07` | `osakaSleepOutL07` |
| `sleepOut08` | `osakaSleepOut08` |
| `sleepOut09` | `osakaSleepOut09` |
| `sleepOutL09` | `osakaSleepOutL09` |
| `sleep` | `osakaSleep00` |
| `sleep01` | `osakaSleep01` |
| `sleep02` | `osakaSleep02` |
| `sleep03` | `osakaSleep03` |
| `sleep04` | `osakaSleep04` |
| `sleepUp00` | `osakaSleepUp00` |
| `sleepUp01` | `osakaSleepUp01` |
| `doorIn00` | `osakaDoorIn00` |
| `doorOut00` | `osakaDoorOut00` |
| `tvDown00` | `osakaTVDown00` |
| `tvUp00` | `osakaTVUp00` |
| `tvBroken00` | `osakaTVBroken00` |
| `tvNew00` | `osakaTVNew00` |
| `monkey` | `osakaMonkey01` |
| `monkeySleep00` | `osakaMonkey02` |
| `teijin00` | `osakaTeijin00` |
| `washHands00` | `osakaWashHand00` |
| `washHands01` | `osakaWashHand01` |
| `hechyo01` | `osakaHechyo01` |
| `hiji00` | `osakaHiji00` |
| `roll00` | `osakaRoll00` |
| `roll01` | `osakaRoll01` |
| `roll03` | `osakaRoll03` |
| `roll04` | `osakaRoll04` |
| `roll05` | `osakaRoll05` |
| `chair00` | `osakaChair00` |
| `chair01` | `osakaChair01` |
| `chair02` | `osakaChair02` |
| `chair03` | `osakaChair03` |
| `chair04` | `osakaChair04` |
| `chairRide00` | `osakaChairRide00` |
| `chairRide01` | `osakaChairRide01` |
| `chairRideOn00` | `osakaChairRideOn00` |
| `chairRideOff00` | `osakaChairRideOff00` |
| `chairUp00` | `osakaChairUp00` |
| `chairDown00` | `osakaChairDown00` |
| `box00` | `osakaBox00` |
| `box01` | `osakaBox01` |
| `box02` | `osakaBox02` |
| `box03` | `osakaBox03` |
| `senti00` | `osakaSenti00` |
| `senti01` | `osakaSenti01` |
| `furo00` | `osakaFuro00` |
| `furo01` | `osakaFuro01` |
| `furo02` | `osakaFuro02` |
| `furo03` | `osakaFuro03` |
| `kotatsuIn00` | `osakaKotatsuIn00` |
| `kotatsuOut00` | `osakaKotatsuOut00` |
| `kotatsu00` | `osakaKotatsu00` |
| `kotatsu01` | `osakaKotatsu01` |
| `kotatsu02` | `osakaKotatsu02` |
| `kotatsu03` | `osakaKotatsu03` |
| `kotatsu04` | `osakaKotatsu04` |
| `kotatsu05` | `osakaKotatsu05` |
| `kotatsu06` | `osakaKotatsu06` |
| `kotatsu07` | `osakaKotatsu07` |
| `domohornReleaseP00` | `osakaDomohornWinkleReleaseP00` |
| `domohornHandleL00` | `osakaDomohornWinkleHandleL00` |
| `punchingBagP03` | `osakaPunchingBagP03` |
| `punchingBag03` | `osakaPunchingBag03` |
| `punchingBag04` | `osakaPunchingBag04` |
| `punchingBag05` | `osakaPunchingBag05` |
| `bodyBlade00` | `osakaBodyBlade00` |
| `bodyBlade01` | `osakaBodyBlade01` |
| `bodyBlade02` | `osakaBodyBlade02` |
| `bodyBlade04` | `osakaBodyBlade04` |
| `bodyBladeReleaseP00` | `osakaBodyBladeReleaseP00` |
| `bodyBladeHandleP01` | `osakaBodyBladeHandleP01` |
| `bodyBladeHandleL01` | `osakaBodyBladeHandleL01` |
| `lightSaber00` | `osakaLightSaber00` |
| `lightSaber01` | `osakaLightSaber01` |
| `lightSaber02` | `osakaLightSaber02` |
| `lightSaberReleaseP00` | `osakaLightSaberReleaseP00` |
| `lightSaberHandleL00` | `osakaLightSaberHandleL00` |
| `segway00` | `osakaSegway00` |
| `segway04` | `osakaSegway04` |
| `segway06` | `osakaSegway06` |
| `segwayOffP03` | `osakaSegwayOffP03` |
| `segwayOnL01` | `osakaSegwayOnL01` |
| `segwayOffPP02` | `osakaSegwayOffPP02` |
| `segwayOffP02` | `osakaSegwayOffP02` |
| `segwayOnL00` | `osakaSegwayOnL00` |
| `segwayOnLL00` | `osakaSegwayOnLL00` |
| `bodyVac00` | `osakaBodyVac00` |
| `bodyVac01` | `osakaBodyVac01` |
| `bodyVac02` | `osakaBodyVac02` |
| `bodyVacReleaseP00` | `osakaBodyVacReleaseP00` |
| `bodyVacHandleL00` | `osakaBodyVacHandleL00` |
| `papaMakura01` | `osakaPapaMakura01` |
| `papaMakura02` | `osakaPapaMakura02` |
| `papaMakura03` | `osakaPapaMakura03` |
| `papaMakura04` | `osakaPapaMakura04` |
| `papaMakura00` | `osakaPapaMakura00` |
| `bodyVibrator00` | `osakaBeltVibrator00` |
| `bodyVibrator01` | `osakaBeltVibrator01` |
| `bodyVibratorOff00` | `osakaBeltVibratorOff00` |
| `bodyVibratorOn00` | `osakaBeltVibratorOn00` |
| `teleporter00` | `osakaTeleporter00` |
| `teleporter01` | `osakaTeleporter01` |
| `teleporter02` | `osakaTeleporter02` |
| `teleporterReleaseP00` | `osakaTeleporterReleaseP00` |
| `teleporterHandleL00` | `osakaTeleporterHandleL00` |
| `conga00` | `osakaConga00` |
| `conga01` | `osakaConga01` |
| `conga02` | `osakaConga02` |
| `conga03` | `osakaConga03` |
| `conga05` | `osakaConga05` |
| `conga06` | `osakaConga06` |
| `congaOff00` | `osakaCongaOff00` |
| `congaOn00` | `osakaCongaOn00` |
| `osageChiyoOff00` | `osakaOsageChiyoOff00` |
| `osageChiyoOn00` | `osakaOsageChiyoOn00` |
| `otama00` | `osakaOtama00` |
| `otama01` | `osakaOtama01` |
| `senpukiOff00` | `osakaSenpukiOff00` |
| `senpukiOn00` | `osakaSenpukiOn00` |
| `senpuki00` | `osakaSenpuki00` |
| `senpuki01` | `osakaSenpuki01` |
| `reizoukoOn01` | `osakaReizoukoOn01` |
| `reizoukoOn00` | `osakaReizoukoOn00` |
| `eatUp00` | `osakaEatUp00` |
| `eatUp01` | `osakaEatUp01` |
| `eatDown00` | `osakaEatDown00` |
| `milk01` | `osakaMilk01` |
| `milk02` | `osakaMilk02` |
| `milk00` | `osakaMilk00` |
| `iceCream00` | `osakaIceCream00` |
| `iceCream02` | `osakaIceCream02` |
| `kotatsu10` (`openosaka` layer) | `osakaKotatsu10` |

### Walks

`x` and `z`, the room position she walks to. Then optionally `"continue"`, to go on from the walk before without starting its clip again.

| Command | Clip group | `rate` |
|---|---|---|
| `walk` | `osakaWalk04` | 0.936292 |
| `walkSleep00` | `osakaWalk03` | 0.4355638 |
| `bodyBlade03` | `osakaBodyBlade03` | 1.5 |
| `segway01` | `osakaSegway01` | 4 |
| `segway02` | `osakaSegway02` | 4 |
| `segway03` | `osakaSegway03` | 4 |
| `segway05` | `osakaSegway05` | 4 |
| `osageChiyo00` | `osakaOsageChiyo00` | 0.5 |

### Wrappers

The parameters of a clip. Each also moves `child` under `parent`, when it starts if `at_set`, else when the next action takes over. The game's wrappers all have `zero_root`: they play where their clip was authored.

| Command | Clip group | `parent` | `child` | `at_set` |
|---|---|---|---|---|
| `kotatsu09` | `osakaKotatsu09` | `kotatsu` | `kotatsuBody` | `true` |
| `kotatsu08` | `osakaKotatsu08` | `osaka_mdl_root` | `kotatsuBody` | `false` |
| `domohornRelease00` | `osakaDomohornWinkleRelease00` | `domohornWinkleInit` | `domohornWinkleHandling` | `true` |
| `domohornHandle00` | `osakaDomohornWinkleHandle00` | `osakaHandlingR` | `domohornWinkleHandling` | `false` |
| `bodyBladeRelease00` | `osakaBodyBladeRelease00` | `bodyBladeInit` | `bodyBladeHandling` | `true` |
| `bodyBladeHandle01` | `osakaBodyBladeHandle01` | `osakaHandlingR` | `bodyBladeHandling` | `false` |
| `lightSaberRelease00` | `osakaLightSaberRelease00` | `lightSaberInit` | `lightSaberHandling` | `true` |
| `lightSaberHandle00` | `osakaLightSaberHandle00` | `osakaHandlingL` | `lightSaberHandling` | `false` |
| `segwayOff03` | `osakaSegwayOff03` | `segwayInit` | `segwayHandling` | `true` |
| `segwayOn01` | `osakaSegwayOn01` | `osakaHandlingL` | `segwayHandling` | `false` |
| `segwayOff02` | `osakaSegwayOff02` | `segwayInit` | `segwayHandling` | `true` |
| `segwayOn00` | `osakaSegwayOn00` | `osakaHandlingC` | `segwayHandling` | `false` |
| `bodyVacRelease00` | `osakaBodyVacRelease00` | `bodyVacInit` | `bodyVacHandling` | `true` |
| `bodyVacHandle00` | `osakaBodyVacHandle00` | `osakaHandlingR` | `bodyVacHandling` | `false` |
| `teleporterRelease00` | `osakaTeleporterRelease00` | `teleporterInit` | `teleporterHandling` | `true` |
| `teleporterHandle00` | `osakaTeleporterHandle00` | `osakaHandlingR` | `teleporterHandling` | `false` |
| `houchouHandle00` | `osakaHouchouHandle00` | `osakaHandlingR` | `houchouHandling` | `false` |
| `houchouRelease00` | `osakaHouchouRelease00` | `houchouInit` | `houchouHandling` | `false` |
| `otamaHandle00` | `osakaOtamaHandle00` | `osakaHandlingR` | `otamaHandling` | `false` |
| `otamaRelease00` | `osakaOtamaRelease00` | `otamaInit` | `otamaHandling` | `false` |
| `flypanBHandle00` | `osakaFlypanBHandle00` | `osakaHandlingL` | `flypanBHandling` | `false` |
| `flypanBRelease00` | `osakaFlypanBRelease00` | `flypanBInit` | `flypanBHandling` | `false` |
| `milkHandle00` | `osakaMilkHandle00` | `osakaHandlingL` | `milkHandling` | `false` |
| `milkRelease00` | `osakaMilkRelease00` | `milkInit` | `milkHandling` | `true` |
| `iceCreamHandle00` | `osakaIceCreamHandle00` | `osakaHandlingL` | `iceCreamHandling` | `false` |
| `iceCreamRelease00` | `osakaIceCreamRelease00` | `iceCreamInit` | `iceCreamHandling` | `true` |

### Other commands

| Command | Parameters |
|---|---|
| `wait` | How many milliseconds she waits; without it, as long as the wait before. |
| `fadeColor` | Seven numbers: the red, green and blue the fade starts from, those it ends on, and the milliseconds it takes; below 1 the colour it ends on shows at once. With fewer it changes nothing. The picture of the room is multiplied by the colour, `1, 1, 1` being as it is and `0, 0, 0` black; the TV shop, the speech balloon and the menu stay. The last colour stays until another fade, so a script that darkens the room fades it back. |
| `changeAcce` | `"select"` draws which of her accessories to wear. Without it she takes them off, and one time in ten puts `chiyoMimi` on if she owns it. |
| `changeCloth` | Optionally the key of a garment to put on, `"pajama"` for `pajamaOrange`. Without one, or if she does not own it or the mode leaves it out (`clothDefault` with hirahira mode on, an `ordinary_excluded` garment with it off), one is drawn from those she owns and the mode lets her wear. |
| `roomOut` | `"in"` shows her, `"out"` hides her, and any other word moves her out of the room. `go_out` and `come_back` walk through the door and back. |
| `eaten` | The key of the item she ate, such as `milk`, which she no longer has. |
| `japanet` | None. The TV shop opens. |
| `ending` | None. The ending plays. |
| `blend` | A start and a length in ticks of 1/60 s, the length at least 1: she blends from her pose into the commands that follow. |
| `face` (`openosaka` layer) | A delay in milliseconds, then pairs of a face, by name or number, and how many milliseconds it shows. It starts with the next action. |
