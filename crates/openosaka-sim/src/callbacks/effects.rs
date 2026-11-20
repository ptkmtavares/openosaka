use super::{ActorState, Brain, Items, Params, Rng, Token, accessory_bucket, change_clothing};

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

/// `roomOut` (`0044db20`) on the actor's instance element (`[actor+94]+10`): first token `in`
/// (`0050d130`) sets its render gate (`+124`, model `+134`) to 1.0, `out` (`0050d13c`) to 0.0.
/// Any other first token moves the element out of the room: translation X/Y/Z (`+4c/+64/+7c`,
/// model `+5c/+74/+8c`) = (0, -2000, -2000) (`c4fa0000`), then its dirty interface `+130` (cache
/// invalidation only). Empty tokens do nothing.
pub fn room_out(actor: &mut ActorState<'_>, params: &Params) {
    match params.first().map(Token::as_text) {
        None => {}
        Some(Some("in")) => actor.room_flag = Some(1.0),
        Some(Some("out")) => actor.room_flag = Some(0.0),
        Some(_) => actor.instance[..3].copy_from_slice(&[0.0, -2000.0, -2000.0]),
    }
}

/// `changeCloth` (`0044d510`): deactivates the active clothing (presentation only), then chooses
/// the clothing to activate. Returns the worn clothing name.
pub fn change_cloth(items: &Items<'_>, hirahira: bool, params: &Params, rng: &mut Rng) -> &'static str {
    change_clothing(|name| items.active(name), hirahira, params.first().and_then(Token::as_text), rng)
}

/// Normalization literal `[4e44a4]` (`38000100`) applied to each `rand()` (`004ac43b`) draw.
fn normalized(draw: u16) -> f32 {
    f32::from(draw) * crate::original::RNG_SCALE
}

/// `0044ca50`: every receiver with `vt+04` and `vt+18` true, in map order, gets `vt+28` (unwear).
fn unwear_active(items: &mut Items<'_>) {
    for (candidate, worn) in items.candidates.iter().zip(items.worn.iter_mut()) {
        if candidate.is_accessory && candidate.owned {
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
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
pub fn change_acce(items: &mut Items<'_>, params: &Params, rng: &mut Rng) {
    unwear_active(items);
    if params.first().and_then(Token::as_text) != Some("select") {
        if normalized(rng.next_u15()) < 0.1 && items.active("chiyoMimi") {
            items.set_worn("chiyoMimi", true);
        }
        return;
    }
    // The buckets are read off the candidates (`worn` is the only state the wearing changes, so the members of a bucket
    // are the same before and after it) instead of being kept: how many each holds, then the members themselves.
    let mut counts = [0_usize; 5];
    for candidate in items.candidates.iter().filter(|candidate| candidate.is_accessory && candidate.owned) {
        #[expect(clippy::expect_used, reason = "every 004e5440 receiver has a +38 bucket")]
        let bucket = accessory_bucket(candidate.key).expect("every 004e5440 receiver has a +38 bucket");
        counts[bucket] += 1;
    }
    let total = counts.iter().sum::<usize>() as f32;
    let mut enabled = [true; 4];
    let set_chance = counts[4] as f32 / total;
    for position in 0..items.candidates.len() {
        let candidate = items.candidates[position];
        if !(candidate.is_accessory && candidate.owned) || accessory_bucket(candidate.key) != Some(4) {
            continue;
        }
        let key = candidate.key;
        let (partners, disabled): (&[&str], &[usize]) = match key {
            "haibane" => (&["haibaneRing"], &[0]),
            "etonaOsage" => (&["etonaWing", "etonaKubiwa", "etonaBraceletR", "etonaBraceletL"], &[0, 1, 3]),
            _ => continue,
        };
        if !(normalized(rng.next_u15()) < set_chance) || !partners.iter().all(|partner| items.active(partner)) {
            continue;
        }
        items.set_worn(key, true);
        partners.iter().for_each(|partner| items.set_worn(partner, true));
        disabled.iter().for_each(|&bucket| enabled[bucket] = false);
    }
    for (bucket, &count) in counts[..4].iter().enumerate() {
        let chance = count as f32 / total * 1.5;
        if enabled[bucket] && count != 0 && normalized(rng.next_u15()) < chance {
            let pick = usize::from(rng.next_u15()) % count;
            let member = items
                .candidates
                .iter()
                .filter(|candidate| {
                    candidate.is_accessory && candidate.owned && accessory_bucket(candidate.key) == Some(bucket)
                })
                .map(|candidate| candidate.key)
                .nth(pick);
            if let Some(key) = member {
                items.set_worn(key, true);
            }
        }
    }
}
