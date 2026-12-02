//! The wheel's fractions.

use openosaka_input::Notches;

/// 1.2 notches arrive as 0.4 + 0.4 + 0.4: one notch is taken, the 0.2 left over waits. Down is negative.
#[test]
fn a_fraction_of_a_notch_waits_for_the_rest() {
    for (name, steps, taken) in [
        ("three thirds of 0.4", &[0.4, 0.4, 0.4][..], &[0, 0, 1][..]),
        ("a notch at once", &[1.0], &[1]),
        ("two and a half", &[2.5, 0.5], &[2, 1]),
        ("down", &[-1.5, -0.5], &[-1, -1]),
        ("up then down cancel", &[0.6, -0.6], &[0, 0]),
        ("non-finite input is ignored", &[0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.5], &[0, 0, 0, 0, 1]),
    ] {
        let mut notches = Notches::default();
        let got: Vec<i32> = steps.iter().map(|step| notches.push(*step)).collect();
        assert_eq!(got, taken, "{name}");
    }
}

#[test]
fn clearing_forgets_the_fraction() {
    let mut notches = Notches::default();
    notches.push(0.5);
    notches.clear();
    assert_eq!(notches.push(0.5), 0);
}
