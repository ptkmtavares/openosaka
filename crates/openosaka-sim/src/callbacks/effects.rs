use super::*;

/// `japanet` (`0044dda0`): actor byte `+14d` = 1.
pub fn japanet(brain: &mut Brain) {
    brain.byte_14d = true;
}

/// `ending` (`0044ddb0`): actor byte `+14e` = 1.
pub fn ending(brain: &mut Brain) {
    brain.byte_14e = true;
}

/// `eaten` (`0044dcb0`): with at least one token, the receiver named by the first token gets
/// `vt+14(0)`, which clears its status. Empty tokens do nothing.
pub fn eaten(items: &mut Items<'_>, tokens: &[String]) {
    if let Some(key) = tokens.first() {
        items.deactivate(key);
    }
}

/// `roomOut` (`0044db20`) on the actor's instance element (`[actor+94]+10`): first token `in`
/// (`0050d130`) sets its render gate (`+124`, model `+134`) to 1.0, `out` (`0050d13c`) to 0.0.
/// Any other first token moves the element out of the room: translation X/Y/Z (`+4c/+64/+7c`,
/// model `+5c/+74/+8c`) = (0, -2000, -2000) (`c4fa0000`), then its dirty interface `+130` (cache
/// invalidation only). Empty tokens do nothing.
pub fn room_out(actor: &mut ActorState<'_>, tokens: &[String]) {
    match tokens.first().map(String::as_str) {
        None => {}
        Some("in") => actor.room_flag = Some(1.0),
        Some("out") => actor.room_flag = Some(0.0),
        Some(_) => actor.instance[..3].copy_from_slice(&[0.0, -2000.0, -2000.0]),
    }
}

/// `changeCloth` (`0044d510`): deactivates the active clothing (presentation only), then chooses
/// the clothing to activate. Returns the worn clothing name.
pub fn change_cloth(items: &Items<'_>, hirahira: bool, tokens: &[String], rng: &mut Rng) -> &'static str {
    change_clothing(|name| items.active(name), hirahira, tokens.first().map(String::as_str), rng)
}

/// Normalization literal `[4e44a4]` (`38000100`) applied to each `rand()` (`004ac43b`) draw.
fn normalized(draw: u16) -> f32 {
    f32::from(draw) * f32::from_bits(0x3800_0100)
}

/// `0044ca50`: every receiver with `vt+04` and `vt+18` true, in map order, gets `vt+28` (unwear).
fn unwear_active(items: &mut Items<'_>) {
    for (candidate, worn) in items.candidates.iter().zip(items.worn.iter_mut()) {
        if candidate.v04 && candidate.v18 {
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
pub fn change_acce(items: &mut Items<'_>, tokens: &[String], rng: &mut Rng) {
    unwear_active(items);
    if tokens.first().map(String::as_str) != Some("select") {
        if normalized(rng.next_u15()) < f32::from_bits(0x3dcc_cccd) && items.active("chiyoMimi") {
            items.set_worn("chiyoMimi", true);
        }
        return;
    }
    let mut buckets: [Vec<&str>; 5] = Default::default();
    for candidate in items.candidates.iter().filter(|candidate| candidate.v04 && candidate.v18) {
        #[expect(clippy::expect_used, reason = "every 004e5440 receiver has a +38 bucket")]
        let bucket = accessory_bucket(candidate.key).expect("every 004e5440 receiver has a +38 bucket");
        buckets[bucket].push(candidate.key);
    }
    let total = buckets.iter().map(Vec::len).sum::<usize>() as f32;
    let mut enabled = [true; 4];
    let set_chance = buckets[4].len() as f32 / total;
    for &key in &buckets[4] {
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
    for (bucket, members) in buckets[..4].iter().enumerate() {
        let chance = members.len() as f32 / total * f32::from_bits(0x3fc0_0000);
        if enabled[bucket] && !members.is_empty() && normalized(rng.next_u15()) < chance {
            let pick = usize::from(rng.next_u15()) % members.len();
            items.set_worn(members[pick], true);
        }
    }
}
