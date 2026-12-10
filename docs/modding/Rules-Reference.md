# Rules reference

The types of rules a mod may declare, change and remove, and what a rule function sees. `openosaka debug rules reference` prints this page from the game's own tables, and [Rules](Rules.md) explains how the files work.

## Types

Every rule has a `type` and a `name`. `data:extend` also takes `after` or `before`, the name of a rule of the same type to place the new one next to, and `data:modify` takes `unset`, a list of the fields to remove.

### `gate`

A named probability. A draw is compared with its bound, and a function reads it as `gates.<name>`. The game reads the gate `supplier_guard`, which must exist.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `chance` | number | no | The bound, read as a 32-bit float, from 0 to 1. Give exactly one of `chance` and `chance_f64`. |
| `chance_f64` | number | no | The bound as a double, from 0 to 1, for the comparisons the original makes in double precision. |
| `layer` | `"original"` or `"openosaka"` | yes | Whose draw it is. |
| `source` | string | yes | Where the value comes from, in words. |

### `choice`

A weighted pick made of stages. The game reads the choices `fallback`, `supplier_asleep` and `supplier_awake`, which must exist.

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

A candidate of a stage, scanned in declaration order. A stage has 1 to 32 records, the fixed weights add up to at most 32767, and one record of the original layer has no `when` and a fixed weight.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `stage` | the name of a `choice_stage` | yes | The stage the record belongs to. |
| `key` | the name of a `script` | yes | The script picked, or an empty string for none. |
| `weight` | whole number, or `(f: Facts) -> number` | yes | A whole number from 1 to 32767, or a function of the facts that returns one. |
| `when` | `(f: Facts) -> boolean` | no | The record is a candidate only while this returns true. |
| `layer` | `"original"` or `"openosaka"` | no | The layer the record is played in. The default is `original`. |

### `replace`

A script that takes the place of another while a condition holds. The replacement costs one draw.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `group` | string | yes | The set the replacement belongs to. The game applies the group `second_supplier`. |
| `from` | the name of a `script` | yes | The script that is replaced. |
| `to` | the name of a `script` | yes | The script that takes its place. |
| `when` | `(f: Facts) -> boolean` | no | The replacement applies only while this returns true. |

### `script`

The commands one key queues, and what picking the key does to the actor. The name may have capitals.

| Field | Holds | Required | Meaning |
|---|---|---|---|
| `run` | `(a: Actor) -> ()` | yes | Queues the commands of the script. |
| `effect` | `"eat"`, `"wakeup"`, `"sleep"`, `"roll"`, `"relax"`, `"change"`, `"grooming"`, `"teleporter"`, `"doorbell"`, `"other"` | no | What picking the script does to the actor. The default is `other`. |

### `command`

A command name a script may queue. The name may have capitals.

It has no fields besides `type` and `name`.

## Facts

A condition, a weight and a stage receive the facts `f`.

| Member | Type | Meaning |
|---|---|---|
| `hour` | `number` | The hour of the game day. |
| `hunger` | `number` | The hunger of the actor, which eating resets. |
| `sleepiness` | `number` | The sleepiness of the actor. |
| `restlessness` | `number` | The restlessness of the actor, which waking up resets and grooming lowers. |
| `sleeping` | `boolean` | The actor is asleep. |
| `in_nightwear` | `boolean` | The actor wears nightwear. |
| `context_flag` | `boolean` | The context flag of the session, which the original never sets. |
| `offers_suppressed` | `boolean` | A shop offer was shown since the actor last woke up. |
| `offline` | `boolean` | The pick is made while catching up offline: the original makes some draws only for a live session. |
| `chiyo_mimi_worn` | `boolean` | The accessory `chiyoMimi` is worn. |
| `active` | `(key: string) -> boolean` | Whether the registry entry `key` is active, for example `kotatsu`. |
| `repetition` | `(key: string) -> number` | `1` for a script that has not run since the actor last woke up, `0` for the latest one, and `0.1`, `0.05` or `0.02` for one that ran once, twice or more. |
| `repeated` | `(key: string, factor: number) -> number` | `repetition(key)` times `factor`, truncated. |
| `latest_is` | `(key: string) -> boolean` | Whether the latest script was `key`. |
| `shop_offer` | `() -> string?` | The kind of offer the shop would make, `"regular"` or `"ending"`, or `nil`. It is drawn once per pick. |
| `draw` | `(stream: string) -> number` | A draw from 0 to 1, taken once per pick for each stream name and then reused. A pick uses at most 16 streams. |

## Actor

The `run` function of a script receives the actor `a`.

| Member | Type | Meaning |
|---|---|---|
| `sleeping` | `boolean` | The actor is asleep. |
| `in_nightwear` | `boolean` | The actor wears nightwear. |
| `kotatsu_active` | `boolean` | The kotatsu is active. |
| `layer` | `(name: Layer) -> boolean` | Whether the layer `"original"` or `"openosaka"` is played. |
| `emit` | `(name: string, ...(string | number)) -> ()` | Queues the command `name` with parameters, which are strings or numbers. |
| `cue` | `(name: string) -> ()` | Queues the command `name` without parameters. |
| `walk` | `(x: number, z: number, blend: Blend) -> ()` | Queues a walk to the room position `x`, `z`. `blend` is `"both"`, `"before"`, `"after"` or `"neither"`. |
| `walk_drawn` | `(blend: Blend) -> ()` | Queues a walk to a position drawn from the random stream. |
| `walk_to` | `(object: string, blend: Blend) -> ()` | Queues a walk to the stored origin of the action object `object`. |
| `at_origin` | `(command: string, object: string) -> ()` | Queues `command` with the stored origin of the action object `object` as its `x` and `z`. |
| `draw` | `() -> number` | A draw from 0 to 1 from the random stream. |
| `rand` | `() -> number` | A raw 15-bit draw from the random stream. |
| `rolled` | `(command: string, modulus: number, offset: number) -> ()` | Queues `command` with a draw modulo `modulus`, plus `offset`, as its parameter. `modulus` is not zero. |
