//! Section badge and its click-to-spin toy.
use crate::{
    motion,
    tokens::{self, fixed, toy},
    view::{
        shapes::{self, star_points},
        style::Style,
    },
};
use egui::{Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, vec2};
use std::time::{Duration, Instant};
/// One spark of a click's burst; every value is drawn at random when the click lands.
struct Spark {
    /// Direction of its flight in radians.
    angle: f32,
    /// How far it flies.
    distance: f32,
    /// Its radius before scaling.
    radius: f32,
    /// How long it lives in milliseconds.
    ms: f32,
    /// How far it turns over its life in degrees.
    spin: f32,
}
struct Burst {
    start: Instant,
    sparks: Vec<Spark>,
}
/// The position, tilt, size and opacity of a spark at a share of its life, from the design's keyframes: out
/// fast, hang, then shrink and fade in the last quarter.
struct Flight {
    /// Share of the spark's distance flown.
    travel: f32,
    /// Extra fall in points.
    fall: f32,
    /// Share of the spin turned.
    turn: f32,
    scale: f32,
    alpha: f32,
}
/// Keyframe offsets of a spark's life.
const FLIGHT_AT: [f32; 4] = [0.0, 0.35, 0.75, 1.0];
/// Share of the distance flown at each keyframe.
const FLIGHT_TRAVEL: [f32; 4] = [0.0, 0.8, 0.95, 1.0];
/// Extra fall at each keyframe in points.
const FLIGHT_FALL: [f32; 4] = [0.0, 0.0, 3.0, 8.0];
/// Share of the spin turned at each keyframe.
const FLIGHT_TURN: [f32; 4] = [0.0, 0.6, 0.85, 1.0];
/// Scale at each keyframe.
const FLIGHT_SCALE: [f32; 4] = [0.4, 1.15, 0.95, 0.2];
/// Opacity at each keyframe.
const FLIGHT_ALPHA: [f32; 4] = [1.0, 1.0, 1.0, 0.0];
impl Flight {
    fn at(t: f32) -> Self {
        let segment = if t < FLIGHT_AT[1] {
            0
        } else if t < FLIGHT_AT[2] {
            1
        } else {
            2
        };
        let linear = ((t - FLIGHT_AT[segment]) / (FLIGHT_AT[segment + 1] - FLIGHT_AT[segment])).clamp(0.0, 1.0);
        let u = match segment {
            0 => motion::cubic_bezier(toy::BURST_OUT, linear),
            1 => linear,
            _ => motion::cubic_bezier(toy::BURST_FALL, linear),
        };
        let mix = |values: [f32; 4]| values[segment] + (values[segment + 1] - values[segment]) * u;
        Self {
            travel: mix(FLIGHT_TRAVEL),
            fall: mix(FLIGHT_FALL),
            turn: mix(FLIGHT_TURN),
            scale: mix(FLIGHT_SCALE),
            alpha: mix(FLIGHT_ALPHA),
        }
    }
}
/// A SplitMix64 step: cosmetic randomness that needs no dependency.
fn next_random(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}
/// Persistent badge motion state, kept while the menu is open.
#[derive(Default)]
pub(crate) struct Badge {
    angle: f32,
    velocity: f32,
    spark: f32,
    spark_velocity: f32,
    target: Option<(f32, f32)>,
    last_click: Option<Instant>,
    last_frame: Option<Instant>,
    combo: u32,
    bursts: Vec<Burst>,
    /// State of the burst randomness.
    noise: u64,
    tab_start: Option<Instant>,
    dizzy_start: Option<Instant>,
}
impl Badge {
    /// Whether the badge needs another animation frame.
    pub(crate) fn running(&self) -> bool {
        self.last_frame.is_some() || !self.bursts.is_empty() || self.tab_start.is_some() || self.dizzy_start.is_some()
    }
    /// Registers a badge click at `now`.
    pub(crate) fn click(&mut self, now: Instant, reduced: bool) -> u8 {
        self.combo = if self.last_click.is_some_and(|last| {
            now.saturating_duration_since(last) < Duration::from_millis(u64::from(toy::COMBO_WINDOW_MS))
        }) {
            (self.combo + 1).min(toy::COMBO_MAX)
        } else {
            1
        };
        self.last_click = Some(now);
        if self.combo == toy::COMBO_MAX && !reduced {
            self.dizzy_start = Some(now);
        }
        if reduced {
            self.angle = (self.angle + toy::STEP) % 360.0;
            return self.combo as u8;
        }
        self.target = None;
        self.velocity = (self.velocity.max(0.0) + toy::IMPULSE * (1.0 + toy::COMBO_STEP * (self.combo - 1) as f32))
            .min(toy::MAX_SPEED);
        self.spark_velocity = self.velocity;
        let count = (toy::BURST_BASE + toy::BURST_PER_COMBO * (self.combo - 1)).min(toy::BURST_MAX);
        let lerp = |range: [f32; 2], t: f32| range[0] + (range[1] - range[0]) * t;
        let mut sparks = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut random = || next_random(&mut self.noise);
            sparks.push(Spark {
                angle: i as f32 / count as f32 * std::f32::consts::TAU + random() * 0.8,
                distance: lerp(toy::BURST_DISTANCE, random()),
                radius: lerp(toy::BURST_RADIUS, random()),
                ms: lerp([toy::BURST_MS[0] as f32, toy::BURST_MS[1] as f32], random()),
                spin: (random() - 0.5) * 360.0,
            });
        }
        self.bursts.push(Burst { start: now, sparks });
        self.last_frame = Some(now);
        self.combo as u8
    }
    /// Starts the independent tab-change star, label and delayed spark animations.
    pub(crate) fn tab_changed(&mut self, now: Instant, reduced: bool) {
        self.tab_start = if reduced { None } else { Some(now) };
    }
    /// Advances the spin and critically damped settling spring.
    pub(crate) fn advance(&mut self, now: Instant) {
        if self.tab_start.is_some_and(|start| {
            now.saturating_duration_since(start)
                >= Duration::from_millis(u64::from(tokens::SPARK_ORBIT.ms + tokens::SPARK_DELAYS[1]))
        }) {
            self.tab_start = None;
        }
        if self.dizzy_start.is_some_and(|start| now.saturating_duration_since(start) >= Duration::from_millis(600)) {
            self.dizzy_start = None;
        }
        self.bursts.retain(|burst| {
            now.saturating_duration_since(burst.start) < Duration::from_millis(u64::from(toy::BURST_MS[1]))
        });
        let Some(last) = self.last_frame else { return };
        let dt = now.saturating_duration_since(last).as_secs_f32().min(0.05);
        self.last_frame = Some(now);
        if self.target.is_none() && self.velocity > toy::SETTLE_BELOW {
            self.angle += self.velocity * dt;
            self.spark += self.velocity * dt;
            self.velocity *= (-toy::FRICTION * dt).exp();
            self.spark_velocity = self.velocity;
            return;
        }
        let (a, s) = *self
            .target
            .get_or_insert_with(|| ((self.angle / toy::STEP).ceil() * toy::STEP, (self.spark / 360.0).ceil() * 360.0));
        fn settle(a: &mut f32, v: &mut f32, target: f32, rate: f32, dt: f32) {
            *v += (rate * rate * (target - *a) - 2.0 * rate * *v) * dt;
            *a += *v * dt;
        }
        settle(&mut self.angle, &mut self.velocity, a, toy::SETTLE_RATE, dt);
        settle(&mut self.spark, &mut self.spark_velocity, s, toy::SETTLE_RATE * 0.7, dt);
        if (a - self.angle).abs() < 0.05
            && self.velocity.abs() < 1.0
            && (s - self.spark).abs() < 0.05
            && self.spark_velocity.abs() < 1.0
        {
            self.angle = a % 360.0;
            self.spark = 0.0;
            self.velocity = 0.0;
            self.spark_velocity = 0.0;
            self.target = None;
            self.last_frame = None;
        }
    }
    /// Draws the badge at the panel corner and returns the combo of an accepted star click.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        style: &Style,
        panel: Rect,
        id: Id,
        label: &str,
        enabled: bool,
    ) -> Option<u8> {
        self.run(ui, style, panel, id, label, enabled, None)
    }
    /// Draws the badge again, opaque, with every colour as it looks under `scrim`.
    ///
    /// The badge hangs over the panel's corner, and a scrim that covers the panel leaves the part outside it bright.
    /// Drawn over the scrim, this copy replaces the dimmed part and dims the rest to the same tone.
    pub(crate) fn dimmed(&mut self, ui: &mut Ui, style: &Style, panel: Rect, label: &str, scrim: Color32) {
        self.run(ui, style, panel, Id::NULL, label, false, Some(scrim));
    }
    /// Draws the badge, or its dimmed copy when `scrim` is set, which takes no clicks and throws no sparks.
    #[expect(clippy::too_many_arguments, reason = "the badge's one drawing routine, shared by its two callers")]
    fn run(
        &mut self,
        ui: &mut Ui,
        style: &Style,
        panel: Rect,
        id: Id,
        label: &str,
        enabled: bool,
        scrim: Option<Color32>,
    ) -> Option<u8> {
        let tone = |colour: Color32| scrim.map_or(colour, |scrim| colour.blend(scrim));
        self.advance(style.now);
        let rect = Rect::from_min_size(
            // The badge is positioned against the panel's padding box, inside the rim.
            panel.min + vec2(tokens::BADGE_X + tokens::STROKE_RIM, tokens::BADGE_Y + tokens::STROKE_RIM),
            vec2(tokens::BADGE_SIZE, tokens::BADGE_SIZE),
        );
        let center = rect.min + vec2(41.0, 43.0);
        let elapsed = self.tab_start.map(|start| style.now.saturating_duration_since(start).as_secs_f32() * 1000.0);
        let tab_turn = elapsed.map(|ms| {
            crate::motion::cubic_bezier(tokens::BADGE_TURN.ease, (ms / tokens::BADGE_TURN.ms as f32).clamp(0.0, 1.0))
        });
        let rotation =
            (tokens::BADGE_TILT + self.angle + tab_turn.map_or(0.0, |v| tokens::BADGE_TURN_FROM_DEG * (1.0 - v)))
                .to_radians();
        let response = scrim.is_none().then(|| ui.interact(rect, id, Sense::click()));
        let clicked = if enabled
            && let Some(response) = response
            && response.clicked()
            && response
                .interact_pointer_pos()
                .is_some_and(|p| contains(&star_points(center, tokens::BADGE_STAR_R + 5.0, rotation), p))
        {
            Some(self.click(style.now, style.reduced_motion))
        } else {
            None
        };
        let scale = tab_turn.map_or(1.0, |v| tokens::BADGE_TURN_FROM_SCALE + (1.0 - tokens::BADGE_TURN_FROM_SCALE) * v);
        paint(ui.painter(), center, rotation, scale, style, scrim);
        let label_progress = elapsed.map_or(1.0, |ms| (ms / tokens::BADGE_LABEL.ms as f32).clamp(0.0, 1.0));
        let label_ease = crate::motion::cubic_bezier(tokens::BADGE_LABEL.ease, label_progress);
        let mut label_scale = tokens::BADGE_LABEL_FROM_SCALE + (1.0 - tokens::BADGE_LABEL_FROM_SCALE) * label_ease;
        let mut label_angle = tokens::BADGE_TILT;
        if let Some(start) = self.dizzy_start {
            let t = style.now.saturating_duration_since(start).as_secs_f32() / 0.6;
            let points = [(0.0, 0.0), (0.2, -8.0), (0.45, 8.0), (0.7, -4.0), (1.0, 0.0)];
            for pair in points.windows(2) {
                if t <= pair[1].0 {
                    let k = ((t - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0);
                    label_angle += pair[0].1 + (pair[1].1 - pair[0].1) * k;
                    break;
                }
            }
            label_scale *= 1.0 + 0.08 * (1.0 - ((t - 0.2).abs() / 0.2).min(1.0));
        }
        // The label is set with the face's line height and a little tracking.
        let label_type = tokens::TypeStyle {
            size: tokens::BADGE.size * label_scale,
            tracking: tokens::BADGE_TRACKING,
            ..tokens::BADGE
        };
        let galley = style.galley(ui, label, &label_type, fixed::BADGE_TEXT, f32::INFINITY);
        let pos = center - galley.size() * 0.5;
        let opacity = (label_progress / tokens::BADGE_LABEL_FADE_UNTIL).min(1.0);
        for offset in [vec2(1.6, 1.6), vec2(-1.0, 0.0), vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0)] {
            ui.painter().add(
                egui::epaint::TextShape::new(pos + offset, galley.clone(), tone(fixed::STAR_RIM))
                    .with_override_text_color(tone(fixed::STAR_RIM))
                    .with_angle_and_anchor(label_angle.to_radians(), Align2::CENTER_CENTER)
                    .with_opacity_factor(opacity),
            );
        }
        ui.painter().add(
            egui::epaint::TextShape::new(pos, galley, tone(fixed::BADGE_TEXT))
                .with_override_text_color(tone(fixed::BADGE_TEXT))
                .with_angle_and_anchor(label_angle.to_radians(), Align2::CENTER_CENTER)
                .with_opacity_factor(opacity),
        );
        let fling = 1.0 + toy::FLING * (self.spark_velocity.abs() / toy::MAX_SPEED).min(1.0);
        for (index, (offset, radius)) in [(vec2(26.0, -35.0), 7.0), (vec2(39.0, -24.0), 4.2)].into_iter().enumerate() {
            let progress = elapsed.map_or(1.0, |ms| {
                ((ms - tokens::SPARK_DELAYS[index] as f32) / tokens::SPARK_ORBIT.ms as f32).clamp(0.0, 1.0)
            });
            let eased = crate::motion::cubic_bezier(tokens::SPARK_ORBIT.ease, progress);
            let orbit = (self.spark + tokens::SPARK_ORBIT_FROM_DEG * (1.0 - eased)).to_radians();
            let rotated =
                vec2(offset.x * orbit.cos() - offset.y * orbit.sin(), offset.x * orbit.sin() + offset.y * orbit.cos());
            let scale = tokens::SPARK_FROM_SCALE + (1.0 - tokens::SPARK_FROM_SCALE) * eased;
            let opacity = (progress / 0.35).min(1.0);
            shapes::star(
                ui.painter(),
                center + rotated * fling,
                radius * scale,
                (-tokens::SPARK_SPIN_DEG * (1.0 - eased)).to_radians(),
                tone(fixed::SPARK.gamma_multiply(opacity)),
                Stroke::new(if index == 0 { 1.6 } else { 1.3 }, tone(fixed::STAR_RIM.gamma_multiply(opacity))),
            );
        }
        if scrim.is_some() {
            return None;
        }
        let foreground = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, id.with("bursts")));
        for burst in &self.bursts {
            for (i, spark) in burst.sparks.iter().enumerate() {
                let t = style.now.saturating_duration_since(burst.start).as_secs_f32() * 1000.0 / spark.ms;
                if t >= 1.0 {
                    continue;
                }
                let flight = Flight::at(t);
                let position = center
                    + vec2(spark.angle.cos(), spark.angle.sin()) * (26.0 + spark.distance * flight.travel)
                    + vec2(0.0, flight.fall);
                let radius = spark.radius * flight.scale;
                let tilt = (spark.spin * flight.turn).to_radians();
                let colour = if i % 3 == 2 { fixed::STAR_FILL } else { fixed::SPARK }.gamma_multiply(flight.alpha);
                let stroke = Stroke::new(1.1, fixed::STAR_RIM.gamma_multiply(flight.alpha));
                if i % 3 == 2 {
                    shapes::twinkle(&foreground, position, radius * 1.6, tilt, colour, stroke);
                } else {
                    shapes::star(&foreground, position, radius * 1.3, tilt, colour, stroke);
                }
            }
        }
        clicked
    }
}
/// Tests whether a point lies within a polygon, including concave stars.
pub(crate) fn contains(points: &[Pos2], p: Pos2) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[j];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}
/// Paints the star. Under a `scrim` the colours are dimmed and the shadow, which falls on what the scrim does not
/// cover, stays as it was.
fn paint(painter: &Painter, center: Pos2, rotation: f32, scale: f32, style: &Style, scrim: Option<Color32>) {
    let radius = tokens::BADGE_STAR_R * scale;
    let tone = |colour: Color32| scrim.map_or(colour, |scrim| colour.blend(scrim));
    if scrim.is_none() {
        shapes::star(
            painter,
            center + vec2(tokens::BADGE_SHADOW, tokens::BADGE_SHADOW),
            radius,
            rotation,
            style.palette.shadow,
            Stroke::new(10.0, style.palette.shadow),
        );
    }
    let rim = tone(fixed::STAR_RIM);
    shapes::star(painter, center, radius, rotation, rim, Stroke::new(10.0, rim));
    let keyline = tone(fixed::STAR_KEYLINE);
    shapes::star(painter, center, radius, rotation, keyline, Stroke::new(6.0, keyline));
    shapes::star(painter, center, radius, rotation, tone(fixed::STAR_FILL), Stroke::new(1.2, rim));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spark_follows_the_keyframes_of_the_design() {
        let rest = Flight::at(0.0);
        assert!((rest.scale - 0.4).abs() < 1e-5 && rest.travel.abs() < 1e-5 && (rest.alpha - 1.0).abs() < 1e-5);
        let out = Flight::at(0.35);
        assert!((out.travel - 0.8).abs() < 1e-4 && (out.scale - 1.15).abs() < 1e-4 && (out.turn - 0.6).abs() < 1e-4);
        let hang = Flight::at(0.75);
        assert!((hang.fall - 3.0).abs() < 1e-4 && (hang.alpha - 1.0).abs() < 1e-5);
        let gone = Flight::at(0.999);
        assert!(gone.alpha < 0.01 && (gone.fall - 8.0).abs() < 0.1 && gone.scale < 0.25);
    }

    #[test]
    fn click_combo_caps_and_resets_even_with_reduced_motion() {
        let mut badge = Badge::default();
        let start = Instant::now();
        for i in 0..10 {
            assert_eq!(badge.click(start + Duration::from_millis(i * 10), true), (i + 1).min(8) as u8);
        }
        assert_eq!(badge.click(start + Duration::from_secs(2), true), 1);
    }

    #[test]
    fn every_click_throws_its_own_sparks() {
        let mut badge = Badge::default();
        let start = Instant::now();
        badge.click(start, false);
        badge.click(start + Duration::from_secs(2), false);
        let [first, second] = &badge.bursts[..] else { panic!("two bursts") };
        let angles = |burst: &Burst| burst.sparks.iter().map(|spark| spark.angle).collect::<Vec<_>>();
        assert_ne!(angles(first), angles(second));
        let distances: Vec<f32> = first.sparks.iter().map(|spark| spark.distance).collect();
        assert!(distances.windows(2).any(|pair| pair[0] != pair[1]));
        for spark in first.sparks.iter().chain(&second.sparks) {
            assert!((toy::BURST_DISTANCE[0]..=toy::BURST_DISTANCE[1]).contains(&spark.distance));
            assert!((toy::BURST_RADIUS[0]..=toy::BURST_RADIUS[1]).contains(&spark.radius));
            assert!(spark.ms >= toy::BURST_MS[0] as f32 && spark.ms <= toy::BURST_MS[1] as f32);
            assert!(spark.spin.abs() <= 180.0);
        }
    }
}
