# Clips and faces

Every animation clip and face texture of the game, and what each one shows. A mod needs the clip name to replace a clip
or to build on one ([Animations](Animations.md)), and the action name to play it from a script ([Rules](Rules.md)).

The clip is the file `anims/<clip>.glb`. The action is the name a script queues, as in `a.cue("box00")`; an action of
`none` means no action of the game plays the clip, and a mod can give it one with an
[`action` rule](Rules.md#actions-faces-and-audio-events). Lengths are in frames, 60 to the second.
`openosaka mod targets anims/` lists the clips of your content with their lengths.

To watch one:

```sh
openosaka debug preview --action box00 --out preview
```

A preview shows the clip alone. Many clips expect an object in the room or in her hand, which the script that plays them
takes out first; the room shows an object only when she owns it.

## Standing about

Where she stands; none of these move her across the room.

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaStand01` | `stand` | 240 | Stands, breathing. The default pose. |
| `osakaSenti00` | `senti00` | 300 | Looks up to one side, as if thinking. |
| `osakaSenti01` | `senti01` | 600 | Brings a hand to her chin and looks up. |
| `osakaHiji00` | `hiji00` | 450 | Looks down, crosses her arms over her chest, then lets them drop. |
| `osakaHechyo01` | `hechyo01` | 440 | Closes her eyes with a weary face, mouth open. |
| `osakaMonkey01` | `monkey` | 50 | A loop of small side steps with one hand up by her face. |
| `osakaMonkey02` | `monkeySleep00` | 90 | The same step with her eyes shut. |
| `osakaTeijin00` | `teijin00` | 600 | A dance: steps from side to side and twice crosses her hands in front of her face. |
| `osakaWashHand00` | `washHands00` | 160 | Raises both hands above her head, smiling. |
| `osakaWashHand01` | `washHands01` | 180 | Keeps both hands up and waves them. |
| `osakaBox00` | `box00` | 120 | Raises her hands in front of her chest. |
| `osakaBox01` | `box01` | 150 | Holds her hands together at her chest, then lowers them. |
| `osakaBox02` | `box02` | 54 | Snaps her hands up to her chest and holds them. |
| `osakaBox03` | `box03` | 200 | Hands at her chest and eyes shut, lifts one knee and holds it. |
| `osakaFuro00` | `furo00` | 290 | Stands still. Carries the first bath sound (`furo0`). |
| `osakaFuro01` | `furo01` | 210 | Stands still. Carries the second bath sound (`furo1`). |
| `osakaFuro02` | `furo02` | 190 | Stands still. Carries the third bath sound (`furo2`). |
| `osakaFuro03` | `furo03` | 1350 | Stands still. Carries the humming in the bath (`furo3`). |
| `osakaOtama00` | `otama00` | 150 | Stands still. Carries the ladle sound (`otama`). |
| `osakaOtama01` | `otama01` | 160 | Stands still. Carries the ladle sound (`otama`). |

## Walking and the floor

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaWalk04` | `walk` | 60 | Her walk. |
| `osakaWalk03` | `walkSleep00` | 70 | Sleepy walk: head down, arms held out in front. |
| `osakaWalk02` | none | 80 | Walks on the spot facing forward, arms held slightly out. No action of the game plays it. |
| `osakaOsageChiyo00` | `osageChiyo00` | 240 | Walking with her arms down, seen on the way to the bed. |
| `osakaRoll00` | `roll00` | 660 | Sits down on the floor and lies back. |
| `osakaRoll01` | `roll01` | 200 | Lying on her back, rolls over onto her front. |
| `osakaRoll03` | `roll03` | 300 | Rolls back from her front onto her back. |
| `osakaRoll04` | `roll04` | 480 | Pushes herself up on her arms, legs still on the floor. |
| `osakaRoll05` | `roll05` | 460 | Gets up from the floor. |
| `osakaSit00` | none | 210 | Sits low with her hands held out in front, as on a small stool. No action of the game plays it. |
| `osakaSitDown00` | none | 620 | Goes down from standing into the pose of `osakaSit00`. No action of the game plays it. |

## Desk and chair

Placed at the desk, where the chair stands.

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaChairDown00` | `chairDown00` | 800 | Pulls the chair out and sits down at the desk. |
| `osakaChair00` | `chair00` | 990 | Sits at the desk, working with her arms on it. |
| `osakaChair01` | `chair01` | 60 | A short still moment at the desk. |
| `osakaChair02` | `chair02` | 360 | Keeps working, arms moving on the desk. |
| `osakaChair03` | `chair03` | 180 | Sits resting at the desk. |
| `osakaChair04` | `chair04` | 540 | Works at the desk again, leaning in. |
| `osakaChairUp00` | `chairUp00` | 500 | Gets up and leaves the chair. |
| `osakaChairRideOn00` | `chairRideOn00` | 360 | Climbs onto the chair backwards, straddling it. |
| `osakaChairRide00` | `chairRide00` | 920 | Rides the chair facing its back, swaying and smiling. |
| `osakaChairRide01` | `chairRide01` | 1600 | Rides, tips over, lands on the floor with the chair and gets back up. |
| `osakaChairRideOff00` | `chairRideOff00` | 360 | Gets off the chair. |

## Kotatsu

Placed at the kotatsu. The room shows the kotatsu only when she owns it.

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaKotatsuIn00` | `kotatsuIn00` | 240 | Walks up and sits down at the kotatsu. |
| `osakaKotatsuOut00` | `kotatsuOut00` | 600 | Gets up from the kotatsu. |
| `osakaKotatsu00` | `kotatsu00` | 420 | Sits and dozes, eyes closing. |
| `osakaKotatsu01` | `kotatsu01` | 630 | Nods off, head dipping toward the table. |
| `osakaKotatsu02` | `kotatsu02` | 840 | Dozes, then opens her eyes. |
| `osakaKotatsu03` | `kotatsu03` | 520 | Lies down on the floor with her head on the side and sleeps. |
| `osakaKotatsu04` | `kotatsu04` | 60 | Lies asleep, still. |
| `osakaKotatsu05` | `kotatsu05` | 560 | Wakes and sits up. |
| `osakaKotatsu06` | `kotatsu06` | 900 | Leans forward and slumps down behind the table. |
| `osakaKotatsu07` | `kotatsu07` | 900 | Comes up from behind the table and sits again. |
| `osakaKotatsu08` | `kotatsu08` | 90 | Lies still behind the table. |
| `osakaKotatsu09` | `kotatsu09` | 90 | Lies still behind the table. |
| `osakaKotatsu10` | none | 160 | Sits on the floor with her back to the camera. No action of the game plays it. |
| `osakaEatDown00` | `eatDown00` | 460 | Sits down to eat at the kotatsu. |
| `osakaEatUp00` | `eatUp00` | 480 | Gets up after eating. |
| `osakaEatUp01` | `eatUp01` | 480 | Gets up after eating; it looks like `osakaEatUp00`. |
| `osakaMilk00` | `milk00` | 240 | Sits at the kotatsu with the milk. |
| `osakaMilk01` | `milk01` | 400 | Sits holding the milk. |
| `osakaMilk02` | `milk02` | 960 | Drinks, then makes faces. |
| `osakaMilkHandle00` | `milkHandle00` | 30 | Crouches at the mini fridge to take the milk. |
| `osakaMilkRelease00` | `milkRelease00` | 30 | Stands at the kotatsu and puts the milk down. |
| `osakaIceCream00` | `iceCream00` | 90 | Sits at the kotatsu eating ice cream. |
| `osakaIceCream02` | `iceCream02` | 240 | Sits longer over the ice cream. |
| `osakaIceCreamHandle00` | `iceCreamHandle00` | 30 | Crouches at the mini fridge to take the ice cream. |
| `osakaIceCreamRelease00` | `iceCreamRelease00` | 100 | Sits at the kotatsu and puts the ice cream down. |
| `osakaPapaMakura00` | `papaMakura00` | 780 | At the kotatsu, takes the orange cat cushion and lies back on it. |
| `osakaPapaMakura01` | `papaMakura01` | 360 | Lies on the cushion, turning her head. |
| `osakaPapaMakura02` | `papaMakura02` | 240 | Lies on the cushion, eyes shut. |
| `osakaPapaMakura03` | `papaMakura03` | 360 | Lies on the cushion. |
| `osakaPapaMakura04` | `papaMakura04` | 700 | Gets up from the cushion and puts it back. |

## Bed

Placed at the bed.

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaSleepIn00` | `sleepIn` | 1080 | Walks to the bed, sits on it and lies down. |
| `osakaSleepIn01` | `sleepInSleep00` | 1300 | Goes to bed with her eyes already closing. |
| `osakaSleep00` | `sleep` | 300 | Sleeps on her back. |
| `osakaSleep01` | `sleep01` | 270 | Lifts her hands over her face in her sleep. |
| `osakaSleep02` | `sleep02` | 180 | Hands raised, then lowers them, still asleep. |
| `osakaSleep03` | `sleep03` | 680 | Sleeps with her hands raised by her face. |
| `osakaSleep04` | `sleep04` | 400 | Sleeps with her hands raised. |
| `osakaSleepUp00` | `sleepUp00` | 200 | Half wakes: sits up slowly from lying down. |
| `osakaSleepUp01` | `sleepUp01` | 200 | Lies back down from sitting. |
| `osakaSleepOut00` | `sleepOut` | 320 | Gets out of bed and stands. |
| `osakaSleepOut01` | `sleepOut01` | 330 | Sits up in bed. |
| `osakaSleepOut02` | `sleepOut02` | 480 | Sitting, lies back down again. |
| `osakaSleepOut03` | `sleepOut03` | 60 | Sits on the bed. |
| `osakaSleepOut05` | `sleepOut05` | 720 | Sitting, bends forward over her legs. |
| `osakaSleepOut06` | `sleepOut06` | 30 | Stays bent forward. |
| `osakaSleepOut07` | `sleepOut07` | 480 | Straightens and stands by the bed. |
| `osakaSleepOut08` | `sleepOut08` | 400 | Stands by the bed, still half asleep. |
| `osakaSleepOut09` | `sleepOut09` | 510 | Stands by the bed and moves her arms. |
| `osakaOsageChiyoOff00` | `osageChiyoOff00` | 500 | Sits down on the edge of the bed, hands in her lap, head bowed. |
| `osakaOsageChiyoOn00` | `osageChiyoOn00` | 800 | Sitting on the bed, then stands up. |

## Door and TV

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaDoorOut00` | `doorOut00` | 300 | Opens the front door and goes out. |
| `osakaDoorIn00` | `doorIn00` | 270 | Comes in through the front door. |
| `osakaTVDown00` | `tvDown00` | 460 | Kneels down in front of the TV. |
| `osakaTVUp00` | `tvUp00` | 480 | Gets up from kneeling. |
| `osakaTVBroken00` | `tvBroken00` | 660 | Stays kneeling as the TV breaks. Carries the breaking sound (`tvBroken`). |
| `osakaTVNew00` | `tvNew00` | 750 | Stands at the TV stand and sets up a new set. |

## Exercise gadgets

Placed at each gadget. A `Handle` clip takes it, a `Release` clip puts it back.

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaBodyBladeHandle01` | `bodyBladeHandle01` | 200 | Takes the Body Blade from behind the mirror stand. |
| `osakaBodyBlade00` | `bodyBlade00` | 360 | Looks down and brings both hands to the grip at her waist, then up to her chest. |
| `osakaBodyBlade01` | `bodyBlade01` | 500 | Holds both hands at her chest and dips her knees once. |
| `osakaBodyBlade02` | `bodyBlade02` | 620 | Holds one hand high, then hops. |
| `osakaBodyBlade03` | `bodyBlade03` | 78 | Walks with one hand held high. |
| `osakaBodyBlade04` | `bodyBlade04` | 610 | Lowers the raised hand and turns to stand. |
| `osakaBodyBladeRelease00` | `bodyBladeRelease00` | 200 | Puts the Body Blade back. |
| `osakaBodyVacHandle00` | `bodyVacHandle00` | 400 | Bends over the mirror stand and takes the Body Vac. |
| `osakaBodyVac00` | `bodyVac00` | 300 | Sits down on the bed with it. |
| `osakaBodyVac01` | `bodyVac01` | 780 | Sitting, runs it over her body. |
| `osakaBodyVac02` | `bodyVac02` | 900 | Sitting, keeps using it and finishes. |
| `osakaBodyVacRelease00` | `bodyVacRelease00` | 250 | Bends and puts it back. |
| `osakaBeltVibratorOn00` | `bodyVibratorOn00` | 1006 | Steps onto the belt machine by the desk and puts the belt around her. |
| `osakaBeltVibrator00` | `bodyVibrator00` | 40 | Stands in the belt, loop. |
| `osakaBeltVibrator01` | `bodyVibrator01` | 40 | Stands in the belt, loop. |
| `osakaBeltVibratorOff00` | `bodyVibratorOff00` | 950 | Takes the belt off and steps down. |
| `osakaPunchingBag03` | `punchingBag03` | 780 | Hugs the punching bag and hangs on to it. |
| `osakaPunchingBag04` | `punchingBag04` | 860 | Reaches out and pushes the bag with one hand. |
| `osakaPunchingBag05` | `punchingBag05` | 10 | Stands at the bag. |
| `osakaSegwayOn00` | `segwayOn00` | 330 | Steps up onto the Segway. |
| `osakaSegwayOn01` | `segwayOn01` | 30 | Stands beside the Segway and takes hold of it, to carry it. |
| `osakaSegway00` | `segway00` | 10 | Stands on it with her hands on the handlebar. |
| `osakaSegway01` | `segway01` | 10 | Rides forward, hands out. |
| `osakaSegway02` | `segway02` | 10 | Rides, hands in front. |
| `osakaSegway03` | `segway03` | 10 | Rides with one arm stretched out. |
| `osakaSegway05` | `segway05` | 10 | Walks with the Segway in her arms. |
| `osakaSegway04` | `segway04` | 810 | Spins around on it, waving one arm high. |
| `osakaSegway06` | `segway06` | 800 | Holds the Segway up in her arms and turns about with it, her face straining. |
| `osakaSegwayOff02` | `segwayOff02` | 360 | Steps down off the Segway. |
| `osakaSegwayOff03` | `segwayOff03` | 30 | Lets go of the Segway. |

## Other things she owns

| Clip | Action | Frames | What it shows |
|---|---|---|---|
| `osakaDomohornWinkleHandle00` | `domohornHandle00` | 190 | Bends over the mirror stand and takes the face cream. |
| `osakaDomohornWinkleRelease00` | `domohornRelease00` | 220 | Bends and puts the cream back. |
| `osakaLightSaberHandle00` | `lightSaberHandle00` | 360 | Reaches to take the light saber. |
| `osakaLightSaber00` | `lightSaber00` | 250 | Brings both hands together in front, gripping it. |
| `osakaLightSaber01` | `lightSaber01` | 45 | Holds the grip. |
| `osakaLightSaber02` | `lightSaber02` | 250 | Eyes shut, lifts one knee and swings it down. |
| `osakaLightSaberRelease00` | `lightSaberRelease00` | 540 | Puts the light saber back. |
| `osakaCongaOn00` | `congaOn00` | 920 | Drags the conga from beside the bed out into the room. |
| `osakaConga00` | `conga00` | 140 | Sets her hands on the drum. |
| `osakaConga01` | `conga01` | 63 | Drums. |
| `osakaConga02` | `conga02` | 49 | Drums. |
| `osakaConga03` | `conga03` | 140 | Drums. |
| `osakaConga05` | `conga05` | 74 | Drums. |
| `osakaConga06` | `conga06` | 120 | Drums. |
| `osakaCongaOff00` | `congaOff00` | 920 | Drags the conga back beside the bed. |
| `osakaSenpukiOn00` | `senpukiOn00` | 1200 | Crouches, switches the fan on and sits down in front of it. |
| `osakaSenpuki00` | `senpuki00` | 900 | Sits in front of the fan with her eyes closed. |
| `osakaSenpuki01` | `senpuki01` | 900 | Puts her face close to the fan, eyes squeezed shut. |
| `osakaSenpukiOff00` | `senpukiOff00` | 1100 | Switches the fan off and stands up. |
| `osakaReizoukoOn00` | `reizoukoOn00` | 360 | Crouches and opens the mini fridge. |
| `osakaReizoukoOn01` | `reizoukoOn01` | 180 | Shuts the fridge and stands. |
| `osakaTeleporterHandle00` | `teleporterHandle00` | 240 | Takes the teleporter from the chest of drawers. |
| `osakaTeleporter00` | `teleporter00` | 320 | Stands with a hand by her face, the teleporter in use. |
| `osakaTeleporter01` | `teleporter01` | 1300 | Vanishes, shows up outside the window looking in, and comes back. |
| `osakaTeleporter02` | `teleporter02` | 320 | Teleports out of the room. |
| `osakaTeleporterRelease00` | `teleporterRelease00` | 240 | Puts the teleporter back. |
| `osakaHouchouHandle00` | `houchouHandle00` | 300 | Plays in the kitchen behind the far wall, out of sight: takes the kitchen knife. |
| `osakaHouchouRelease00` | `houchouRelease00` | 300 | Out of sight in the kitchen: puts the knife back. |
| `osakaOtamaHandle00` | `otamaHandle00` | 300 | Out of sight in the kitchen: takes the ladle. |
| `osakaOtamaRelease00` | `otamaRelease00` | 300 | Out of sight in the kitchen: puts the ladle back. |
| `osakaFlypanBHandle00` | `flypanBHandle00` | 300 | Out of sight in the kitchen: takes the frying pan. |
| `osakaFlypanBRelease00` | `flypanBRelease00` | 300 | Out of sight in the kitchen: puts the frying pan back. |

## One-frame poses

These hold a single pose between two other clips, such as the moment a hand closes on an object. They are one frame long:

`osakaBodyBladeHandleL01`, `osakaBodyBladeHandleP01`, `osakaBodyBladeReleaseP00`, `osakaBodyVacHandleL00`, `osakaBodyVacReleaseP00`, `osakaDomohornWinkleHandleL00`, `osakaDomohornWinkleReleaseP00`, `osakaLightSaberHandleL00`, `osakaLightSaberReleaseP00`, `osakaPunchingBagP03`, `osakaSegwayOffP02`, `osakaSegwayOffP03`, `osakaSegwayOffPP02`, `osakaSegwayOnL00`, `osakaSegwayOnL01`, `osakaSegwayOnLL00`, `osakaSleepOutL07`, `osakaSleepOutL09`, `osakaTeleporterHandleL00`, `osakaTeleporterReleaseP00`.

## Clips that do not move her

| Clip | Frames | What it moves |
|---|---|---|
| `TVAnimateTexture` | 1920 | The scrolling textures of the TV shop screen: the arrows, the bubble and the table |
| `tsu_hanTV` | 1920 | The presenter of the TV shop, while an offer is open |
| `tsu_hanTVEnding` | 180 | The presenter, for the offer of the ending |
| `endRoll` | 8600 | The ending's credits |
| `screenSaver` | 599 | The `sc_logo` nodes of the screen saver logo |

## Faces

A clip picks her face with the [`osaka_face` selector](Animations.md#the-osaka_face-selector), and a script with the
`face` command. Each number is the texture `textures/OSAKA_FACE_<number>`; the
[face texture layout](Room-and-Rig.md#the-face-texture) says how to draw one. To see them on her, with your mods:

```sh
openosaka debug preview --face all --out faces
```

| Face | Shows |
|---|---|
| 1 | Eyes open, mouth open in a smile |
| 2 | Eyes closed, small mouth |
| 3 | Eyes squeezed shut as `> <`, mouth open |
| 4 | Small round eyes and mouth |
| 5 | Eyes open, mouth a flat line |
| 6 | Eyes closed, mouth open in a smile |
| 7 | Heavy half-shut eyes, teeth showing |
| 8 | Eyes closed, mouth wide open |
| 9 | Eyes open, blushing |
| 10 | Eyes open, cat mouth |
| 11 | Scribbled closed eyes, mouth open |
| 12 | `> <` with a shadow over the forehead |
