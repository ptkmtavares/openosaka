//! Callback effects on the actor, items and clothing.

use super::{ActorState, Brain, Items, Params, Rng, Tables, Token, change_clothing};
use openosaka_rules::tables::{ACCESSORY_SETS, SET_BUCKET};
use openosaka_rules::tokens;

/// `japanet` (`0044dda0`): actor byte `+14d` = 1.
pub fn japanet(brain: &mut Brain) {
    brain.shop_shown = true;
}

/// `ending` (`0044ddb0`): actor byte `+14e` = 1.
pub fn ending(brain: &mut Brain) {
    brain.ending_started = true;
}

/// `eaten` (`0044dcb0`): with at least one token, the receiver named by the first token gets
/// `vt+14(0)`, which clears its status. Empty tokens do nothing.
pub fn eaten(items: &mut Items<'_>, params: &Params) {
    if let Some(key) = params.first().and_then(Token::as_text) {
        items.deactivate(key);
    }
}

/// `a.give`: she owns `key`, as after a purchase that costs nothing. One she already owns stays as it is, so that an
/// accessory she wears is not taken off. Returns whether she received it. Not in the original.
pub(crate) fn give(items: &mut Items<'_>, key: &str) -> bool {
    !items.active(key) && items.grant(key)
}

/// `roomOut` (`0044db20`) on the actor's instance element (`[actor+94]+10`): first token `in`
/// (`0050d130`) sets its render gate (`+124`, model `+134`) to 1.0, `out` (`0050d13c`) to 0.0.
/// Any other first token moves the element out of the room: translation X/Y/Z (`+4c/+64/+7c`,
/// model `+5c/+74/+8c`) = (0, -2000, -2000) (`c4fa0000`), then its dirty interface `+130` (cache
/// invalidation only). Empty tokens do nothing.
pub fn room_out(actor: &mut ActorState<'_>, params: &Params) {
    match params.first().map(Token::as_text) {
        None => {}
        Some(Some(tokens::IN)) => actor.room_flag = Some(1.0),
        Some(Some(tokens::OUT)) => actor.room_flag = Some(0.0),
        Some(_) => actor.instance[..3].copy_from_slice(&[0.0, -2000.0, -2000.0]),
    }
}

/// Chooses the clothing activated by `changeCloth`; the caller installs it. Source: `0044d510`.
pub fn change_cloth<'r>(
    tables: &Tables<'r>,
    items: &Items<'_>,
    hirahira: bool,
    params: &Params,
    rng: &mut Rng,
) -> &'r str {
    change_clothing(tables, |name| items.active(name), hirahira, params.first().and_then(Token::as_text), rng)
}

/// `0044ca50`: every receiver with `vt+04` and `vt+18` true, in map order, gets `vt+28` (unwear).
pub(crate) fn unwear_active(items: &mut Items<'_>) {
    for (candidate, worn) in items.candidates.iter().zip(items.worn.iter_mut()) {
        if candidate.is_accessory && candidate.owned {
            *worn = false;
        }
    }
}

/// Whether the two accessories are pieces of one set.
fn same_set(tables: &Tables<'_>, key: &str, other: &str) -> bool {
    tables.accessory_set(key).is_some_and(|set| tables.accessory_set(other) == Some(set))
}

/// Puts `key` on, if she owns it, after taking off what she wears of its bucket that is not of its set.
fn put_on(tables: &Tables<'_>, items: &mut Items<'_>, key: &str) {
    let owned = |candidate: &crate::supplier::RegistryCandidate<'_>| candidate.is_accessory && candidate.owned;
    if !items.candidates.iter().any(|candidate| candidate.key == key && owned(candidate)) {
        return;
    }
    let bucket = tables.accessory_bucket(key);
    for (candidate, worn) in items.candidates.iter().zip(items.worn.iter_mut()) {
        if owned(candidate)
            && candidate.key != key
            && tables.accessory_bucket(candidate.key) == bucket
            && !same_set(tables, key, candidate.key)
        {
            *worn = false;
        }
    }
    items.set_worn(key, true);
}

/// A script's `a.wear`: puts on `key` and the pieces of its set she owns; nothing when she does not own `key`.
pub(crate) fn wear(tables: &Tables<'_>, items: &mut Items<'_>, key: &str) {
    if !items.candidates.iter().any(|candidate| candidate.key == key && candidate.owned) {
        return;
    }
    put_on(tables, items, key);
    for index in 0..items.candidates.len() {
        let piece = items.candidates[index].key;
        if piece != key && same_set(tables, key, piece) {
            put_on(tables, items, piece);
        }
    }
}

/// A script's `a.unwear`: takes off `key` and the pieces of its set.
pub(crate) fn unwear(tables: &Tables<'_>, items: &mut Items<'_>, key: &str) {
    for (candidate, worn) in items.candidates.iter().zip(items.worn.iter_mut()) {
        if candidate.key == key || same_set(tables, key, candidate.key) {
            *worn = false;
        }
    }
}

/// `changeAcce` (`0044cb50`). Every path first unwears the active accessories (`0044ca50`).
///
/// Without a first token `select` (`0050808c`): one draw, and if `r·k < 0.1` (`[4e4368]`) and
/// `chiyoMimi` is active it is worn (`0044d410..0044d4b3`).
///
/// With `select`: active accessories (`vt+04` and `vt+18`) go, in map order, into five buckets by
/// their `+38` byte; `total` counts them. Each bucket-4 entry named `haibane` or `etonaOsage` draws
/// once against `p4 = n4/total`; on success, if all partner receivers are active, the whole set is
/// worn and the listed buckets are disabled (`haibane`+`haibaneRing` disables bucket 0;
/// `etonaOsage`+`etonaWing`/`Kubiwa`/`BraceletR`/`BraceletL` disables buckets 0, 1, 3). Then each
/// enabled bucket 0..3 with entries draws against `(n/total)·1.5` (`[4e5a5c]`); on success a second
/// draw picks entry `rand % n` to wear (`0044d331..0044d3bc`).
pub fn change_acce(tables: &Tables<'_>, items: &mut Items<'_>, params: &Params, rng: &mut Rng) {
    draw_accessories(tables, items, params, rng);
    // A piece of a set a mod declared brings the others, without another draw.
    for index in 0..items.candidates.len() {
        if items.worn[index] {
            let key = items.candidates[index].key;
            if tables.accessory_set(key).is_some() {
                wear(tables, items, key);
            }
        }
    }
}

/// The draws of `changeAcce` and what they wear.
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
fn draw_accessories(tables: &Tables<'_>, items: &mut Items<'_>, params: &Params, rng: &mut Rng) {
    unwear_active(items);
    if params.first().and_then(Token::as_text) != Some(tokens::SELECT) {
        if crate::original::normalized(rng.next_u15()) < 0.1 && items.active("chiyoMimi") {
            items.set_worn("chiyoMimi", true);
        }
        return;
    }
    // The buckets are read off the candidates (`worn` is the only state the wearing changes, so the members of a bucket
    // are the same before and after it) instead of being kept: how many each holds, then the members themselves.
    let mut counts = [0_usize; SET_BUCKET + 1];
    for candidate in items.candidates.iter().filter(|candidate| candidate.is_accessory && candidate.owned) {
        #[expect(clippy::expect_used, reason = "every 004e5440 receiver has a +38 bucket")]
        let bucket = tables.accessory_bucket(candidate.key).expect("every 004e5440 receiver has a +38 bucket");
        counts[bucket] += 1;
    }
    let total = counts.iter().sum::<usize>() as f32;
    let mut enabled = [true; SET_BUCKET];
    let set_chance = counts[SET_BUCKET] as f32 / total;
    for position in 0..items.candidates.len() {
        let candidate = items.candidates[position];
        if !(candidate.is_accessory && candidate.owned) || tables.accessory_bucket(candidate.key) != Some(SET_BUCKET) {
            continue;
        }
        let key = candidate.key;
        let Some(set) = ACCESSORY_SETS.iter().find(|set| set.head == key) else { continue };
        if !(crate::original::normalized(rng.next_u15()) < set_chance)
            || !set.partners.iter().all(|partner| items.active(partner))
        {
            continue;
        }
        items.set_worn(key, true);
        set.partners.iter().for_each(|partner| items.set_worn(partner, true));
        set.disabled_buckets.iter().for_each(|&bucket| enabled[bucket] = false);
    }
    for (bucket, &count) in counts[..SET_BUCKET].iter().enumerate() {
        let chance = count as f32 / total * 1.5;
        if enabled[bucket] && count != 0 && crate::original::normalized(rng.next_u15()) < chance {
            let pick = usize::from(rng.next_u15()) % count;
            let member = items
                .candidates
                .iter()
                .filter(|candidate| {
                    candidate.is_accessory && candidate.owned && tables.accessory_bucket(candidate.key) == Some(bucket)
                })
                .map(|candidate| candidate.key)
                .nth(pick);
            if let Some(key) = member {
                items.set_worn(key, true);
            }
        }
    }
}
