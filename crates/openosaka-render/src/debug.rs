//! What the debug tools reach beyond drawing: shader constants to tune, the room shadows' layout and GPU pass times.

pub use crate::{
    shadow::{
        inspect::{AtlasStats, MapImage, ShadowMap, ShadowStats, ViewStats},
        tune,
    },
    timing::PassTimes,
};
