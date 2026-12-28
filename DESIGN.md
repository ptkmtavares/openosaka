---
version: alpha
name: OpenOsaka
description: >-
  Visual identity and in-game menu of OpenOsaka: a mail-order sticker sheet laid over Osaka's small room.
  The marks and the existing controls are settled; new screens, layouts, shapes and colors are open to invention.
---

# OpenOsaka design

How OpenOsaka looks, moves and speaks, for people and coding agents who draw something for it. The file follows the
[DESIGN.md format](https://github.com/google-labs-code/design.md): the `yaml` blocks hold exact values and the prose says
what they are for. Crates and data flow are in [ARCHITECTURE.md](ARCHITECTURE.md).

## Overview

Picture the sticker sheet that comes with a Japanese mail-order catalog of the early 2000s: thick ink outlines, cream
paper, one red speech bubble, gold stars, and a kotatsu drawn with the same care as the logo. That sheet lies on top of a
small 3D room where a girl called Osaka is doing nothing in particular.

The roots are the original game, *Ayumu Kasuga's Mail Order Life*, and *Azumanga Daioh*. The periwinkle panel, the cream
card and the 環境設定 star come from the game's own settings panel; the red bubble comes from its splash screen and the
anime's logo.

Osaka's personality sets the tone: observant, unhurried, funny without trying. Notice an ordinary thing and draw it
well. She is also the one who takes a thought somewhere nobody expected, and the design may do the same.

People use OpenOsaka in two ways, and both limit the design. Some play it in a window for a few minutes. Others leave it
on the desktop as a wallpaper all day. The room is what they came for, so the interface arrives fast, answers and leaves.

### Room to invent

The sections below record what OpenOsaka looks like today. Learn the sensibility from them, then draw what the subject
needs, even when nothing here looks like it.

| | What | How to treat it |
| --- | --- | --- |
| Keep | The two brand marks. Readable text. A state that does not depend on color alone. Keyboard access and reduced motion. The room and the `original` preset as the game has them | These hold everywhere. A change to a mark or to the original's look needs the maintainer's approval |
| Reuse | A control the menu already has: switch, option, row, field, dialog | Same job, same control, so the player learns it once |
| Invent | Screens, layouts, shapes, colors, motifs, lettering, illustration, transitions, and controls for a job the menu does not have yet | Open. A different answer is welcome when the subject gives it a reason |

Start from the subject. Ask what it is in the life of the person in that room, what the player feels on reaching it, and
what form it would take if this menu did not exist. Look at the running game and at the real thing before drawing. This
file suggests no motifs for new work on purpose: a suggestion would turn into the next habit. Set aside the first idea
that comes to mind if it would come to anyone, and look for the one that only fits here.

An invention makes sense when it passes three questions:

1. Does it come from this subject, or would it fit any other screen just as well?
2. Can the player still tell what is happening, what can be pressed and how to leave?
3. Would the idea survive without its ornament?

For an open brief, sketch at least two directions that differ in structure, and let one of them use none of the current
motifs. A new screen can look unlike the menu. To replace the look of a screen that ships, show the maintainer a picture
first.

### What this file covers

| Surface | What applies |
| --- | --- |
| The OpenOsaka menu | Everything here. A new kind of page inside it can have its own layout and motif |
| Logo, icon, splash, README images | Colors, Shapes, and Brand marks and images |
| A new tool, page or poster for the project | The identity when it has to be recognized as OpenOsaka. An independent piece can choose its own palette, type and technique |
| The 3D room, Osaka, her clothes and items | Not this system. They follow the imported game: scale, materials and light of the room, never sticker outlines or brand colors |
| The original settings panel (`window.menu = "original"`) and anything the `original` preset shows | Nothing here. That look is the original game's and stays as it is |

The menu reads its values from `@crates/openosaka-menu/src/tokens.rs`. When the two disagree, the code is right and this
file needs the fix. Inside the workspace, use those constants and the existing widgets instead of retyping values.

## Colors

```yaml
colors:
  primary: "#C4161C"
  secondary: "#7E9BDB"
  tertiary: "#FFD22B"
  neutral: "#FFF7E2"
  ink: "#211C1A"
  shadow-night: "#3A4F86"
  page-day: "#FAF5E8"
  page-night: "#11141D"
  light:
    ink: "#211C1A"
    ink2: "#5E544E"
    ink3: "#716860"
    card: "#FFF7E2"
    card2: "#FFFDF7"
    subtle: "#EFE7D4"
    line: "#D6CCB5"
    frame: "#5C82CF"
    frame2: "#4A6DB8"
    rim: "#2A3248"
    shadow: "#211C1A"
    crimson: "#C4161C"
    action: "#C4161C"
    action2: "#941218"
    gold: "#FFD22B"
    gold2: "#D99B00"
    rose: "#C04560"
    sage: "#457051"
    oak: "#8B6135"
    plum: "#45405F"
    plum2: "#36324B"
    money: "#A83B39"
    warn: "#A45100"
    danger: "#B81D24"
    info: "#3963B3"
    sel: "#FDEBB8"
    hover: "#F6EDD6"
    scrim: "#181D2A"
    focus: "#211C1A"
    on-frame: "#1A1614"
    on-tab: "#FFF7E2"
    on-count: "#FFF7E2"
    toast-link: "#FFD22B"
    toast-ok: "#FFD22B"
    toast-info: "#7E9BDB"
    warn-bg: "#FBE6CF"
    danger-bg: "#F8DCD9"
    info-bg: "#DDE6F6"
    ok-bg: "#DCEBDD"
  dark:
    ink: "#F6F1E7"
    ink2: "#B3AB9E"
    ink3: "#A49E92"
    card: "#1B202E"
    card2: "#202636"
    subtle: "#2A3145"
    line: "#39425C"
    frame: "#4B6DB5"
    frame2: "#3B5797"
    rim: "#0C0F17"
    shadow: "#3A4F86"
    crimson: "#E5484D"
    action: "#C93E43"
    action2: "#B92E34"
    gold: "#FFD23F"
    gold2: "#FFD23F"
    rose: "#EE6E8A"
    sage: "#77B388"
    oak: "#D49B5E"
    plum: "#5A5578"
    plum2: "#47435F"
    money: "#FFD23F"
    warn: "#FFA94D"
    danger: "#FF5C62"
    info: "#7398E6"
    sel: "#3A3524"
    hover: "#252C3E"
    scrim: "#05070C"
    focus: "#FFD23F"
    on-frame: "#FFFDF7"
    on-tab: "#F6F1E7"
    on-count: "#211C1A"
    toast-link: "#3B66B8"
    toast-ok: "#4E7D5B"
    toast-info: "#3B66B8"
    warn-bg: "#3A2C1C"
    danger-bg: "#3C1F22"
    info-bg: "#1E2A44"
    ok-bg: "#1E3127"
```

The palette reads as print: warm paper, warm ink, a few flat inks on top. The top-level names are the identity and do not
change with the theme. `light` and `dark` are the two palettes of the menu, with the same names in both, so a
component names a role once and the theme supplies the value.

| Color | Role |
| --- | --- |
| Splash crimson `primary` | The 大 bubble and the main action of a screen |
| Settings periwinkle `secondary` | The 環境設定 star, the band of the logo and the app icon, the frame of the banners |
| Marigold `tertiary` | Stars, and in the menu the option that is chosen |
| Paper cream `neutral` | Cards, keylines, text on crimson and plum. It stands in for white |
| Warm ink `ink` | Text, outlines, hard shadows by day. It stands in for black |
| `shadow-night` | The hard shadow on dark surfaces, where ink would disappear |
| `page-day`, `page-night` | The page behind cards, outside the game |

Inside the menu:

| Role | Use |
| --- | --- |
| `frame`, `frame2` | The blue panel, and its hovered and idle tabs. README cards use `frame` too |
| `on-frame`, `on-tab` | Text on the panel; text and icons on an idle tab |
| `card`, `card2` | The list page, and the lighter detail page, fields and buttons |
| `subtle`, `line` | Tracks and quiet pills; rules and the outlines of controls at rest |
| `ink`, `ink2`, `ink3` | Main text, secondary text, and hints or settings that do not apply |
| `sel`, `hover` | The selected and the hovered row |
| `crimson` | The bar of the selected row and the line where a dragged row will drop |
| `action`, `action2` | The main button and the one that confirms a loss, at rest and under the pointer |
| `rose` | Japanese names beside a heading, the stamp of a finished game, and the dot of a value changed from its default |
| `sage` | It applies now, it worked |
| `oak` | It waits for the next start, always with a dashed outline |
| `plum` | Quit |
| `money` | Yen |
| `warn`, `danger`, `info`, with their `-bg` | Notes: the color for the icon, the `-bg` for the fill, `ink` for the sentence |
| `on-count` | A count on a `warn` or `oak` fill |
| `toast-link`, `toast-ok`, `toast-info` | Undo, the check and the information icon of a toast |
| `scrim` | Darkens the room behind the menu, 35% by default (`interface.menu_dim`) |

The menu is light from 6:00 to 18:00 on the room's clock and dark at night, unless `interface.menu_theme` fixes one.
README images do the same: the light theme shows the room by day and the dark theme shows it at night.

The palette can grow. A new subject may bring a color of its own, or a whole scheme. Inside the menu, give the color a
role and a name, a value for each theme, and readable text on it. A color that already has a meaning in the menu keeps
it.

### Contrast

Text needs 4.5:1 against its fill, or 3:1 when it is large; an icon that carries meaning needs 3:1. The text roles of the
menu meet 4.5:1 in both themes on the fills they are drawn on, and a test in `tokens.rs` checks each pair: add yours
there. Two things stay below. Disabled controls fade on purpose, and the cream label of the star badge relies on its ink
shadow.

| Text | Fills it is safe on |
| --- | --- |
| `ink`, `ink2` | `card`, `card2`, `subtle`, `sel`, `hover` |
| `ink3`, `oak`, `money` | `card`, `card2`, `sel`, `hover` |
| `rose` | `card`, `card2` |
| `sage`, `info` | `card`, `card2` and their own `-bg` (`ok-bg` for `sage`) |
| `danger` | `card2`, `hover`, `danger-bg` |
| `warn` | `warn-bg` |
| `neutral` | `action`, `action2`, `plum`, `plum2` |

Color never carries a state alone. The chosen option is gold and has a star, a waiting change is oak and dashed, a
warning has its triangle.

## Typography

```yaml
typography:
  title:
    fontFamily: M PLUS Rounded 1c
    fontSize: 17px
    fontWeight: 900
    lineHeight: 1.15
  badge:
    fontFamily: M PLUS Rounded 1c
    fontSize: 13.5px
    fontWeight: 900
    lineHeight: 1.02
    letterSpacing: 0.02em
  group:
    fontFamily: M PLUS Rounded 1c
    fontSize: 12.5px
    fontWeight: 900
    lineHeight: 1.3
  tab:
    fontFamily: M PLUS Rounded 1c
    fontSize: 12px
    fontWeight: 800
    lineHeight: 1
  option:
    fontFamily: M PLUS Rounded 1c
    fontSize: 11.5px
    fontWeight: 800
    lineHeight: 1
  label:
    fontFamily: M PLUS Rounded 1c
    fontSize: 11.5px
    fontWeight: 700
    lineHeight: 1.35
  body:
    fontFamily: M PLUS Rounded 1c
    fontSize: 11.5px
    fontWeight: 500
    lineHeight: 1.5
  button:
    fontFamily: M PLUS Rounded 1c
    fontSize: 11px
    fontWeight: 800
    lineHeight: 1
  note:
    fontFamily: M PLUS Rounded 1c
    fontSize: 10.5px
    fontWeight: 700
    lineHeight: 1.45
  caption:
    fontFamily: M PLUS Rounded 1c
    fontSize: 10px
    fontWeight: 700
    lineHeight: 1.35
  fact:
    fontFamily: M PLUS Rounded 1c
    fontSize: 9.5px
    fontWeight: 800
    lineHeight: 1.3
  micro:
    fontFamily: M PLUS 1 Code
    fontSize: 8.5px
    fontWeight: 700
    lineHeight: 1.2
    letterSpacing: 0.1em
  code:
    fontFamily: M PLUS 1 Code
    fontSize: 10.5px
    fontWeight: 700
    lineHeight: 1.5
  number:
    fontFamily: M PLUS 1 Code
    fontSize: 17px
    fontWeight: 700
    lineHeight: 1.1
```

M PLUS Rounded 1c has round ends like the hand-drawn 大, and sets Latin and Japanese in one voice. Weight does the work
that size does elsewhere: the title is only half again as large as the body, and Black against Medium separates them.
Black is for names, ExtraBold for things you press, Bold for labels, Medium for sentences.

M PLUS 1 Code is for what the player could type or count: settings lines, paths, keys, money, counts. `micro` is the only
style in capitals, for the small headings of a list (`SMOOTHING`, `VIEWS`). README images use Monaspace Neon for code and
figures.

These sizes are points of the menu's 640 by 480 layout, which grows with the window, so they are not CSS pixels for a web
page. At 1920 by 1080 one point is 2.25 pixels and the body is about 26 pixels tall. For a page or an image, choose a
readable body size and keep the ratios. The player can set the text from 55% to 130% (`interface.text_size`).

Hand lettering or another display face can carry a title, a poster or a special page when it says something M PLUS does
not. Check its license and that it has the glyphs, and keep the text people read in the families above.

Both families are under the SIL Open Font License. The menu embeds subsets; a new kanji in a bold label needs the steps
in the [font README](crates/openosaka-menu/fonts/README.md).

## Layout

```yaml
spacing:
  panel-inset-x: 14px
  panel-inset-top: 24px
  panel-inset-bottom: 12px
  panel-pad-x: 8px
  block-gap: 6px
  control-gap: 6px
  toolbar-pad: 8px
  detail-pad: 14px
  rail: 112px
  detail-min: 252px
  detail-max: 420px
```

The menu is an open catalog: a list on the left page, the chosen thing on the right page. Settings adds a narrow index
rail before the list. The frame holds the tabs and the playing save at the top, and at the bottom what waits for a
restart, the key hints, Quit and Back to the room.

The layout is 480 points high and at least 640 wide. A wider window gives the pages more room and leaves the controls the
same size. The Settings detail page takes 40% of the width, between `detail-min` and `detail-max`; Saves and Mods give it
46%, from 268 to 460 points.

Distances are small and set by eye for each component; there is no 4 or 8 point grid to snap to. It is dense because it
competes with the room for the screen. Inside a page, separate groups with a heading and a hairline before you reach for
another box.

Two pages suit things that are picked from a list. Content of another nature deserves a layout that comes from how it is
read, and it can take the whole spread, as the item shelf does. Whatever the shape, keep the way out in the same place
and make it work at 640 by 480.

Long values never push the layout. A value that does not fit beside its label drops to a second line, a longer one ends
in an ellipsis, and the whole text shows on hover.

## Elevation & Depth

In the menu and the marks, depth is paper on paper: solid offsets with no blur, no gradient and no glow. There are two
kinds, and an element has at most one.

| Kind | Belongs to | Construction |
| --- | --- | --- |
| Hard shadow | Surfaces: the panel, a speech bubble, a sheet, the star badge | The same shape in `shadow`, moved right and down by the same amount: 5 for the panel, 4 for what floats over it, 3.5 for the badge |
| Lip | Things you press or have chosen: main buttons, the selected tab, the chosen option, key caps. The code line has one too | The same shape in `rim`, 3 lower and 0.75 wider on every side. A press moves the control down 2 and leaves 1 of the lip |

The extra width of the lip hides the light seam that shows when two antialiased edges share a pixel.

A dialog also dims the panel under it. A toast has neither shadow nor lip: an ink pill with a ring of `card` and a ring of
`rim`.

A halftone of small dots, 7 points apart at 14% opacity, gives the blue frame its printed texture. Keep it off the pages,
where people read.

New work can build depth in another way, with real light, gradients and texture included, when its subject calls for it.

## Shapes

```yaml
rounded:
  key: 4px
  rail-item: 7px
  field: 8px
  code: 9px
  chip: 10px
  card: 11px
  sheet: 12px
  panel: 16px
  bubble: 16px
  pill: 9999px
```

These are the shapes of the menu as it is. Controls and surfaces have an outline and round corners; list rows run flat
from edge to edge. Buttons, tabs and options are pills. Fields, key caps and the counter at the foot are rounded boxes, so
a button and a field never look alike.

| Outline | Width |
| --- | --- |
| Panel and other large shapes, in `rim` | 2.5 |
| Controls, in `rim` when raised or chosen and `line` at rest | 2 |
| Chips, counts, dashed "next start" marks | 1.5 |
| Rules between rows, in `line` at 55% | 1 |

The star has five points and an inner radius of 0.56 of the outer one, plumper than a geometric star. The current menu
uses it for "here": the badge names the open tab, a small one marks the rail item and the selected tab, one stamps the
chosen option, and one is the thumb of every slider. The badge leans back 12 degrees and the title star a little; stars
inside controls stand upright.

It has enough work already, so a new page or feature looks for its own shape first. What can tie that shape to the rest is
the hand: a clear silhouette, a confident outline, one odd detail. Another technique works too when the idea is about it.

A speech bubble is a rounded box with a curved tail, both edges bending the same way. It opens above the control that
asked, or below when there is no room, and keeps that side while it is open; a new window size chooses again. Its tail
leans the other way near the right end. With no control to point at, it has no tail.

A finished game has two marks. In the list and at the head, a small stamp takes the place of the completion percent: 完 in
a ring, in `rose`, leaning 10 degrees to the left. It says that the game was finished and not how. The save's own page
keeps the percent and has Osaka's new television stuck on the corner of the Completion card. A save at 100% that has not
seen the ending has neither.

Icons live on a 24-unit square with strokes of 2.5 to 3.4 units and round caps and joins, or as solid shapes with rounded
corners. They are drawn in code in `crates/openosaka-menu/src/view/icons.rs`; an icon font or a thin line set does not
match the weight of the type.

## Motion & Micro-interaction

```yaml
motion:
  panel-slide:
    duration: 100ms
    timingFunction: cubic-bezier(0.5, 1, 0.89, 1)
  switch-knob:
    duration: 120ms
    timingFunction: cubic-bezier(0, 0, 0.58, 1)
  page-fade:
    duration: 140ms
    timingFunction: cubic-bezier(0, 0, 0.58, 1)
  peek:
    duration: 150ms
    timingFunction: cubic-bezier(0, 0, 0.58, 1)
  sheet-in:
    duration: 160ms
    timingFunction: cubic-bezier(0.3, 1.2, 0.5, 1)
  bubble-in:
    duration: 180ms
    timingFunction: cubic-bezier(0.3, 1.4, 0.5, 1)
  toast-in:
    duration: 200ms
    timingFunction: cubic-bezier(0.3, 1.4, 0.5, 1)
  stamp:
    duration: 220ms
    timingFunction: cubic-bezier(0.3, 1.6, 0.5, 1)
  sticker-hover:
    duration: 260ms
    timingFunction: cubic-bezier(0.3, 1.6, 0.5, 1)
  badge-turn:
    duration: 320ms
    timingFunction: cubic-bezier(0.3, 1.4, 0.5, 1)
  ticket-fly:
    duration: 520ms
    timingFunction: cubic-bezier(0.4, 0, 0.3, 1)
```

Paper things move like paper: they slide in, get stamped, flip over, and stop. Curves overshoot once and settle. The
panel takes the 100 ms of the original game's panel and accepts clicks when it arrives.

In the menu, each movement answers something the player did:

| Moment | What moves |
| --- | --- |
| The menu opens or closes | The panel slides from the left edge |
| Another tab | The badge turns one point and its two sparks fly back into place |
| An option is chosen | Its star lands like a rubber stamp |
| A change has to wait for a restart | A small ticket flies from the control to the counter at the foot, which bumps |
| Something needs an answer | The bubble grows out of the tip of its tail |
| Pointer on an item sticker in the shelf | It lifts and tilts 7 degrees, neighbors in opposite directions |
| Click on the badge | It spins, faster with each quick click. This is the one toy, and nothing depends on it |

An open menu at rest is still. The one repeating movement is the outline of a key cap, which blinks while it waits for a
key. A redraw of the same page does not replay its entrance.

A new object can move in its own way, taken from what it is and what it weighs. Keep frequent actions as quick as the
ones above and spend longer moments on rare ones. Every new movement needs a still version.

`interface.menu_motion = "reduced"` replaces the slide with a 150 ms fade and removes the turns, pops and flights. What
they told the player stays as an outline: a gold ring marks the counter that grew and the mod that moved.

Sound follows the same scale. A tab has the fullest cue and a list row the lightest, and no message depends on being
heard.

## Voice & Content Strategy

The interface is a considerate neighbor: short, exact, never cute at the player's expense. Osaka does not narrate it.
Warmth comes from what is said. Quitting with nothing pending reads "Osaka keeps her routine while you are away." and the
main button reads "Back to the room".

| Topic | Rule | Example |
| --- | --- | --- |
| Case | Sentence case everywhere; capitals only in `micro` | "Edge smoothing" |
| Buttons | The verb of what happens. An ellipsis when it asks something first | "Restart now", "Delete…" |
| Settings | What it changes, then what it costs | "Multisample anti-aliasing of the room geometry. It costs graphics memory." |
| Dialogs | One short question or fact, then the consequence. Never explain the buttons | "Delete spare?" "Its files and backup go. This cannot be undone." |
| Refusals | The reason, and the way out when there is one | "The save that plays cannot be deleted. Play another save first." |
| Empty lists | What is true now | "No mod is on" "The game plays its own content." |
| Timing | "At the next start" for whatever waits, the same words everywhere | "Applies at the next start" |
| Money and numbers | Yen sign and thousands comma, two decimals for completion, a multiplication sign for scale | "¥50,000", "0.00%", "1.00×" |

Say *save*, not profile or slot. Say *mod*, not plugin. Say *the room*, not the scene or the level. Other terms are in
[GLOSSARY.md](GLOSSARY.md).

Japanese names things here. It appears on the badge (環境設定 settings, セーブ saves, 改造 mods), beside a group heading
that already says the same in English, and on the logo's title band (春日歩の通販生活, the original game's name). Use a real
word that a reader of Japanese would expect there, or leave it out. Text the original game shows is content: leave it as
it is.

Punctuation is plain: straight quotes, no em dash, no exclamation marks, no emoji.

## Components

```yaml
components:
  panel:
    backgroundColor: "{colors.light.frame}"
    rounded: "{rounded.panel}"
  page-list:
    backgroundColor: "{colors.light.card}"
    textColor: "{colors.light.ink}"
    typography: "{typography.label}"
    rounded: "{rounded.card}"
  page-detail:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    typography: "{typography.body}"
    padding: "{spacing.detail-pad}"
  tab:
    backgroundColor: "{colors.light.frame2}"
    textColor: "{colors.light.on-tab}"
    typography: "{typography.tab}"
    rounded: "{rounded.pill}"
    height: 25px
  tab-selected:
    backgroundColor: "{colors.light.card}"
    textColor: "{colors.light.ink}"
  button:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    typography: "{typography.button}"
    rounded: "{rounded.pill}"
    padding: 10px
    height: 24px
  button-hover:
    backgroundColor: "{colors.light.hover}"
  button-primary:
    backgroundColor: "{colors.light.action}"
    textColor: "{colors.neutral}"
  button-primary-hover:
    backgroundColor: "{colors.light.action2}"
    textColor: "{colors.neutral}"
  button-danger:
    backgroundColor: "{colors.light.danger-bg}"
    textColor: "{colors.light.danger}"
  button-danger-confirm:
    backgroundColor: "{colors.light.action}"
    textColor: "{colors.neutral}"
  button-quit:
    backgroundColor: "{colors.light.plum}"
    textColor: "{colors.neutral}"
  button-quit-hover:
    backgroundColor: "{colors.light.plum2}"
    textColor: "{colors.neutral}"
  option:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    typography: "{typography.option}"
    rounded: "{rounded.pill}"
    padding: 11px
    height: 26px
  option-chosen:
    backgroundColor: "{colors.light.gold}"
    textColor: "{colors.ink}"
  row:
    backgroundColor: "{colors.light.card}"
    textColor: "{colors.light.ink}"
    typography: "{typography.label}"
    height: 27px
  row-hover:
    backgroundColor: "{colors.light.hover}"
  row-selected:
    backgroundColor: "{colors.light.sel}"
  row-value:
    backgroundColor: "{colors.light.card}"
    textColor: "{colors.light.ink2}"
    typography: "{typography.note}"
  switch:
    backgroundColor: "{colors.light.subtle}"
    rounded: "{rounded.pill}"
    width: 26px
    height: 15px
  switch-on:
    backgroundColor: "{colors.light.gold}"
  field:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    typography: "{typography.code}"
    rounded: "{rounded.field}"
    height: 26px
  code-line:
    backgroundColor: "{colors.light.card}"
    textColor: "{colors.light.ink}"
    typography: "{typography.code}"
    rounded: "{rounded.code}"
  note-info:
    backgroundColor: "{colors.light.info-bg}"
    textColor: "{colors.light.ink}"
    typography: "{typography.note}"
    rounded: "{rounded.field}"
  note-warn:
    backgroundColor: "{colors.light.warn-bg}"
    textColor: "{colors.light.ink}"
  bubble:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    rounded: "{rounded.bubble}"
    width: 330px
  sheet:
    backgroundColor: "{colors.light.card2}"
    textColor: "{colors.light.ink}"
    rounded: "{rounded.sheet}"
    width: 430px
  toast:
    backgroundColor: "{colors.light.ink}"
    textColor: "{colors.neutral}"
    typography: "{typography.button}"
    rounded: "{rounded.pill}"
```

The values name the `light` palette; the dark theme takes the same role from `dark`, and only the toast inverts, to cream
with ink text, so its link and icons have colors of their own. Text on gold is ink in both themes. A variant lists what
differs from its base.

These are the controls that exist. Use them for the jobs they do, and design a new one when none fits.

| Component | Source | How it behaves |
| --- | --- | --- |
| Buttons, tabs, options, rows, switches, sliders, fields | `@crates/openosaka-menu/src/view/widgets.rs` | A button is raised with a lip when it is the main step, and flat when it is one of several |
| Notes, toasts, key hints, sticker row | `@crates/openosaka-menu/src/view/widgets/accessories.rs` | A toast lasts 3 seconds, or 6 when it offers Undo; four at most are on screen |
| Segmented control, links, progress bar | `@crates/openosaka-menu/src/view/widgets/controls.rs` | Segments filter or sort a list, or switch a card between two modes. The values of a setting are options |
| Shelf tiles, save and mod rows, status pills | `@crates/openosaka-menu/src/view/widgets/cards.rs` | An item without a picture gets a paper disc with the icon of its class |
| Speech bubble dialog | `@crates/openosaka-menu/src/view/frame/dialog.rs` | Buttons sit at the right, Cancel first. Focus stays inside, and Escape or a click outside closes it |
| Star, lip, shadow, halftone | `@crates/openosaka-menu/src/view/shapes.rs` | Drawing helpers. A new shape joins them here |
| Speech bubble and its tail | `@crates/openosaka-menu/src/view/overlays.rs` | One outline for the body and the tail |

One `action` button per view, so the main step is never in doubt. Delete and Remove are outlined in `danger` where they
are offered, and a dialog that confirms a loss names what goes. An option the machine or the build cannot use stays
visible with a dashed outline and says why, so the player learns that it exists. Disabled buttons drop to 45% opacity.

Everything works from the keyboard. The focus ring is 2.5 wide in `focus`, sits 1.5 outside the control, and shows only
when the last input was a key.

To see a page of the real menu, render it with the `menu_open` and `menu_frame` tools of `openosaka debug run`.

## Brand marks and images

| Mark | Meaning | Where |
| --- | --- | --- |
| The 大 bubble | "This is OpenOsaka". 大 opens both 大阪 (Osaka) and 大王 (Daioh), and looks like someone throwing her arms open | App icon, favicon, splash, README, anything that signs the project |
| The periwinkle star | "The game is talking". It carries a short Japanese title or a number | The menu badge, numbered cards |

They meet only in the splash emblem, where the star is pinned to the bubble's rim. The bubble stays out of the menu, and
the star never replaces the logo.

Each mark is a sticker: the art, a cream keyline, an ink rim and a hard shadow to the lower right. The shadow is ink on
light surfaces and `shadow-night` on dark ones. Leave a quarter of the bubble's width clear on every side. Do not recolor
it, straighten its letters, swap 大 for another character or add a glow.

| File | Use |
| --- | --- |
| `@assets/brand/icons/icon-256.png`, `@assets/brand/icons/icon-32.png` | App icon. The small one is a separate drawing with less detail; do not scale the large one down to it |
| `@assets/brand/icons/favicon.ico` | Browser tabs |
| `@assets/brand/splash/splash-openosaka.png` | The emblem of the startup window, shown at half its pixel size |
| `@assets/brand/banner-light.png`, `@assets/brand/banner-dark.png` | The horizontal logo in place, with item stickers |
| `@assets/brand/stickers/` | The item stickers of the menu, one file for each item key, 128 pixels a side |

Never rebuild a mark from pixels or let a model redraw it. If no published file fits, ask in an issue for an export.

Pictures of the game are frames from the real renderer, without retouching. Frame and caption go around them: the `frame`
blue with an ink rim, and a cream pill with the time and what is happening ("12:45 · Osaka, at home"). Pair every light
image with a dark one, day with night. A feature card has the picture on the left; on the right a numbered star, a title,
one sentence, and the setting or command on a code pill.

Behind a banner or a card, use quiet marigold swirls on cream by day and a starfield by night, faint enough that the text
does not notice. Item stickers show things from the shop, one object each, with the marks' outline and no face.

The [GPL](LICENSE) covers the project's code and documentation, not the images in `assets/` or the original game's
characters. The [README](README.md#license) has the terms.

## Do's and Don'ts

- Do start from the subject, and follow it to a layout, a shape or a color this file does not have.
- Do let the room show. The menu can fade while a key is held, and leaves with one press.
- Do keep the same control for the same job, and spend the invention where the content is new.
- Do draw both themes, and look at them over a bright and a dark room.
- Do try the longest real value, Japanese text, 130% text and a 640 by 480 window.
- Do give each picture one idea.
- Do say in the handoff what you invented and why, so the next person can build on it.
- Don't scatter stars, dots or Japanese to make something feel like OpenOsaka. A page without any of them can be the most
  faithful one.
- Don't fall back on a look that would suit any other app.
- Don't add a sample idea for new work to this file. Describe what exists, and give the reason that led to it.
- Don't use scanlines, pixel fonts or film grain as a shortcut to nostalgia. Use them when the subject is a screen.
- Don't redraw or recolor the marks, or put the 大 bubble on a button or a heading.
- Don't restyle the original panel, or outline things inside the 3D room as if they were stickers.
- Don't make the player wait for an animation.
