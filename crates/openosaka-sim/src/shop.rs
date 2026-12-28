//! TV shop offer, presentation timing and dial state.

use crate::tables::{Cues, Tables};
use crate::walk::{capture_root, chain_matrix};
use crate::{
    Money,
    audio_event::AudioEvent,
    controller::{Clip, content_clip_period},
    registry::RegistryError,
    simulation::Items,
};
use openosaka_rules::tables::ShopTuning;

/// `0.2625f` (`4e5638`, bytes `66 66 86 3e`): the TV root skew factor of `004259c1`.
const TV_SKEW: f32 = 0.2625;
/// `00424590` extracts successive wheel quotients (`4e4368` = 0.1f).
const DIAL_TENTH: f32 = 0.1;
/// Root units per client pixel: the original stores one 100-unit step per pixel.
const PIXEL_TO_UNIT: f32 = 100.0;
/// [`PIXEL_TO_UNIT`] for the integer edges of the click region.
const UNITS_PER_PIXEL: i64 = 100;
/// Half of the 640x480 reference client viewport (320x240); the TV open root is placed around it.
const REFERENCE_CENTER_X: f32 = 320.0;
const REFERENCE_CENTER_Y: f32 = 240.0;
/// Pixel inset added to each half-viewport size in `open_root`, as found in the original placement code.
const OPEN_ROOT_INSET: f32 = 68.0;
/// Root-unit offset added after the Y placement in `open_root`.
const OPEN_ROOT_Y_OFFSET: f32 = 50.0;
/// Open TV roots of the square `Window&Clip` canvases, in root units before `OPEN_ROOT_Y_OFFSET`: they keep the whole TV
/// and the money box inside the speech-bubble mask, whose corners are cut away. Every entry is a whole number of pixels.
/// Source: the table `4e55e8`, read by `004259a6..004259b4` at the `WindowConfig` index when `0045a550` (`WindowMode` 0)
/// is true.
const CLIP_ROOTS: [(u32, [i16; 2]); 3] = [(640, [15_000, 0]), (800, [2_400, -1_200]), (1200, [0, 5_000])];
/// Size of the TV's click region in client pixels: the source bounds `-32000 <= X < 0`, `0 <= Y < 24000` in root units at
/// 100 units per pixel.
const REGION_WIDTH: i64 = 320;
const REGION_HEIGHT: i64 = 240;
/// Region edges are kept as integers in this many steps per pixel: `0.2625 * w / 2` pixels, the skew of `open_root`, is
/// `21 * w / 160`.
const EDGE_STEPS: i64 = 160;
/// The skew of `open_root` per unit of width, in steps (`TV_SKEW = 21/80`, halved).
const SKEW_STEPS_PER_PIXEL: i64 = 21;
/// `OPEN_ROOT_INSET` and `OPEN_ROOT_Y_OFFSET` (50 root units, half a pixel) in steps.
const INSET_STEPS: i64 = 68 * EDGE_STEPS;
const HALF_PIXEL_STEPS: i64 = EDGE_STEPS / 2;
/// Each dial wheel shows one decimal digit, so its position wraps every ten units.
const DIAL_WHEEL_PERIOD: f32 = 10.0;

/// Local TRS of the TV element chain stored at the TV clip object's construction (`00403040` copies
/// `00402c10` into object `+18`): identity rotation and `TVwaku`'s HGM local translation
/// `(-16000, 11919.09375, 10000)` (live words `c67a0000 463a3c60 461c4000` at `+0x48..+0x50`).
const TV_CHAIN_TRANSLATION: [f32; 3] = [-16000.0, 11919.094, 10000.0];
const TV_CHAIN: [[f32; 9]; 1] =
    [[TV_CHAIN_TRANSLATION[0], TV_CHAIN_TRANSLATION[1], TV_CHAIN_TRANSLATION[2], 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

/// The entry of [`CLIP_ROOTS`] for a `Window&Clip` viewport, `None` for the rectangular ones.
fn clip_root((width, height): (u32, u32)) -> Option<[i16; 2]> {
    CLIP_ROOTS.iter().find(|&&(side, _)| (side, side) == (width, height)).map(|&(_, root)| root)
}

/// TV root translation `[S+64]+0x5c` / `+0x74` written by the open routine `004259c1`, in HGM units, for a
/// client viewport: the table entry of a clipped one, else the `0.2625f` skew, one 100-unit step per pixel. Evaluated in
/// f32 per operation, as the original stores it: (1600, -1550) at 640x480 and (-4300, 2350) at 800x600. This is the root
/// of the open frame only; the first shop pass replaces it (`tv_root`).
pub fn open_root(viewport: (u32, u32)) -> [f32; 2] {
    if let Some([x, y]) = clip_root(viewport) {
        return [f32::from(x), f32::from(y) + OPEN_ROOT_Y_OFFSET];
    }
    let half_width = (viewport.0 / 2) as f32;
    let half_height = (viewport.1 / 2) as f32;
    let skew = TV_SKEW * (viewport.0 as f32) / 2.0;
    let x = ((skew - (half_width + OPEN_ROOT_INSET)) + REFERENCE_CENTER_X) * PIXEL_TO_UNIT;
    let y = (((half_height + OPEN_ROOT_INSET) - skew) - REFERENCE_CENTER_Y) * PIXEL_TO_UNIT + OPEN_ROOT_Y_OFFSET;
    [x, y]
}

/// Live TV root node translation at the end of every shop call after the first. Each `00425ad0` call advances the
/// two clip controllers `S+8c` (`tsu_hanTV`/ending clip) then `S+90` (`TVAnimateTexture`). On the first call each
/// controller's clip object runs its setter `004031f0` (non-`continue` path `00403329..004033d5`) on the
/// then-current root, capturing `T = inverse(stored chain) * (chain * L)` with `L` the root element's local
/// matrix, and the clip update `0040371b..0040372a` writes the origin of `T` to the root element
/// (`FSTP [root+0x5c]`) every call, `S+90` last. So the root at the click gate `00425c58` is the capture applied
/// twice. Reuses the bit-exact `walk::capture_root` setter port: (1600, -1550) stays exact at 640x480, 800x600
/// gives x = `0xc5865ffe` and 1280x1024 gives `0xc6abdffc` (`0xc6abdffe` after `S+8c` alone) -- the words the
/// original reads (live scans at 800x600 and 1280x1024).
pub fn tv_root(viewport: (u32, u32)) -> [f32; 2] {
    let [mut x, y] = open_root(viewport);
    let stored = chain_matrix(TV_CHAIN.iter());
    for _controller in 0..2 {
        let instance = [x, y, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        #[expect(clippy::expect_used, reason = "the TV chain matrix is a pure translation and always inverts")]
        let (position, _) = capture_root(&instance, TV_CHAIN.iter(), &stored)
            .expect("the TV chain matrix is a pure translation and always inverts");
        x = position[0];
    }
    [x, y]
}

/// Open and live TV roots of one viewport, derived once (the viewport is fixed for a world) instead of per
/// update/click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShopRoots {
    open: [f32; 2],
    live: [f32; 2],
}

impl ShopRoots {
    /// Roots from the viewport: open and live TV positions.
    pub fn new(viewport: (u32, u32)) -> Self {
        Self { open: open_root(viewport), live: tv_root(viewport) }
    }

    /// Draw root after `updates` completed shop updates: the open writer's value on the open frame
    /// (`updates == 0`), the live root afterwards.
    pub fn tv(&self, updates: u32) -> [f32; 2] {
        if updates == 0 { self.open } else { self.live }
    }

    /// Root word read by the balloon vertex stores `00425b2d`/`00425b42` of the latest shop call. The first call
    /// (`updates == 1`) stores them before the clip setter mutates the root, so it still reads the open writer's
    /// value; every later call reads the live root. (`updates == 0` has no balloon tip.)
    pub fn balloon(&self, updates: u32) -> [f32; 2] {
        if updates <= 1 { self.open } else { self.live }
    }
}

/// One update's shop pointer input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShopInput {
    /// Left-button press position in integer client pixels, when a press began this update.
    pub click: Option<(i32, i32)>,
    /// Client size of the viewport that `click` refers to (the `W+0x18` object's width and height).
    pub viewport: (u32, u32),
}

/// Shop candidate: item key, price and ending flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopCandidate<'a> {
    /// Item key.
    pub key: &'a str,
    /// Price in money units.
    pub price: u32,
    /// `R.vt+0c()` ending receiver; selects `tsu_hanTVEnding` with the `infinit` token.
    pub ending: bool,
}

/// Offer lifecycle. Discriminants are the original diagnostic codes. Source: `00425ad0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ShopStage {
    /// The clip ended without a purchase.
    Expired = -1,
    /// Waiting for a purchase or the end of the clip.
    Offering = 0,
    /// The displayed balance is counting down to the charged balance.
    Paying = 1,
    /// The countdown finished; the offer is timing out.
    Paid = 2,
}

/// Whether the TV shop remains active. Source: `00425ad0` return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopTick {
    /// The shop remains active after the tick.
    Active,
    /// The shop is not active after the tick.
    Closing,
}

/// Renderer-independent state needed to present the TV shop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShopView<'a> {
    /// Whether the shop is open.
    pub open: bool,
    /// Shop state machine value.
    pub state: ShopStage,
    /// Timer in milliseconds.
    pub timer_ms: f32,
    /// Money value shown on the dial.
    pub displayed_money: f32,
    /// Eight display digits (`0` = most significant), sampled before the countdown in this update.
    pub dial_targets: [u8; 8],
    /// Returned rotation positions from the current `(value, rate)` dial-controller updates.
    pub dial_positions: [f32; 8],
    /// Candidate being offered, if any.
    pub candidate: Option<ShopCandidate<'a>>,
    /// Active updates since the shop opened; `0` is the open frame (before the first update).
    pub updates: u32,
    /// Current cap spin angle source (`spin_step` per shop update).
    pub spin: f32,
    /// Current selected TV clip cursor.
    pub tv_clip_time: f32,
    /// `TVAnimateTexture` clip cursor (not lagged).
    pub animate_clip_time: f32,
}

/// One `S+24+8k` dial `(value, rate)` pair.
#[derive(Debug, Clone, Copy, Default)]
struct DialWheel {
    value: f32,
    rate: f32,
}

impl DialWheel {
    /// `004244f0`: stores the digit quotient, while returning the eased position modulo ten.
    fn update(&mut self, shop: &ShopTuning, target: f32, dt: f32) -> f32 {
        let mut position = target;
        if target < self.value {
            self.rate = 0.0;
        } else {
            let phase = self.rate * shop.dial_ease_rate;
            if (0.0..shop.dial_ease_limit).contains(&phase) {
                let cosine = (phase * shop.dial_ease_angle).cos();
                let mut offset = shop.dial_ease_base - phase * shop.dial_ease_curve_rate;
                offset *= cosine;
                offset *= cosine;
                offset *= cosine;
                position -= offset;
                self.rate += dt;
            }
        }
        self.value = target;
        position % DIAL_WHEEL_PERIOD
    }
}

/// TV shopping object `actor+0xb8`, including its update return (AL) and close timer.
#[derive(Debug)]
pub struct Shop<'a> {
    tuning: &'a ShopTuning,
    cues: Cues<'a>,
    normal_period: f32,
    ending_period: f32,
    animate_period: f32,
    clip: Clip,
    animate: Clip,
    open: bool,
    initialized: bool,
    candidate: Option<ShopCandidate<'a>>,
    state: ShopStage,
    timer_ms: f32,
    displayed_money: f32,
    dial_targets: [u8; 8],
    dial_wheels: [DialWheel; 8],
    dial_positions: [f32; 8],
    updates: u32,
    spin: f32,
    /// Audio calls of updates since the owner last took them; not simulation state.
    pub(crate) audio: Vec<AudioEvent<'a>>,
    /// Receiver charged in the current simulation update; presentation output only.
    pub(crate) charged: Option<&'a str>,
}

impl<'a> Shop<'a> {
    /// Loads the clip periods of `S+8c` and `S+90` from `store` (`anims/<group>.glb`).
    pub fn new(store: &openosaka_content::ContentStore, tables: &Tables<'a>) -> Result<Self, RegistryError> {
        let normal_period = content_clip_period(store, &tables.shop.normal_clip)?;
        let ending_period = content_clip_period(store, &tables.shop.ending_clip)?;
        let animate_period = content_clip_period(store, &tables.shop.animate_clip)?;
        Ok(Self::with_periods(tables, normal_period, ending_period, animate_period))
    }

    fn with_periods(tables: &Tables<'a>, normal_period: f32, ending_period: f32, animate_period: f32) -> Self {
        Self {
            tuning: tables.shop,
            cues: tables.cues,
            normal_period,
            ending_period,
            animate_period,
            clip: Clip::new(normal_period),
            animate: Clip::new(animate_period),
            open: false,
            initialized: false,
            candidate: None,
            state: ShopStage::Offering,
            timer_ms: 0.0,
            displayed_money: 0.0,
            dial_targets: [0; 8],
            dial_wheels: [DialWheel { value: 0.0, rate: tables.shop.dial_initial_rate }; 8],
            dial_positions: [0.0; 8],
            updates: 0,
            spin: 0.0,
            audio: Vec::with_capacity(crate::audio_event::AUDIO_EVENTS_HINT),
            charged: None,
        }
    }

    /// Open `004257a0`: copy the wallet to the display and choose the normal or ending TV clip.
    pub fn open(&mut self, key: &'a str, price: u32, ending: bool, balance: u32) {
        self.open = true;
        self.initialized = false;
        self.candidate = Some(ShopCandidate { key, price, ending });
        self.state = ShopStage::Offering;
        self.timer_ms = 0.0;
        self.displayed_money = balance as f32;
        self.dial_targets = dial_targets(self.displayed_money);
        let values = dial_values(self.displayed_money);
        self.dial_wheels = values.map(|value| DialWheel { value, rate: self.tuning.dial_initial_rate });
        self.dial_positions = std::array::from_fn(|index| self.dial_wheels[index].value % DIAL_WHEEL_PERIOD);
        self.updates = 0;
        self.spin = 0.0;
        self.clip = if ending {
            Clip::with_state(self.ending_period.trunc() as i32, 0.0, crate::controller::INFINITE_MULTIPLIER)
        } else {
            Clip::new(self.normal_period)
        };
        self.animate = Clip::new(self.animate_period);
    }

    /// Whether the shop is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Debug: lets a waiting offer run out now: the state a finished TV clip leaves (`-1`) with the close timer
    /// elapsed, so the next update closes the shop through the normal path. A bought offer is left to finish.
    pub fn expire(&mut self) -> bool {
        let waiting = self.open && self.state == ShopStage::Offering;
        if waiting {
            self.state = ShopStage::Expired;
            self.timer_ms = self.tuning.close_after_ms;
        }
        waiting
    }

    /// Advances the TV shop and reports whether it remains active. Source: `00425ad0`.
    pub fn update(&mut self, dt: f32, input: ShopInput, balance: &mut Money, items: &mut Items<'_>) -> ShopTick {
        if !self.open {
            return ShopTick::Closing;
        }

        self.dial_targets = dial_targets(self.displayed_money);
        let values = dial_values(self.displayed_money);
        let tuning = self.tuning;
        self.dial_positions = std::array::from_fn(|index| self.dial_wheels[index].update(tuning, values[index], dt));
        if !self.initialized {
            self.initialized = true;
            self.audio.push(AudioEvent::Cue(self.cues.shop_open));
        }
        let clip_finished = !self.clip.advance(dt.trunc() * crate::original::ANIMATION_DELTA_SCALE);
        self.animate.advance(dt.trunc() * crate::original::ANIMATION_DELTA_SCALE);
        if self.state == ShopStage::Offering && clip_finished {
            self.state = ShopStage::Expired;
        }

        if self.state == ShopStage::Offering && input.click.is_some_and(|click| Self::hit_test(click, input.viewport)) {
            #[expect(
                clippy::expect_used,
                reason = "open implies a candidate: open is set only by Shop::open, which stores Some, and the candidate is cleared only together with open = false"
            )]
            let candidate = self.candidate.expect("open shop has a candidate");
            *balance = balance.wrapping_sub(candidate.price);
            items.activate(candidate.key);
            self.charged = Some(candidate.key);
            self.state = ShopStage::Paying;
            self.audio.push(AudioEvent::Cue(self.cues.shop_pay));
        }

        match self.state {
            ShopStage::Paying => {
                self.displayed_money -= dt * self.tuning.countdown_rate;
                if self.displayed_money < balance.get() as f32 {
                    self.displayed_money = balance.get() as f32;
                    self.state = ShopStage::Paid;
                }
            }
            ShopStage::Expired | ShopStage::Paid => {
                self.timer_ms += dt;
                if self.timer_ms > self.tuning.close_after_ms {
                    self.open = false;
                    self.candidate = None;
                    return ShopTick::Closing;
                }
            }
            ShopStage::Offering => {}
        }
        self.updates += 1;
        self.spin += self.tuning.spin_step;
        ShopTick::Active
    }

    /// `426860` with `004267e0`/`00426820`: whether the client pixel `click` is inside the TV's region at `viewport`: 320x240
    /// pixels where `open_root` puts the TV, exact in integers. The replay of 546 recorded hit calls at 800x600 agrees
    /// everywhere but the pixel on the right edge, which the last bit of the original's reciprocal estimate decided.
    pub fn hit_test(click: (i32, i32), viewport: (u32, u32)) -> bool {
        TvRegion::of(viewport).contains(click)
    }

    /// Client pixel at the centre of the `hit_test` region; the autobuy click.
    pub fn centre_click(viewport: (u32, u32)) -> (i32, i32) {
        TvRegion::of(viewport).centre()
    }

    /// Presentation state snapshot.
    pub fn view(&self) -> ShopView<'a> {
        ShopView {
            open: self.open,
            state: self.state,
            timer_ms: self.timer_ms,
            displayed_money: self.displayed_money,
            dial_targets: self.dial_targets,
            dial_positions: self.dial_positions,
            candidate: self.candidate,
            updates: self.updates,
            spin: self.spin,
            tv_clip_time: self.clip.cursor(),
            animate_clip_time: self.animate.cursor(),
        }
    }
}

/// The click region of the TV in client pixels, exact: `x` in `[left, left + 320)` and `y` in `(top, top + 240]` (the
/// source's Y runs up, so its half-open interval is closed at the bottom). The left edge is the `0.2625 w / 2` skew less the
/// inset of `open_root` (the half viewport cancels, so the height does not matter), or the place [`CLIP_ROOTS`] gives a
/// clipped viewport. The top edge is half a pixel higher (`OPEN_ROOT_Y_OFFSET`). The edges are derived from the viewport in
/// integers, not from the `f32` root: an edge on a pixel boundary (every width that is a multiple of 160) is decided by the
/// same rule on every CPU.
#[derive(Clone, Copy)]
struct TvRegion {
    /// Left edge and top edge, in `EDGE_STEPS` of a pixel.
    left: i64,
    top: i64,
}

impl TvRegion {
    fn of(viewport: (u32, u32)) -> Self {
        let (left, top) = match clip_root(viewport) {
            Some([x, y]) => {
                let pixels = |units: i16| i64::from(units) / UNITS_PER_PIXEL;
                (
                    (i64::from(viewport.0 / 2) + pixels(x) - REGION_WIDTH) * EDGE_STEPS,
                    (i64::from(viewport.1 / 2) - pixels(y) - REGION_HEIGHT) * EDGE_STEPS,
                )
            }
            None => {
                let edge = SKEW_STEPS_PER_PIXEL * i64::from(viewport.0) - INSET_STEPS;
                (edge, edge)
            }
        };
        Self { left, top: top - HALF_PIXEL_STEPS }
    }

    fn contains(self, (x, y): (i32, i32)) -> bool {
        let (x, y) = (i64::from(x) * EDGE_STEPS, i64::from(y) * EDGE_STEPS);
        (self.left..self.left + REGION_WIDTH * EDGE_STEPS).contains(&x)
            && self.top < y
            && y <= self.top + REGION_HEIGHT * EDGE_STEPS
    }

    /// The pixel nearest to the centre of the region (a tie goes away from zero).
    fn centre(self) -> (i32, i32) {
        let pixel = |steps: i64| ((steps.abs() + EDGE_STEPS / 2) / EDGE_STEPS * steps.signum()) as i32;
        (pixel(self.left + REGION_WIDTH * EDGE_STEPS / 2), pixel(self.top + REGION_HEIGHT * EDGE_STEPS / 2))
    }
}

fn dial_targets(money: f32) -> [u8; 8] {
    let value = money.trunc() as u32;
    std::array::from_fn(|index| ((value / DIAL_DIVISORS[index]) % 10) as u8)
}

const DIAL_DIVISORS: [u32; 8] = [10_000_000, 1_000_000, 100_000, 10_000, 1_000, 100, 10, 1];

/// Per-wheel target quotients from `00424590`, in draw order (`k = 0` is the whole amount).
fn dial_values(money: f32) -> [f32; 8] {
    let mut value = money;
    std::array::from_fn(|_| {
        let quotient = value;
        value = (value * DIAL_TENTH).trunc();
        quotient
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_click_hits_for_every_canvas() {
        for viewport in [(640, 480), (800, 600), (1280, 1024), (600, 480), (640, 640), (800, 800), (1200, 1200)] {
            assert!(Shop::hit_test(Shop::centre_click(viewport), viewport), "{viewport:?}");
        }
    }
}
