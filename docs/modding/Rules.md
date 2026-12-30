# Rules

A mod can change what the actor decides to do: the odds of a gate, which scripts a choice may pick and with
what weight, what a script queues, and which script replaces another. It can also change what the shop sells and the
wardrobe holds, the TV shop's and the ending's timing, the sound cues, the lighting and the clock. Rules are Luau text
files in the `rules/` folder of the mod.

For an edit you can copy and test, start with [Rule recipes](Rule-Recipes.md).

```text
my-mod/
  mod.toml
  rules/
    10-gates.luau
    20-choices.luau
```

The game runs the rule files of the built-in rules first, then the files of each applied mod in load order, and inside a
mod in the lexicographic order of the file names. Each file sees what the files before it left. Name the files with a
numeric prefix when the order matters.

The files of one mod share their global variables and functions. A mod reads the globals of the built-in rules, but what
it writes stays its own: a function of a built-in name replaces that function for the mod's files only, and no mod sees
another mod's globals.

The built-in rules have two functions for a script to call with its `a`: `go_out(a)` queues the walk to the front door
and out of it, and `come_back(a)` the way back in.

```lua
data:extend {
  { type = "script", name = "my-mod:errand", run = function(a)
    go_out(a)
    a.emit("wait", "3000t")
    come_back(a)
  end },
}
```

## The three calls

A rule is a table with a `type` and a `name`; the pair identifies it. A file changes the rules with three calls:

```lua
-- Add rules. `after` or `before` places a new rule next to one of its own type; the default is the end.
data:extend {
  { type = "script", name = "my-mod:pause", run = function(a) a.emit("stand", "1500t") end },
  { type = "choice_record", name = "my-mod:fallback_pause", stage = "fallback_awake",
    key = "my-mod:pause", weight = 20, after = "fallback_dance" },
}

-- Change fields of a rule. A field is replaced as a whole; `unset` removes fields.
data:modify { type = "choice_record", name = "fallback_dance", weight = 5 }
data:modify { type = "choice_record", name = "fallback_roll", unset = { "when" } }

-- Remove a rule.
data:remove { type = "choice_record", name = "fallback_box" }
```

Declaring a name that already exists, changing or removing one that does not, or naming a field a type does not have is
an error that names the file.

## A choice of your own

A stage holds at most 128 records, shared by every mod, and each one a mod adds to `supplier_awake_main`, the usual one,
makes all the others rarer. A mod with several behaviours takes one place there and picks among them in a choice of its
own:

```lua
data:extend {
  { type = "choice", name = "my-mod:moods", source = "my-mod" },
  { type = "choice_stage", name = "my-mod:moods_stage", choice = "my-mod:moods" },
  { type = "choice_record", name = "my-mod:sulk", stage = "my-mod:moods_stage", key = "my-mod:sulk", weight = 3 },
  { type = "choice_record", name = "my-mod:hum", stage = "my-mod:moods_stage", key = "my-mod:hum", weight = 1 },
  { type = "choice_record", name = "my-mod:mood", stage = "supplier_awake_main", choice = "my-mod:moods", weight = 20 },
  { type = "script", name = "my-mod:sulk", run = function(a) a.emit("stand", "1500t") end },
  { type = "script", name = "my-mod:hum", run = function(a) a.emit("stand", "600t") end },
}
```

The record `my-mod:mood` competes in the supplier's stage with its weight. Only when it wins does the game pick from
`my-mod:moods`, with one more draw; the odds inside are the mod's own. The nested pick is part of the same pick, so
`f.draw` and `f.shop_offer` answer what they already answered. A choice no record leads to is refused, and so are choices
that pick from each other. A choice needs the same stages and records as the game's: every stage keeps a record of the
original layer with no `when` and a fixed weight, which can have `key = ""`.

## Types a mod may use

The [Rules reference](Rules-Reference.md) lists the prototypes and fields the game exposes. The game checks these
limits when rules load:

- A choice has 1 to 8 stages and a stage 1 to 128 records. The fixed weights of a stage add up to at most 32767.
- Every stage keeps one record of the original layer with no `when` and a fixed weight, so a pick always has an answer.
- A gate and a choice must carry a `source`: free text that says where the value comes from.
- A record gives `key`, a script or `""` for none, or `choice`, another choice to pick from when the record wins. A
  record's `key` and a replacement's `from` and `to` must name scripts that exist, and a `choice` must be declared.
- `after` and `before` place a new rule only where the game reads the order, as the reference says; elsewhere they are an
  error.

## Names

A mod names what it adds `<mod-id>:<slug>` when the name only identifies the rule: a gate, choice, stage, record,
replacement, script, action, face, audio event, animation marker, marker script, reaction, counter, option, ambience, wind, camera shot, prop, speech or screen effect. The slug is up to 64
lowercase letters, digits, `-` and `_`. Other mods change or remove the rule by that name, and a function reads a mod's gate as
`gates["my-mod:odds"]`.

An item, its `accessory` or `garment`, and the other types are named after what the game or the save looks up, such as an
item's key or a scene node, so their names stay plain.

The model sets and the models the scene finds by role are not open to mods.

## Actions, faces and audio events

A clip or sound uses its exact resource name without its folder or extension.

```lua
data:extend {
  { type = "action", name = "dance:dance", kind = "clip", group = "dance--gesture", zero_root = false },
  { type = "face", name = "dance:smile", texture = "DANCE_SMILE" },
  { type = "audio_event", name = "dance:beat", sound = "dance--beat", trigger = "manual" },
  { type = "script", name = "dance:gesture", run = function(a)
    a.emit("face", 0, "dance:smile", 1500)
    a.sound("dance:beat")
    a.cue("dance:dance")
  end },
  { type = "choice_record", name = "dance:fallback_gesture", stage = "fallback_awake",
    key = "dance:gesture", weight = 8 },
}
```

- An `action` uses a clip from `anims/`. A `clip` plays it: set `zero_root = false` to start at the actor's position
  or `true` for a clip authored at an absolute room position. Edit an existing action's `group` instead of replacing
  its clip file. An action a built-in command still uses cannot be removed.
- An `action` of `kind = "walk"` plays its clip while she moves `rate` room units per tick to an `x` and a `z`:
  `a.emit("dance:shuffle", 270, -100)`. The game's walk, at 0.936292, keeps her feet on the floor with a stride like
  its own. A mod's walk goes around the furniture as the game's `walk` and `walkSleep00` do; the game's other walking
  clips, such as the Segway's, go straight.
- An `action` of `kind = "wrapper"` plays its clip and moves a node of a room object, `child`, under `parent`, with its
  translation and rotation set to zero: at the start when `at_set = true`, and when the next action takes over when
  `false`. It needs `zero_root` as a `clip` does: `false` for a gesture made where she stands, `true` for a clip
  authored at a room position, as the game's own wrappers are. The game takes a carton in her hand with
  `parent = "osakaHandlingL", child = "milkHandling", at_set = false` and puts it back with
  `parent = "milkInit", at_set = true`. The nodes are the ones `openosaka mod targets --model MILK` lists; `child` is a
  node of a room object, and `parent` cannot be under it.
- A `face` binds an image under `textures/` to a selector value. A script shows it with the `face` command, whose
  parameters are a delay in milliseconds and then pairs of a face, by name or number, and a duration in milliseconds:
  `a.emit("face", 0, "dance:smile", 1500)`. It starts with the next action in the queue.
- `slot` is optional. Without it the face takes the first free value from 13, in load order, so it can change when the
  mods do. An animation track selects a face by number: give such a face a `slot` from 13 through 255 that no other face
  has. The stock slots 1 through 12 must stay, but their images can change.
- An `audio_event` uses an effect from `sounds/` of at most ten seconds. Use `trigger = "manual"` and queue it with
  `a.sound(name)`, or bind it to a selector listed in [Sounds](Sounds.md#event-sounds). A manual event plays when
  its command is reached, without taking the place of an actor action.
- An `animation_marker` identifies a frame on a character clip. A `marker_script` binds it to a script. See
  [Animation markers](Animations.md#animation-markers) for the fields and an example.

### Events of an action

What a `clip` or `wrapper` action does at frames of its clip goes in its `events`:

```lua
data:extend {
  { type = "audio_event", name = "dance:tap", sound = "dance--tap", trigger = "manual" },
  { type = "action", name = "dance:steps", kind = "clip", group = "dance--steps", zero_root = false,
    events = {
      { frame = 24, sound = "dance:tap" },
      { frame = 48, sound = "dance:tap" },
      { frame = 60, run = function(a) a.say("dance:hey", 900) end },
    } },
}
```

- `frame` is above 0 and below the period of the clip. An event happens in every repetition.
- `sound` plays a manual `audio_event`. `run` receives the actor like the `run` of a script. A sound, a face, a balloon,
  a light, a camera shot, a prop, an accessory, a gift and a counter take effect on that frame; an action it queues waits
  for its turn.
- The events belong to the action: the game's action with the same clip has none of them. An
  [animation marker](Animations.md#animation-markers) belongs to the clip, whatever action plays it.

### Where a clip plays and which way she faces

A clip with `zero_root = false` starts where she stands, facing the way she arrived. Send her somewhere first and the
same clip plays all over the room: `a.walk_drawn(blend)` walks to a spot the game draws, clear of the furniture, as her
own dances do.

After the length of the clip, `"heading"` and degrees turn her on her spot as it starts: 0 looks along `z` and 90 along
`x`. `"toward"` with an `x` and a `z` turns her to a point. The camera stands at about `x` 950 and `z` 850 until the
player moves it, so this dances anywhere, facing the player:

```lua
data:extend {
  { type = "script", name = "dance:anywhere", run = function(a)
    a.walk_drawn("both")
    a.emit("blend", 0, 20)
    a.emit("dance:steps", 4, "toward", 950, 850)
  end },
}
```

Do not animate `osakaRoot` to room positions in such a clip. One that does belongs to a single spot, and so does one that
meets furniture or an object standing in the room: give it `zero_root = true`, which ignores the heading.

Remove or change references before you remove the entry they name. References in data fields are checked when a mod
loads. A name computed by a script is checked when that command runs.

## Reactions

A `reaction` runs a script after something happens. Its `trigger` and the fields that go with it are the ones of an
[event sound](Sounds.md#event-sounds), without `manual`: `action-start`, `shop-offer`, `shop-purchase`, `item-worn`,
`item-shown`, `decor-cycle` and `poke`.

```lua
data:extend {
  { type = "script", name = "unbox:open", run = function(a)
    a.emit("face", 0, 4, 3000)
    a.emit("stand", "3000t")
  end },
  { type = "reaction", name = "unbox:parcel", trigger = "shop-purchase", item = "greenCap", script = "unbox:open",
    when = function(f) return not f.sleeping end },
}
```

She does not drop what she is doing. The reaction waits until no command is queued behind the action she is doing, then
its script is queued to run after it, ahead of the next pick she would make. A script that queues a long chain, such as a
visit to the shop, finishes first. While a reaction waits, and while its script is queued, further events of the same
reaction are ignored. Reactions that wait together run one after the other, in the order their events happened.

With `at_once = true` the script runs in the update after the event, beside what she is doing: a sound, a face, a balloon, a
light, a camera shot, a prop, an accessory, a gift and a counter take effect then, and an action it queues waits its turn. It
is what a click on an object needs to be answered at any moment. She did not pick such a script, so `latest_is` and
`repetition` do not see it.

```lua
{ type = "reaction", name = "my-mod:page", trigger = "poke", node = "bookRoot", script = "my-mod:open", at_once = true },
```

`when` is optional and is read when the script is about to run, with the facts `f` as a record's `when` has them. A
false answer drops the reaction until its event happens again. A reaction can run while she sleeps, so guard a script
that gets her up with `not f.sleeping`.

`poke` happens when the player clicks her without dragging: a drag turns the camera, and a click on the open TV screen
buys the offer instead. Without `at_once` she answers when she is free, so a click during a long action is answered after it.

```lua
data:extend {
  { type = "script", name = "tickle:giggle", run = function(a)
    a.emit("face", 0, 4, 2000)
    a.emit("stand", "2000t")
  end },
  { type = "reaction", name = "tickle:poked", trigger = "poke", script = "tickle:giggle" },
}
```

With `node`, `poke` waits for a click on an object of the room instead: the scene node of that name and everything that
hangs under it. It is a node of the room, of an item or of a model the mod brings for an
[item](#models-cards-and-images) or a [prop](#props), as [Room and rig](Room-and-Rig.md#reading-mod-targets---model)
lists them; `mod build` refuses a name no model has. A decoration has no node a rule can name.

```lua
{ type = "reaction", name = "my-mod:tv", trigger = "poke", node = "tvRoot", script = "my-mod:look" },
```

- The surface nearest to the camera under the pointer gets the click. When rules name several nodes above it, the
  closest one above gets it.
- An object that no rule names hides the ones behind it. She does not: a click that falls on her and on no named node is
  hers, whatever stands in front. Decorations and her shadow hide nothing.
- What is hidden gets no click and hides nothing: an item she does not own, a prop before `a.show`, a node a clip hides.
- Transparency does not count. A plane with the colour `[1, 1, 1, 0]` cannot be seen and still gets the click, which makes
  a small thing easier to hit.

While the game catches up on the time it was closed, no reaction fires or runs. One still waiting when the player quits
waits until they are back, however long that takes; so do the `a.give` and `a.count` still queued, which then go ahead of
the rest of the queue. A change of the mods, the game or the save in between drops them.

`world_state` in `openosaka debug run` and `debug mcp` lists the reaction whose script is queued as `reaction` and the
ones that wait as `waiting_reactions`. The `poke` tool clicks her there, and with `node` an object a rule waits for.

## Layers

`layer = "original"` rules are played always. `layer = "openosaka"` rules are played only with `game.hidden_content` on.
A mod's rules apply with every preset, `original` included: installing the mod is the choice to change the game.

## Facts and the actor

A function of a stage, a record or a weight receives the facts `f`: the clock, the money, the three needs, flags about
the actor and the session, what she owns and wears, the history of scripts, and draws. A `script`'s `run` function
receives the actor `a`, which reads the same facts and also queues commands and draws from the game's random stream.
[Rules reference](Rules-Reference.md) lists every member. Reading a fact draws nothing, so a script can react to it
without moving the random stream:

```lua
data:extend {
  { type = "script", name = "my-mod:broke", run = function(a)
    if a.money < 1000 and not a.worn("clothDefault") then
      a.emit("stand", "1500t")
    else
      a.cue("stand")
    end
  end },
}
```

Reading a member that `f` or `a` does not have is an error, and so is a key that names nothing: `active` and `worn` take
the name of an item, `count` the name of a [counter](#counters), `option` the name of an [option](#options), and `latest_is`, `repetition` and `repeated` the name of a script. A key written as a string is
checked when the rules load if the call is in a function the file gives to `when` or `weight`, written there or named
there, and is made on that function's first parameter. Any other key is checked when the function runs.

`hour` and `minute` are the time of the game day, which by default passes in twelve minutes. `month`, `day` and `weekday`
(1 for Sunday to 7 for Saturday) are the date on the computer's calendar, read when the game starts and again when the
day changes. A mod can use them to keep something for a day or a season:

```lua
data:extend {
  { type = "decor_visibility", name = "my-mod:cake",
    when = function(f) return f.month == 5 and f.day == 1 end },
}
```

A rule has no other way to read the computer's clock. The session journal records the date and every change of it, so a
replay sees the same days. A debug session and `play --scenario` use 2001-06-04, a Monday; set another one with the
`date` of `world_start` (`"2026-05-01"`), or change it during the run with the `date` of `set_time`.

The built-in rules are written with the same calls: the Luau files under `crates/openosaka-rules/rules/` of the source tree
(`gates`, `choices`, `scripts_original`, `scripts_openosaka`, `commands`) are examples for the commands a script queues and
for the shape of a choice.

## Counters

A rule cannot keep a variable of its own from one call to the next: what it needs to remember goes in a `counter`, a
number from 0 to its `max` that the save keeps.

```lua
data:extend {
  { type = "counter", name = "my-mod:days", max = 3 },
  { type = "counter", name = "my-mod:today", max = 1, reset = "day" },
  { type = "script", name = "my-mod:sneeze", run = function(a)
      if a.count("my-mod:today") == 0 then
        a.count("my-mod:days", 1)
        a.count("my-mod:today", 1)
      end
      a.emit("stand", "200t")
    end },
}
```

- `f.count(name)` reads a counter in a `when` or a weight, and `a.count(name)` in a script.
- `a.count(name, delta)` adds a whole number, which can be negative, when she reaches it in the queue, like `a.give`. A
  script that reads the counter right after still sees the old value. The value stops at 0 and at `max`.
- `reset` sends the counter back to 0 by itself: `wake` when she wakes up, `day` once the calendar date is another than
  that of its last change. Without it only a script changes it.
- A change is saved at once. A counter stays in the save while its mod is off and comes back with it; a save has room for
  255 of them. A save that holds a counter is in a newer format than one without.
- While the game catches up on the time it was closed, scripts neither count nor give. What was queued before the player
  quit is kept for when they are back, as with [reactions](#reactions).
- See the values with `openosaka save show` or in `world_state`, and set one with
  `openosaka save grant NAME --count my-mod:days=2`.

### A pick that does not repeat

`a.another(counter, ways)` draws a whole number from 1 to `ways` and never answers the one it answered last, which the
counter remembers:

```lua
local JOKES = { "my-mod:joke-cat", "my-mod:joke-soup", "my-mod:joke-train" }
data:extend {
  { type = "counter", name = "my-mod:joke", max = #JOKES },
  { type = "script", name = "my-mod:tell", run = function(a)
      a.say(JOKES[a.another("my-mod:joke", #JOKES)], 3000)
      a.emit("stand", "3000t")
    end },
}
```

Every other way is as likely as the next. With one way it is always 1. The `max` of the counter is at least `ways`.

## Options

An `option` lets the player choose how your mod behaves. The Mods page of the menu shows it under the mod, and your
rules read it with `f.option(name)` in a `when` or a weight and `a.option(name)` in a script.

```luau
data:extend {
  { type = "option", name = "my-mod:wave", label = "Wave when poked", default = true },
  { type = "option", name = "my-mod:mood", label = "Mood", values = { "calm", "giggly" }, default = "calm" },
  { type = "reaction", name = "my-mod:poked", trigger = "poke", script = "my-mod:answer",
    when = function(f) return f.option("my-mod:wave") end },
}
```

- Without `values` an option is a toggle: `default` is `true` or `false`, and `option` answers a boolean. With `values`,
  2 to 8 words of up to 32 characters, `default` is one of them and `option` answers the word chosen.
- The choice is kept in the `[mod_options]` table of the [settings file](../play/Settings.md), one line such as
  `"my-mod:mood" = "giggly"` (a toggle takes `true`, `false`, `"on"` or `"off"`). A word your mod no longer offers
  counts as not chosen.
- A change made in the menu applies from the next start, as turning a mod on or off does. `debug run` and `play` read the
  settings file you give with `--config`, so that is how to try each value.

## Items, clothes, the shop and the ending

The shop's rules are open to mods too: `item`, `accessory`, `garment`, `shop` and `ending`. A new item needs what its class
needs:

```lua
data:extend {
  { type = "item", name = "myCap", class = "accessory", price = 1200 },
  { type = "accessory", name = "myCap", node = "cap_Mugiwara", bucket = 0 },
  { type = "item", name = "myDress", class = "clothing", price = 3000 },
  { type = "garment", name = "myDress", ordinary_excluded = false, node = "miniSkirt", alternative = 0,
    pairs = { { "miniSkirt_m4", "clothHatan.tga" } } },
  { type = "item", name = "myCoupon", class = "room", price = 500 },
}
data:modify { type = "item", name = "milk", price = 100 }
data:modify { type = "shop", name = "shop", close_after_ms = 3000 }
```

- An accessory item needs an `accessory` of its name and a clothing item a `garment` of its name. A `room` item stands
  alone: the actor can own it and a rule can ask `f.active("myCoupon")`. [Models, cards and images](#models-cards-and-images)
  give it a model and a card.
- The name of an item is 1 to 255 printable ASCII characters, and the game and its mods declare at most 255 items
  together: the save stores them that way. `openosaka mod build` refuses a mod that breaks either limit.
- `label` is the name the menu's shelf shows, of up to 64 characters on one line: `{ type = "item", name = "omamori",
  label = "お守り", class = "room", price = 300 }`. The menu draws Latin letters, kana and the common kanji. Without it the
  shelf spells the key out. The save keeps the `name`, so a mod can change a label at any time.
- The game keeps items in key order. The wardrobe and the accessories keep their declaration order, and the wardrobe
  holds at most 32 garments.
- `a.emit("changeCloth", key)` puts on the garment `key` when she owns it and the mode allows it: hirahira mode leaves
  `clothDefault` out, and ordinary play the `ordinary_excluded` garments. For any other key she draws one of those she
  may wear. The hirahira setting is the player's, and rules cannot read it.
- `start = true` makes the item hers when a game starts, as the game's own rules do for `chair`, `door`, `tv`,
  `clothDefault`, `clothPink` and `nenekoCap`. The completion percent and the menu's shelf do not count a start item, and
  `ending` cannot be one. A save with no record of the item holds it as owned. After `data:modify` sets `start = false`,
  the shop sells the item in a save that does not own it.
- The items `chair`, `door`, `tv`, `kotatsu`, `clothDefault`, `clothPink`, `nenekoCap`, `chiyoMimi` and `ending` must
  stay, with their classes, because the game reads them by name. Only `ending` is of the class `ending`.
- Removing an item takes away its model, its card and its picture in the shop. Remove its `accessory` or `garment` too.
  A save made while a mod that removes a base item is on has no record of that item, and the game refuses the save
  without the mod; `openosaka mod build` warns about it.
- The ending is offered when every other item has been bought, so every item a mod adds postpones it until the actor has
  bought that one too, unless the item is [a gift](#gifts).
- `shop` and `ending` are one prototype each, named `shop` and `ending`: change them with `data:modify`.

A node, a texture, a model or a clip group that a rule names must exist. The game looks for a node in the models it loads,
which include the models a mod adds or replaces, for a wardrobe texture in the content's textures by the name of its file
(`foo.tga` is the texture `FOO`), for a catalog image or a model by its name and for a clip group among the animations.
`openosaka mod build` refuses a mod that names one it does not find, and says which field. A mod can bring the node in a
model it replaces, and the models and textures among its own files.

A save keeps what the game cannot place: a mod's item that is owned stays in the save while the mod is off, and comes back
when the mod does. A save written before the mod was installed is valid with it, and holds the item as not owned, unless
it is a start item. A save
has 255 places. When the items of the mods that are on leave too few for those of the mods that are off, the game prints a
warning and drops the ones that do not fit.

### Gifts

A script gives her an item with `a.give(key)`, and `offered = false` keeps an item out of the shop, so a gift is the only
way to own it:

```lua
data:extend {
  { type = "item", name = "myCharm", class = "room", offered = false },
  { type = "script", name = "<mod>:parcel", run = function(a) a.give("myCharm") end },
  { type = "reaction", name = "<mod>:thanks", trigger = "shop-purchase", item = "milk", script = "<mod>:parcel" },
}
```

- `a.give` takes effect in command order, as a purchase that costs nothing: the item is hers, a room item appears and a
  script can ask `f.active(key)`. It does nothing for one she already owns, and works for any item but `ending`.
- An item with `offered = false` needs no `price`, and the shop never offers it. The completion percent does not count it,
  the menu's shelf does not list it, and the ending does not wait for it. It needs no `shop_card`.
- A gift she owns stays in the save. `openosaka save show` lists it, and `save grant` can give it.
- Because `f.active(key)` reads it in every later run, a gift with no `item_model` also works as a yes-or-no memory that
  the save keeps.

### A body of your own

A garment's textures are drawn for one body. A mod that replaces hers declares a `body`, and says which garments were
made for it with their `body` field. A garment fits when its `body` is the one in force, which is the last `body` declared
in load order. Without any, the game's own body is in force and the garments without a `body` fit.

This mod puts a doll on `OSAKA` and takes over the two garments she starts with:

```text
doll/
  mod.toml
  models/OSAKA.rig.toml         hides her hair
  models/OSAKA.meshes.glb       the doll, with a material `doll_shirt`
  models/OSAKA.materials.toml   gives the materials their images
  textures/DOLL_SHIRT.png       the shirt of `doll_shirt` at rest
  textures/DOLL_PINK.png        the same shirt in pink
  rules/body.luau
```

[Rig Patches](Rig-Patches.md) and [Mesh Patches](Mesh-Patches.md) explain the files of `models/`. `mod.toml`:

```toml
api = 5
id = "doll"
name = "Doll"
version = "1.0.0"
```

`rules/body.luau`:

```lua
data:extend { { type = "body", name = "doll" } }

-- The game falls back to `clothDefault`, so it must fit. It shows the doll's own textures, and no node of its own.
data:modify { type = "garment", name = "clothDefault", body = "doll", unset = { "node" } }
-- Hirahira mode never wears `clothDefault`: it wears this one.
data:modify { type = "garment", name = "clothPink", body = "doll", unset = { "node" },
  pairs = { { "doll_shirt", "DOLL_PINK.tga" } } }
```

- Ordinary play wears `clothDefault` here and hirahira mode `clothPink`. Because they are the game's keys, a save made with
  the mod loads without it.
- The other garments do not fit. They are never drawn, `changeCloth` with their name draws one that fits, the shop does
  not offer them, and neither the completion percent nor the ending counts them. One she owns stays in the save.
- Their nodes, and `osaka_clothStandard`, which no garment names now, stay hidden. No item is needed to hide them.
- The textures of the body variants are not set on a declared body, so the model needs no material of the game's names,
  and each garment starts from the textures of the model.
- `alternative` counts as 0 whatever the garment says, so `osaka2003E` of `OSAKA` is always the body drawn. Give a garment
  with long sleeves a mesh of its own and name it as `node`.
- A garment of another mod fits the doll when it says `body = "doll"`. One without it does not, and may name nodes and
  materials the doll does not have.
- `clothDefault` without `body = "doll"` is refused, naming the mod that declared the body.

## Models, cards and images

A room item can have a model that the room and the TV shop show, and any item can have a card on the shop's plate. The
catalogs that hold them are open to mods:

```lua
data:extend {
  { type = "item", name = "myCushion", class = "room", price = 500 },
  { type = "item_model", name = "myCushion", model = "MYCUSHION", element = "myCushion_root" },
  { type = "shop_card", name = "myCushion", lines = { "ざぶとん" } },
}
```

- An `item_model` gives a `room` item its model. The room draws it while the actor owns the item and the shop draws it
  while it offers the item. The model is a model of the content or one the mod brings (`models/MYCUSHION.glb`,
  [Models](Models.md)). The scene loads it with the models it already lists, so no list needs a new entry.
- The shop draws the node whose name ends in `Handling`, as the content's item models have one, and the whole model
  when there is none. A node hidden at rest stays hidden, except above a `Handling` node.
- A skinned part of an item the shop sells needs three weights per vertex, the material `source_type` 3
  ([Model extras](Model-Extras.md)) and every bone at or below the `Handling` node, so parent the skeleton to it.
  `mod build` refuses a model the shop could not draw, and the game starts without a mod that has one.
- `element` is the scene element the model's root hangs under. It cannot be the name of a node of the model. Each item
  has its own, and `room_root` and `renderPntLightTransRoom` are taken. A model belongs to one item and cannot be one
  the scene uses for the actor, the room, the shop, the ending or a garment. A file that breaks these is refused.
- A `shop_card` is what the shop's plate shows for the item of its `name`. It has `texture` or `lines`. An item with no
  card shows the image of the TV model, which is the kotatsu's card.
- With `lines`, one or two strings of 1 to 32 characters, the game composes the card: the lines in M PLUS Rounded 1c and
  the item's price in the digits of the base game's cards. The font draws Latin letters, kana and the common kanji, and
  leaves another character blank. A line stands left of the price and is squeezed when it is longer than that room.
- With `texture`, the card is an image, price included: the name of an image of the content, such as
  `TV_ITEM57_BLUECLOTH`, or of the mod (`textures/TV_ITEM_MYCUSHION.png`, [Textures-and-UI](Textures-and-UI.md)).
- A `clothing_sprite` is the picture the shop shows for a clothing item, such as `CLOTHR_CLOTHBLUE`. A clothing item
  without one shows its card.
- An `item_handle` holds a clip of an item's model at its first frame while the shop shows the item. Its name is the
  model, such as `LIGHTSABER`, and `group` is the clip group.
- The OpenOsaka menu shows an item as a sticker on the shelf and on a save's sticker row: for an item a mod adds, the
  paper disc of its class until the mod brings `ui/sticker_<item name>.png`, a 128 pixel square image
  ([Textures-and-UI](Textures-and-UI.md), "Item pictures in the menu").
- `end_texture` lists the images the ending loads, and `end_material` binds a material of the credits to one of them. A
  material that no `end_material` names keeps the image of its model, and a name that matches no material does nothing.
- `overlay_light` and `light_owner` are one prototype each, named `overlay` and `renderPntLightTransRoom`: change them with
  `data:modify`. The first is the light of the overlay draws and the point the speech balloon is projected from. The
  second is the scene root that carries the room's point light.
- The models the scene finds by role and its model sets are not open to mods. To change the actor's or the room's model,
  replace its file.

### An accessory with its own model

An `accessory` shows either a `node` that the actor's model already has, or a rigid model of the mod on one of her
joints. The second form leaves `OSAKA` alone, so two mods with accessories do not replace each other:

```lua
data:extend {
  { type = "item", name = "dangoPin", class = "accessory", price = 800 },
  { type = "accessory", name = "dangoPin", bucket = 0, model = "DANGOPIN", joint = "headAcce",
    position = { 0.6, 1.2, 0 }, rotation = { 0, 0, -0.4 } },
}
```

- The model is `models/DANGOPIN.glb`, a static model without a skin, physics or cloth ([Models](Models.md)). One
  accessory owns it. Author it in rig units, like the rest of what she wears
  ([two scales](Room-and-Rig.md#two-scales)).
- `joint` is a node of the actor's model, such as `headAcce`, `koshi` or a hand ([node names](Room-and-Rig.md#reading-mod-targets---model)).
  The model follows it in every clip, and is hidden when she is.
- Hang what she wears on her head or face from `headAcce`, the node that carries the game's own hats. On Osaka it rests
  exactly on `head`. A mod that replaces her with a character whose head has another size moves and scales `headAcce` to
  fit, and what hangs from `head` misses that: it floats, at the size of Osaka's head.
- `position`, `rotation` and `scale` place the model's origin in the joint's axes. Without them the origin sits on the
  joint. In the rest pose the joint axes are not the room's, so check the placement with
  `openosaka debug preview --item dangoPin --out DIR`.
- The shop shows the model when it offers the item, as it does a room item's.
- The `bucket` is the group `changeAcce` draws one of, so a mod's cap takes turns with the game's caps.

A script can put an accessory on and take it off by its item key: `a.wear("dangoPin")` and `a.unwear("dangoPin")` take
effect in command order, like an action. Wearing takes off the other accessories of the same bucket, and does nothing
for one she does not own. Give several accessories the same `set = "<mod>:<slug>"` to make them one outfit: they are put
on and taken off together, and a `changeAcce` that draws one of them wears the others she owns.

### Props

A `prop` is a thing of the mod's own that nobody buys or owns, such as a pick she turns takoyaki with. It stands in the
room, hidden, until a script or a clip shows it:

```lua
data:extend {
  { type = "prop", name = "tako:pick", model = "TAKOPICK", element = "takoPick_root" },
  { type = "action", name = "tako:take", kind = "wrapper", group = "osakaMilkHandle00", zero_root = false,
    parent = "osakaHandlingL", child = "takoPickHandling", at_set = false },
  { type = "action", name = "tako:put", kind = "wrapper", group = "osakaMilkRelease00", zero_root = false,
    parent = "takoPickInit", child = "takoPickHandling", at_set = true },
  { type = "script", name = "tako:turn", run = function(a)
    a.show("tako:pick")
    a.cue("tako:take")
    a.emit("stand", "2000t")
    a.cue("tako:put")
    a.hide("tako:pick")
  end },
}
```

- The model is `models/TAKOPICK.glb`: no physics or cloth. One prop owns it, in room units. It is rigid, or skinned to
  joints of its own, which a clip bends with rotation tracks; a skin to her skeleton is refused. Its nodes need names no other model has, since clips and wrappers find a node by name.
- `element` is the name of the scene root the model hangs under. It is no node of the model.
- To put the prop in her hand, give the model a node to move, as the game's items do with `<x>Root` above `<x>Init`
  above `<x>Handling`, and move `<x>Handling` with `wrapper` actions. The move sets its translation and rotation to
  zero, so it sits at the hand node: model the held part around its origin, and place `<x>Init` where the prop rests.
- Anything she holds hangs from a hand node this way, part of a prop or of a room item. Do not animate it beside her
  hand with translation tracks of its own: they are positions in the room, so the thing drifts from her fingers as
  soon as the arm, the spot she stands on or the model's resting place changes, and `mod build` warns about it. Turn
  it in her hand with rotation tracks on `osakaHandlingR` or `osakaHandlingL`, and let the arm carry it. A `wrapper`
  that takes something puts its hand node back to rest as it starts, so the clips that turn the thing are the one that
  takes it and the ones after. The clip before the take ends with her hand where the thing rests, and the clip after
  the put-back starts there.
- `a.show(name)` and `a.hide(name)` take effect in command order. A clip shows and hides the prop with a render-gate
  track on `element`: `"nodes": { "takoPick_root": { "visible": [[0, 0], [30, 1]] } }` in a
  [clip file](Animations.md#editing-a-clip-as-json).
- A shown prop stays until something hides it, so end the script the way it started.

A prop can move by itself, whatever she is doing. Name clips that move its nodes and nothing else:

```lua
data:extend {
  { type = "prop", name = "fair:lantern", model = "LANTERN", element = "lantern_root",
    clip = "lanternHang", loop_from = 60, leave = "lanternGo", moves = { "lanternJump" } },
  { type = "script", name = "fair:look", run = function(a)
    a.show("fair:lantern")
    a.emit("stand", "3000t")
    a.play("fair:lantern", "lanternJump")
    a.emit("stand", "3000t")
    a.hide("fair:lantern")
  end },
}
```

- `clip` plays from the moment the prop shows, one frame an update of the game. With `loop_from` it goes back to that
  frame after its last: put the way it comes in before it, and make the last frame equal to it. Without `loop_from` the
  last frame holds.
- `a.play(name, clip)` has it play one of its `moves` once. Its own `clip` goes on counting meanwhile, and the prop
  returns to where that has got to. In a `poke` reaction with `at_once`, it answers a click.
- `leave` plays when `a.hide` hides the prop, which is gone when the clip ends. The script does not wait for it. Showing
  the prop before then brings it in from the first frame.
- From one clip to another it takes 14 updates. What a clip does not move is where the model has it.
- One clip can serve several props only if their nodes had the same names, which two models cannot have: write one for each
  prop.
- A clip file for a prop needs no `base`, since it does not pose her.

### Speech balloons

A `speech` is what she says or thinks, and `a.say(name, ms)` shows it over her head for `ms` milliseconds of the game,
up to 60000. Give it `lines`, and the game writes them in a balloon:

```lua
data:extend {
  { type = "speech", name = "tako:hm", lines = { "Is it still hot?" }, style = "think" },
  { type = "speech", name = "tako:yum", lines = { "Takoyaki!", "たこ焼き！" } },
  { type = "script", name = "tako:talk", run = function(a)
    a.say("tako:hm", 2000)
    a.emit("stand", "2000t")
    a.say("tako:yum", 2000)
    a.emit("stand", "2000t")
  end },
}
```

- `lines` is 1 to 3 lines of 1 to 40 characters each, without control characters. The balloon takes the size of its
  text, and a line too wide for the narrowest canvas is set narrower to fit.
- `style` is `"say"`, the default, a rounded box with a tail, or `"think"`, a cloud with small circles under it.
- The words are set in the game's font, which has Latin letters with their accents, kana and the 2,965 level 1 kanji of
  JIS X 0208. `mod build` refuses a character the font lacks and names it, such as `鬱` or an emoji.

A speech can be an image instead, for a balloon of your own drawing. It has `texture` in place of `lines`, and no
`style`:

```lua
data:extend { { type = "speech", name = "tako:drawn", texture = "TAKO_YUM" } }
```

- The image is `textures/TAKO_YUM.png`, with transparency around the balloon. Draw the words and the balloon's shape
  into it; the game adds neither.
- It is drawn at its own size on a canvas 480 pixels high (800 with `window.clip`), and grows with the window. Point a
  tail at the middle of its bottom edge. A large image can cover her face: about 100 to 200 pixels wide reads well.

Both kinds behave the same:

- The middle of the bottom edge stands over her head, and the balloon is kept inside the canvas.
- `a.say` takes effect in command order and does not wait: the commands after it run while the balloon shows. One
  balloon shows at a time, so another `a.say` replaces it.
- It follows her while it shows, is drawn over the room and the shop, and is hidden while she is out of the room and
  during the ending.
- `world_state` names the speech that shows under `speech`, so a scenario can expect it.

### Camera shots

A `camera_shot` is a framing the camera takes while a script asks for it: `a.shot(name, ms)`, up to 60000 milliseconds
of the game.

```lua
data:extend {
  { type = "camera_shot", name = "tako:close", zoom = 600 },
  { type = "camera_shot", name = "tako:desk", x = -60, z = -40, y = 40, zoom = 900 },
  { type = "script", name = "tako:show", run = function(a)
    a.shot("tako:close", 4000)
    a.emit("stand", "4000t")
  end },
}
```

- `zoom` goes from 100, part of a face, to 2700, the whole room. The game's own camera frames 800 and wider. `x` and `z`
  in [room units](Room-and-Rig.md#the-floor) fix the point it looks at; without them it follows her. `y` is the height
  looked at, 30 by default.
- The camera eases to the shot in about two seconds, frames exactly that point, and glides back. It takes effect in
  command order and does not wait; another `a.shot` replaces it.
- The player wins: nothing moves while the camera is set to manual, or after a drag or wheel turn until the camera
  returns on its own. The ending scene wins too.

### Lights

A mod can put coloured lights in the room, and dim the room's own light while they show.

A light is a node of a mod's model with `extras.openosaka.light` ([Model Extras](Model-Extras.md#node-nodesextrasopenosaka)).
The model can be anything the room shows: a prop, a room item, a decoration, an accessory or a model you replace.

```json
{ "name": "lampBulb",
  "extras": { "openosaka": { "light": { "color": [1.0, 0.3, 0.2], "radius": 150 } } } }
```

- The light is where the node is and moves with it. The node needs no mesh.
- It is on while the node shows: while she owns the item, while the decoration's condition holds, between `a.show` and
  `a.hide` of a prop, and as a clip's render-gate track says.
- Its brightness is the node's x scale: 1 as modelled, 0 off, at most 100. A clip animates it with an `sx` track. A node
  with a mesh is scaled with its light, so put the light on an empty child node to dim it without squashing the mesh.
- It lights the room, her, the items, the props and the decorations: the colour is multiplied by the surface's own, fades
  smoothly to nothing at `radius` [room units](Room-and-Rig.md#the-floor), and is brighter on surfaces that face it. It
  adds to the room's own light, and the two together light a surface up to its own colour and no further, so it shows
  little where the room is already bright. It casts no shadow. The TV shop, the speech balloon and the menu are not lit.
- At most 8 lights act at once. With more, the strongest do, by brightness times the largest of `color` times `radius`;
  equal ones go by the order of the models and their nodes.

`a.roomlight(r, g, b, ms)` in a script multiplies the room's own light, its lamp and its ambient light, by `r`, `g` and
`b` (0 to 4, `1, 1, 1` being as it is) for `ms` milliseconds of the game, up to 60000:

```lua
data:extend {
  { type = "prop", name = "desk:lamp", model = "DESKLAMP", element = "deskLamp_root" },
  { type = "script", name = "desk:night", run = function(a)
    a.roomlight(0.2, 0.2, 0.3, 4000)
    a.show("desk:lamp")
    a.emit("stand", "4000t")
    a.hide("desk:lamp")
  end },
}
```

- It takes effect in command order and does not wait. The colour eases in and out over half a second (over half of `ms`
  each when that is shorter than a second), and the light is the room's own again once `ms` has passed, also if the
  script is interrupted after it.
- One holds at a time. Another `a.roomlight` replaces it, starting from the colour that shows.
- The lights of mods keep their own brightness, so a dark room shows their colours best.
- `a.emit("roomlight", r, g, b, ms)` queues the same.
- `world_state` gives the colour that shows under `room_light`, or `null`, so a scenario can expect it.

### The hour

`a.clock(hour, minute)` in a script puts the room's clock on that time, `minute` being 0 when it is left out:

```lua
data:extend {
  { type = "script", name = "tako:overslept", run = function(a)
    a.emit("sleep", "3000t")
    a.clock(11, 30)
  end },
}
```

- It takes effect in command order and does not wait. The daylight is that hour's at once, and time goes on from there:
  `f.hour` and `f.minute` read the new time from the next update.
- Only the clock moves. Hunger, sleepiness, money and the calendar date stay as they are, and a counter with
  `reset = "wake"` still waits for her to wake.

### Screen effects

A `screen_effect` rule names a shader of the mod that runs over the whole picture of the room while a script's
`a.screen(name, ms)` lasts, up to 60000 milliseconds. [Shaders](Shaders.md#over-the-screen) has the shader's interface
and an example. It adds nothing to the room light: combine it with `a.roomlight` to dim the room for it.

The `fadeColor` action ([Sound, lighting and the clock](#sound-lighting-and-the-clock)) is different: it multiplies the
whole picture of the room, lights included, and stays until another fade.

### Wind

A `wind` moves her hair, as the electric fan does, while its `when` holds (always without one): a draught through the
window, a storm, the fan of a decoration of your own. It moves nothing else, and only with the
`modern.secondary_physics` setting on, which it is by default.

```lua
data:extend {
  { type = "wind", name = "tako:draught", yaw = 90, strength = 0.5,
    when = function(f) return f.hour >= 18 end },
  { type = "wind", name = "tako:fan", x = 60, y = 30, z = -40, yaw = 0 },
}
```

- `yaw` is where it blows toward, in degrees around the vertical: 0 toward +z, 90 toward +x.
- With `x`, `y` and `z` it is a stream like the fan's, which opens from that point and fades with the distance; without
  them it blows the same everywhere. Winds that blow together are no stronger than one at full strength.
- Its condition is read as a decoration's, so `f.option` can turn it off; `world_state` lists the winds that blow under
  `winds`.

## Obstacles

Her walks, and the walks a mod adds, go around the chair, the TV stand and the kotatsu. Furniture a mod puts on the
floor is walked through unless an `obstacle` keeps her off it: a circle of the floor, at `x` and `z` in
[room units](Room-and-Rig.md#the-floor), of `radius` room units.

```lua
data:extend {
  { type = "item", name = "myTable", class = "room", price = 800 },
  { type = "obstacle", name = "<mod>:table", item = "myTable", x = 120, z = 100, radius = 50 },
}
```

- With `item`, a room item, the circle stands only while the room shows it, that is, while she owns it. Without `item` it
  is always there, as for a [decoration](Mod-Layout.md).
- A walk that crosses the circle first goes to a point beside it, then on. She is about 150 units tall, so give the
  furniture's footprint and a little margin.
- A walk that starts or ends inside a circle goes straight, so a script of the mod can walk her up to its furniture. A
  point beside the circle that would fall inside another circle, or leave her no nearer her goal, is skipped, and she
  walks through. Circles that overlap or stand against a wall are the usual cause.
- The walks the game draws at random can still end inside a circle.

## Sound, lighting and the clock

Six more types are open: `cue`, `sound_cue`, `sound_element`, `palette`, `time_fade` and `world`.

```lua
data:modify { type = "world", name = "world", start_seconds = 21600, start_ratio = 60 }  -- 06:00, half speed
data:modify { type = "cue", name = "shop_open", key = "chime" }                          -- another jingle
data:modify { type = "palette", name = "night", vectors = {
  { 0.4, 0.4, 0.6, 1 }, { 0.2, 0.2, 0.3, 1 }, { 0.5, 0.5, 0.5, 1 }, { 0.4, 0.4, 0.4, 1 } } }
```

- `start_ratio` is the game seconds that pass per real second while the game runs. `start_seconds` is not where every run
  starts. In modern pacing with a save, the clock starts at your local time on the first visit, then continues from the
  last close plus the real time you were away ([Osaka's routine between visits](../play/Saves.md#osakas-routine-between-visits)).
  After you add or change a mod, it starts at local time again. `start_seconds` applies with `game.pacing = "original"`,
  with a seed (`--seed` or `game.seed`), without persistence and in `openosaka debug` runs. `--world-seconds` replaces it.
- `world`, `cue` and the lighting come in fixed numbers: one `world`, one `cue` for each of `shop_open`, `shop_pay` and
  `doorbell`, five `palette` in the order dawn, noon, evening, night and the night of a sleeping actor, and six
  `time_fade`. Change them with `data:modify`; a file that leaves another count is refused.
- A cue key is one of the keys of the game's audio dispatch, which the [Rules reference](Rules-Reference.md) lists. A mod
  changes which of the game's sounds plays, and can replace a sound with the sound files of the mod ([Sounds](Sounds.md)).
- A `sound_cue` names a scene node that fires a cue while its gate is open. It can be added and removed, and each cue key
  belongs to one node. A node no model has never fires, so a name that matches nothing does nothing.
- A `sound_element` is a scene element the sound walker visits. Its place in the list is the order simultaneous cues play in.
  The actor's `osaka_mdl_root` must stay.
- The colours change only the picture. The clock's start changes `f.hour`, so it changes what the actor picks too.
- [Lights](#lights) adds coloured lights and dims the room's own light under them.
- A script can dim or tint the room for a moment with the `fadeColor` action: red, green and blue it starts from, those
  it ends on, and the milliseconds it takes. `a.emit("fadeColor", 1, 1, 1, 0.25, 0.25, 0.6, 800)` turns it night blue and
  `a.emit("fadeColor", 0.25, 0.25, 0.6, 1, 1, 1, 800)` brings it back. A time of 0 changes the colour at once. The
  colour stays until another fade.

## What a file can use

Rule files run in a sandbox. They see `math` (without `random`), `assert`, `error`, `type`, `tonumber`, `ipairs`,
`select` and `f32(x)`, which rounds to a 32-bit float. There is no `string`, `table`, `pairs`, `tostring` or `pcall`, and no
access to files, the clock or the network. All chance comes from `f.draw`, `a.draw`, `a.rand` and `a.rolled`, so the same
seed and the same rules give the same world. A rule function must not keep state in a variable of its file.

### Places

`places` holds the spots the mod names in its [`places.toml`](Mod-Layout.md#places), each with its `x`, `y`, `z` and
`heading`:

```lua
data:extend {
  { type = "script", name = "my-mod:visit", run = function(a)
    a.walk(places.tree.x + 60, places.tree.z, "both")
    a.emit("stand", "2000t", "toward", places.tree.x, places.tree.z)
  end },
}
```

A name the file does not have is an error.

### Code shared between mods

A mod gives others what it puts in the table `exports`, in any of its files:

```lua
-- library/rules/poses.luau
function exports.gesture(name, group)
  data:extend { { type = "action", name = name, kind = "clip", group = group, zero_root = false } }
end
exports.colours = { night = { 0.2, 0.2, 0.4 } }
```

`require` answers that table to a mod whose `mod.toml` lists the first one under
[`[[requires]]`](Mod-Manifest.md#dependencies):

```lua
-- my-mod/rules/dance.luau
local library = require("library")
library.gesture("my-mod:wave", "my-mod--wave")
```

- What `require` answers is a copy that cannot be changed, with everything the other mod's files put there. Change a rule
  that mod declared with `data:modify`, and declare a rule from a table it exports with `data:extend`.
- A function runs with the globals and the `places` of the mod that wrote it, on behalf of the one that calls it: what it
  declares belongs to the caller and takes the caller's names, and an error in it names the caller.
- The other mod must be installed and before this one in the load order, as for any prerequisite. Its author keeps the
  names and meanings of the exports from one version to the next, or changes the version that `[[requires]]` states.

The name a mod's script gives `a.emit`, `a.cue`, `a.at_origin` or `a.rolled` is an action of the game or of a mod, or one
of the game's own commands, `face` and `blend`. Any other name is an error of the script.
[Commands](Rules-Reference.md#commands) lists every one with the parameters it reads, as in `a.emit("blend", 0, 30)`.
The game never shows the TV shop and the ending together: when `japanet` or `ending` asks for one while the other is
up, it waits for that one to close.

A file must be Luau text. Compiled bytecode is refused. A rule file is at most 256 KiB and a mod has at most 32 of them.
A call that loops without end is stopped by a budget of instructions and the file is reported as an error.

## How the game applies rules

`openosaka mod add` and `openosaka mod build` run the rule files with the built-in rules and the layers before the mod, and
refuse a mod whose rules do not load. The error names the file.

At start the game runs the rules again with every applied mod. A mod whose rules do not load with the mods before it
(another mod removed a rule it changes, or changed it in a way it cannot follow) is left out, with the mods that require
it, and the game prints `mod <id> ignored: its rules do not load: ...`. The same happens to a mod whose rules name an
asset the content does not hold: `mod <id> ignored: its rules name an asset the content lacks: ...`. The other mods keep
playing.

`openosaka mod list` shows, for each mod, what its rule files add (`+`), change (`~`) and remove (`-`), and lists as a
conflict a rule that two mods change or remove. The last mod in the load order runs on what the other left.

A rule function that fails while the game runs does not stop the game: one that reads a gate another mod removed, returns
the wrong type, calls `error`, never ends, or names a sound or an object the game does not have, and a script that queues
a number that is not finite or is past 16777216, a `blend` shorter than a tick, or a clip repeated more often than the
game can count its frames (a time in ticks ends in `t`, as in `"2000t"`). The game starts again without the mod that gave
the rule its function, prints `mod <id> ignored: its rules failed while playing: ...` and keeps the other mods. That is
the mod that declared the rule or last set the function on it, also when the function is one of the game's, such as
`go_out`; the error names its file. A failure of a function that no mod gave is a failure of the built-in rules and ends
the run with the error. The build refuses what the built-in rules read: a gate they use cannot be removed (change its
`chance`), and neither can the items, choices and scripts they name. Check what else reads a rule before you remove it:
the mod that removes it is not the one that fails.

A session recording stores a digest of the rule files that were applied, and a replay reports when its rules are not the
recording's.

## Writing and checking rules

`openosaka mod init my-mod my-mod --template rules` creates a project with a rule file that changes one weight.
The commands that help while you write:

- `openosaka mod build --check my-mod` loads the rule files against the built-in rules and the mods before it in the load
  order, and reports the first error with its file. `--pack out.zip` also writes the archive.
- `openosaka debug rules types > rules.d.luau` writes definitions of the globals and of every type for a Luau language
  server, so an editor completes fields and checks them. Put the file next to the project, outside `rules/`.
- `openosaka debug rules diff` lists what the applied mods' rule files add (`+`), remove (`-`) and change (`~`) against the
  built-in rules, with the old and new value of each field. A field that holds a function shows the mod that set it.
- `openosaka debug rules dump` prints every rule the session plays as one JSON object per line, with the file that
  declared it. A function is written `<function>`.
- `openosaka debug rules reference` prints the [Rules reference](Rules-Reference.md) page.
