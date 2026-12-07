---
name: openosaka-game-logic
description: Use when porting or changing simulation, scene or animation logic that mirrors the original game.
---

# Game logic that mirrors the original

OpenOsaka keeps the original's gameplay in its original layer (what the `original` preset plays): economy, actions, shop,
items, endings, the order of random draws, the order of tables. The code that carries it must still read like the game.
The decompiler's output is evidence, not a style.

## Approval first

Any change of what a player or a save would notice in the original layer needs evidence from the original and the
maintainer's explicit approval before the edit: random draws (count or order), money, timing, table order, which action
fires when. Changes to the OpenOsaka layer (hidden content, modern pacing, mod behavior) go by normal review, but never
alter what the `original` preset plays. Renaming, retyping and restructuring that keep every number are not gameplay
changes; prove it with the equivalence guard below.

## Rules

1. **A state with named values is an `enum`; "none" is `Option`.** No integer with sentinels.

   ```rust
   // before: `state: i32` where 0 offering, 1 paying, 2 paid and -1 expired are only in the reader's head
   if self.state != 0 { .. }
   // after
   pub enum ShopStage { Offering, Paying, Paid, Expired }
   if !matches!(self.stage, ShopStage::Offering | ShopStage::Paying) { .. }
   ```

2. **Name a field by the role our code demonstrates.** Find who writes it and who reads it, name that, and end its `///`
   with where it came from. When no role is demonstrated, keep the source name and say so; never invent a role.

   ```rust
   // before
   pub f54: f32,
   // after
   /// How hungry the actor is: the actor eats when it is above 60 and eating resets it to zero. Source: actor float +54.
   pub hunger: f32,
   // no demonstrated role
   /// Role unknown. Source: virtual +2c.
   pub v2c: bool,
   ```

   A name suggested by an AI or a decompiler is not evidence. Classify claims about the original as CONFIRMED, LIKELY,
   HYPOTHESIS or UNKNOWN and cite what you observed.

3. **String keys known at build time become an enum resolved once**, at registry or script build, not matched on `&str`
   in every update. The arms keep their effects bit for bit.

   ```rust
   // before: Brain::selected(&str) matched "kotatsu" | "papaMakura" | "otama" in every call
   // after: Selection::Relax, resolved when the script table is built
   ```

4. **Constants are decimals.** `0.2`, not `f32::from_bits(0x3e4c_cccd)`; check the replacement with a throwaway program
   asserting `literal.to_bits() == bits`. A value shared by modules is defined once (`openosaka_sim::original`).
5. **Arithmetic the original does in 32 bits stays in 32 bits** and is named: the linear congruential `Rng`, `Money`
   with its wrap-around, the binary32 scales. Widening them changes trajectories and totals.
6. **Floating-point order is behavior.** `a + b + c` is not `a + (b + c)`; when splitting a long function into phases,
   keep every operation and its order. If a trace differs after a split, restore the original order.
7. **Evidence is one trailing `Source:` sentence** in the item's `///` (Ghidra address or capture name), never prose
   inside the body. Delete history.

## Equivalence guard

For a structural change (rename, retype, move, split) record before and after with the release binary and compare:

```sh
for seed in 1 7 42; do
  openosaka debug trace --seed $seed --updates 20000 --with physics,events --out trace-$seed.jsonl
  openosaka debug capture --seed $seed --at 600,6000,18000 --out capture-$seed
done
openosaka debug bench --repeat 5 --frame --render --json > bench.json
openosaka debug compare before/trace-1.jsonl after/trace-1.jsonl
openosaka debug compare --tolerance 0 before/capture-1 after/capture-1
```

Pass `--content <dir>` with the imported content. The wall-clock fields (`mean_microseconds`) differ between runs:
drop them before comparing traces. Traces and captures must be identical; allocation counts per update and per frame
must be unchanged; bench medians within run-to-run noise. Never re-record `before` to make a difference disappear.

## Never

Never execute or modify the original game. Experiments go under `$OPENOSAKA_RUNTIME`. A mod is never evidence about the
original.
