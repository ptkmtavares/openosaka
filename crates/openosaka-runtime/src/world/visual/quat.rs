//! Unit-quaternion math of the inertialization: the product, the rotation vector and the conversions to and from the
//! Euler triples of a transform.

use std::f64::consts::{PI, TAU};

use super::{DEGENERATE_ANGLE, GIMBAL_COS};

