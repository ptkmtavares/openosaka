//! The air the modern hair feels. The stream of the electric fan is a cone that opens from the blade along its axis and
//! thins out with the distance, so only what stands in front of the fan feels it; the fan sweeps its head, so the stream
//! sweeps across the room and the hair sways in it when it passes. A mod's wind is such a cone from a point of the room,
//! or a draught that blows everywhere.
use openosaka_core::math::{self, Vec3};

/// Cosine of the half-angle inside which the stream blows at full strength (20 degrees). A modern-only presentation value:
/// the original has no wind.
const CORE_COS: f32 = 0.939_692_6;
/// Cosine of the half-angle where the stream has faded out (55 degrees), so the edge of the cone is soft. A modern-only
/// presentation value.
const EDGE_COS: f32 = 0.573_576_4;
/// Share of the air that leaves the guard along the line from the blade to the point instead of along the axis: a fan
/// blows slightly outward, not in a straight beam. A modern-only presentation value.
const SPREAD: f32 = 0.3;
/// Share of the reach up to which the stream keeps its strength; it fades out smoothly from there to the reach. A
/// modern-only presentation value.
const NEAR_SHARE: f32 = 0.5;

/// The air of one source in one update.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wind {
    /// Where the stream starts, in the world of the hair; `None` blows the same everywhere.
    pub(crate) origin: Option<Vec3>,
    /// Unit direction the air flows along (zero when the fan has no axis).
    pub(crate) axis: Vec3,
    /// How strong it is, 0 to 1: for the fan, how fast the blade turns.
    pub(crate) strength: f32,
}

impl Wind {
    /// No air.
    pub(crate) const CALM: Self = Self { origin: None, axis: [0.0; 3], strength: 0.0 };

    /// Whether no air blows anywhere.
    pub(crate) fn is_calm(&self) -> bool {
        self.strength == 0.0
    }

    /// The air at `at`: its length is the strength (0 to 1) the stream has there, zero behind its origin, outside the
    /// cone and beyond `reach` (world units). A source with no origin is as strong everywhere.
    pub(crate) fn at(&self, at: Vec3, reach: f32) -> Vec3 {
        let Some(origin) = self.origin else { return math::scale(self.axis, self.strength) };
        let offset = math::sub(at, origin);
        let along = math::dot(offset, self.axis);
        if along <= 0.0 {
            return [0.0; 3];
        }
        let distance = math::length(offset);
        let cone = smoothstep(EDGE_COS, CORE_COS, along / distance);
        let fade = 1.0 - smoothstep(NEAR_SHARE, 1.0, distance / reach);
        let outward = math::scale(offset, SPREAD / distance);
        math::scale(math::add(math::scale(self.axis, 1.0 - SPREAD), outward), self.strength * cone * fade)
    }
}

/// 0 at `from` or below, 1 at `to` or above and smooth between (`from < to`).
fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACH: f32 = 100.0;

    fn fan() -> Wind {
        Wind { origin: Some([0.0; 3]), axis: [1.0, 0.0, 0.0], strength: 0.8 }
    }

    /// The point `distance` away from the fan, `degrees` off its axis.
    fn off_axis(distance: f32, degrees: f32) -> Vec3 {
        let angle = degrees.to_radians();
        [distance * angle.cos(), distance * angle.sin(), 0.0]
    }

    fn strength(wind: &Wind, at: Vec3) -> f32 {
        math::length(wind.at(at, REACH))
    }

    #[test]
    fn the_stream_blows_along_the_axis_at_full_strength_in_front_of_the_fan() {
        let air = fan().at([20.0, 0.0, 0.0], REACH);
        assert!(math::length(math::sub(air, [0.8, 0.0, 0.0])) < 1e-5, "{air:?}");
        assert!((strength(&fan(), off_axis(20.0, 19.0)) - 0.8).abs() < 0.05);
    }

    #[test]
    fn nothing_behind_beside_or_beyond_the_stream_feels_it() {
        let wind = fan();
        for (name, at) in [
            ("behind", [-20.0, 0.0, 0.0]),
            ("beside", [0.0, 20.0, 0.0]),
            ("outside the cone", off_axis(20.0, 56.0)),
            ("beyond the reach", [REACH, 0.0, 0.0]),
            ("at the blade", [0.0; 3]),
        ] {
            assert_eq!(strength(&wind, at), 0.0, "{name}");
        }
    }

    #[test]
    fn the_stream_fades_toward_its_edge_and_with_the_distance() {
        let wind = fan();
        let (core, rim, edge) = (
            strength(&wind, off_axis(20.0, 25.0)),
            strength(&wind, off_axis(20.0, 40.0)),
            strength(&wind, off_axis(20.0, 54.0)),
        );
        assert!(core > rim && rim > edge && edge > 0.0, "{core} {rim} {edge}");
        let (near, middle, far) =
            (strength(&wind, [20.0, 0.0, 0.0]), strength(&wind, [75.0, 0.0, 0.0]), strength(&wind, [95.0, 0.0, 0.0]));
        assert!(near > middle && middle > far && far > 0.0, "{near} {middle} {far}");
    }

    #[test]
    fn the_air_spreads_a_little_away_from_the_axis() {
        let air = fan().at(off_axis(20.0, 30.0), REACH);
        assert!(air[1] > 0.0 && air[0] > 0.0, "{air:?}");
        assert!(fan().at(off_axis(20.0, 0.0), REACH)[1].abs() < 1e-6);
    }

    #[test]
    fn a_fan_without_an_axis_or_strength_blows_nowhere() {
        assert!(Wind::CALM.is_calm());
        assert_eq!(Wind::CALM.at([20.0, 0.0, 0.0], REACH), [0.0; 3]);
        assert_eq!(Wind { axis: [0.0; 3], ..fan() }.at([20.0, 0.0, 0.0], REACH), [0.0; 3]);
    }
}
