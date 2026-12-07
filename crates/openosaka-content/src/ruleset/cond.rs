//! The conditions a record, a stage or a replacement may carry: a closed vocabulary over the facts of a pick.
//!
//! The engine evaluates them left to right and stops at the first that decides, so a condition that draws from the
//! generator (`shop_offer`, `draw_below`) draws only when everything before it held, as the original's code does.

use super::{Gate, check_name};
use crate::{ContentError, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Deepest nesting of `all`, `any` and `not`.
pub const MAX_COND_DEPTH: usize = 4;
/// Most conditions one `all` or `any` joins.
pub const MAX_COND_WIDTH: usize = 8;
/// Most named draws a file may use: a pick remembers its draws in an array this size.
pub const MAX_DRAWS: usize = 4;

/// Which receiver the shop picker resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShopOffer {
    /// A receiver that is not the ending.
    Regular,
    /// The receiver that starts the ending.
    Ending,
}

/// One named draw: a normalized draw from the generator, taken the first time a condition of the pick asks for it and
/// reused by the others, compared with a gate.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draw {
    /// The name of the draw: every condition of one pick that names it reads the same draw.
    pub stream: String,
    /// The gate the draw is compared with.
    pub gate: String,
}

/// A condition on the facts of a pick.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cond {
    /// The actor sleeps.
    Sleeping,
    /// The actor wears nightwear.
    InNightwear,
    /// The provider context byte is set.
    ContextFlag,
    /// The actor's offers are suppressed.
    OffersSuppressed,
    /// The pick is an offline one: it makes no draw the original makes only for a live session.
    Offline,
    /// The receiver `chiyoMimi` is an accessory with its second flag set.
    ChiyoMimiWorn,
    /// The hour is in `[from, to)`.
    Hour([i32; 2]),
    /// The hour is at least this.
    HourFrom(i32),
    /// The hour is below this.
    HourBefore(i32),
    /// Hunger is strictly above this.
    HungerAbove(f32),
    /// Hunger is strictly below this.
    HungerBelow(f32),
    /// Sleepiness is strictly above this.
    SleepinessAbove(f32),
    /// Sleepiness is strictly below this.
    SleepinessBelow(f32),
    /// Restlessness is strictly above this.
    RestlessnessAbove(f32),
    /// Restlessness is strictly below this.
    RestlessnessBelow(f32),
    /// The receiver of this key is active.
    Active(String),
    /// The latest selected key is this.
    Latest(String),
    /// The repetition factor of this key is 1 (or not a number): the key was selected just once, or never.
    RepetitionIsOne(String),
    /// The shop picker resolves a receiver of this kind. The picker draws from the generator when it has candidates.
    ShopOffer(ShopOffer),
    /// A named draw is below its gate.
    DrawBelow(Draw),
    /// Every one holds.
    All(Vec<Cond>),
    /// At least one holds.
    Any(Vec<Cond>),
    /// The condition does not hold.
    Not(Box<Cond>),
}

impl Cond {
    /// Checks the condition against the gates and draws of the file; `draws` maps each draw name to its gate.
    pub(super) fn validate(
        &self,
        here: &str,
        gates: &BTreeMap<String, Gate>,
        draws: &mut BTreeMap<String, String>,
        depth: usize,
    ) -> Result<()> {
        let refuse = |what: String| Err(ContentError::Contract(format!("{here}: {what}")));
        if depth > MAX_COND_DEPTH {
            return refuse(format!("conditions nest past {MAX_COND_DEPTH} levels"));
        }
        match self {
            Self::Hour([from, to]) if from >= to => refuse(format!("the hours [{from}, {to}) are an empty range")),
            Self::HungerAbove(bound)
            | Self::HungerBelow(bound)
            | Self::SleepinessAbove(bound)
            | Self::SleepinessBelow(bound)
            | Self::RestlessnessAbove(bound)
            | Self::RestlessnessBelow(bound)
                if !bound.is_finite() =>
            {
                refuse("a need bound is not finite".to_owned())
            }
            Self::Active(key) | Self::Latest(key) | Self::RepetitionIsOne(key) if key.is_empty() => {
                refuse("a condition names an empty key".to_owned())
            }
            Self::DrawBelow(draw) => {
                check_name("draw", &draw.stream)?;
                if !gates.contains_key(&draw.gate) {
                    return refuse(format!(
                        "the draw `{}` names the gate `{}`, which the file lacks",
                        draw.stream, draw.gate
                    ));
                }
                match draws.get(&draw.stream) {
                    Some(gate) if *gate != draw.gate => {
                        refuse(format!("the draw `{}` is compared with `{gate}` and `{}`", draw.stream, draw.gate))
                    }
                    None if draws.len() >= MAX_DRAWS => refuse(format!("a file may name {MAX_DRAWS} draws at most")),
                    _ => {
                        draws.insert(draw.stream.clone(), draw.gate.clone());
                        Ok(())
                    }
                }
            }
            Self::All(conds) | Self::Any(conds) => {
                if conds.is_empty() || conds.len() > MAX_COND_WIDTH {
                    return refuse(format!(
                        "`all` and `any` join from 1 to {MAX_COND_WIDTH} conditions, not {}",
                        conds.len()
                    ));
                }
                conds.iter().try_for_each(|cond| cond.validate(here, gates, draws, depth + 1))
            }
            Self::Not(cond) => cond.validate(here, gates, draws, depth + 1),
            _ => Ok(()),
        }
    }
}
