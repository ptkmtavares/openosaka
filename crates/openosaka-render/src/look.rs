//! What the present pass does to the 3D view besides copying it: the upscale filter, sharpening and colour grading of
//! the settings, in the form the shader's uniform block takes.

use openosaka_config::{
    DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_CONTRAST_PERCENT, DEFAULT_GAMMA_MILLI, DEFAULT_SATURATION_PERCENT,
    DEFAULT_SHARPEN_PERCENT, UpscaleFilter,
};

use crate::pipelines::PresentKind;

/// Size of the shader's `Presentation` block: a `vec4<i32>` content rectangle, six 4-byte scalars and padding to the
/// 16-byte alignment of the block. Keep it in sync with `present.wgsl` and [`present_bytes`].
pub(crate) const PRESENT_BYTES: usize = std::mem::size_of::<[u32; 12]>();

/// The percent of `graphics.sharpen` that maps to full sharpening strength (`1.0`): the setting's highest value.
const SHARPEN_FULL_PERCENT: f32 = 100.0;

/// The filter, sharpening and grading of one presenter's 3D view. The default is neutral: the view is copied or
/// linearly stretched as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PresentLook {
    /// How a scene target of another size is stretched over the content rectangle.
    pub(crate) filter: UpscaleFilter,
    /// `graphics.sharpen` in percent (0 = off).
    pub(crate) sharpen_percent: u8,
    /// `color.brightness` in percent (100 = neutral).
    pub(crate) brightness_percent: u16,
    /// `color.gamma` in thousandths (1000 = neutral).
    pub(crate) gamma_milli: u16,
    /// `color.contrast` in percent (100 = neutral).
    pub(crate) contrast_percent: u16,
    /// `color.saturation` in percent (100 = neutral).
    pub(crate) saturation_percent: u16,
}

impl Default for PresentLook {
    fn default() -> Self {
        Self {
            filter: UpscaleFilter::Linear,
            sharpen_percent: DEFAULT_SHARPEN_PERCENT,
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            gamma_milli: DEFAULT_GAMMA_MILLI,
            contrast_percent: DEFAULT_CONTRAST_PERCENT,
            saturation_percent: DEFAULT_SATURATION_PERCENT,
        }
    }
}

impl PresentLook {
    /// Whether the pass changes the colours of the pixels it reads (sharpening or grading), as opposed to only
    /// choosing how a differently sized scene target is stretched.
    pub(crate) fn processes(&self) -> bool {
        let neutral = Self::default();
        self.sharpen_percent != neutral.sharpen_percent
            || self.brightness_percent != neutral.brightness_percent
            || self.gamma_milli != neutral.gamma_milli
            || self.contrast_percent != neutral.contrast_percent
            || self.saturation_percent != neutral.saturation_percent
    }

    /// Whether the look is the default one: the 3D view is shown as drawn, or linearly stretched.
    pub(crate) fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    /// The present pipeline kind for a scene target that is `resampled` (not the content rectangle's size) or not. The
    /// exact copy and the linear stretch stay in use whenever the look allows them.
    pub(crate) fn kind(&self, resampled: bool) -> PresentKind {
        if self.processes() || (resampled && self.filter != UpscaleFilter::Linear) {
            PresentKind::Process
        } else if resampled {
            PresentKind::Resample
        } else {
            PresentKind::Copy
        }
    }
}

/// The shader's `Presentation` block: the content rectangle `(x, y, width, height)` of the destination, then the
/// brightness gain, the exponent of the gamma, the contrast and saturation gains, the sharpening strength in `0..=1` and
/// the filter code (0 linear, 1 nearest, 2 bicubic).
pub(crate) fn present_bytes(rect: (u32, u32, u32, u32), look: &PresentLook) -> [u8; PRESENT_BYTES] {
    let (x, y, width, height) = rect;
    // No coordinate reaches a signed word's limit: the rectangle fits inside a GPU texture.
    let corner = [x, y, width, height].map(|value| i32::try_from(value).unwrap_or(i32::MAX).to_ne_bytes());
    let gain = |value: u16, neutral: u16| (f32::from(value) / f32::from(neutral)).to_ne_bytes();
    let filter: u32 = match look.filter {
        UpscaleFilter::Linear => 0,
        UpscaleFilter::Nearest => 1,
        UpscaleFilter::Bicubic => 2,
    };
    let scalars = [
        gain(look.brightness_percent, DEFAULT_BRIGHTNESS_PERCENT),
        // The shader raises the colour to this exponent, `1 / gamma`; the setting's range keeps `gamma_milli` above 0.
        (f32::from(DEFAULT_GAMMA_MILLI) / f32::from(look.gamma_milli.max(1))).to_ne_bytes(),
        gain(look.contrast_percent, DEFAULT_CONTRAST_PERCENT),
        gain(look.saturation_percent, DEFAULT_SATURATION_PERCENT),
        (f32::from(look.sharpen_percent) / SHARPEN_FULL_PERCENT).to_ne_bytes(),
        filter.to_ne_bytes(),
    ];
    let mut bytes = [0u8; PRESENT_BYTES];
    for (slot, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(corner.into_iter().chain(scalars)) {
        *slot = word;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_neutral_look_keeps_the_exact_copy_and_the_linear_stretch() {
        let neutral = PresentLook::default();
        assert!(neutral.is_neutral() && !neutral.processes());
        assert_eq!(neutral.kind(false), PresentKind::Copy);
        assert_eq!(neutral.kind(true), PresentKind::Resample);
    }

    fn check(change: fn(&mut PresentLook), processes: bool) {
        let mut look = PresentLook::default();
        change(&mut look);
        assert!(!look.is_neutral());
        assert_eq!(look.processes(), processes);
        // A filter alone changes nothing about a view that is not stretched.
        assert_eq!(look.kind(false) == PresentKind::Process, processes);
        assert_eq!(look.kind(true), PresentKind::Process);
    }

    #[test]
    fn a_look_takes_the_processing_pass_only_for_what_differs_from_neutral() {
        check(|look| look.filter = UpscaleFilter::Nearest, false);
        check(|look| look.filter = UpscaleFilter::Bicubic, false);
        check(|look| look.sharpen_percent = 1, true);
        check(|look| look.brightness_percent = 99, true);
        check(|look| look.gamma_milli = 1001, true);
        check(|look| look.contrast_percent = 101, true);
        check(|look| look.saturation_percent = 0, true);
    }

    #[test]
    fn the_block_packs_the_rectangle_then_the_gains_in_the_shaders_order() {
        let look = PresentLook {
            filter: UpscaleFilter::Bicubic,
            sharpen_percent: 50,
            brightness_percent: 150,
            gamma_milli: 2000,
            contrast_percent: 200,
            saturation_percent: 0,
        };
        let bytes = present_bytes((3, 4, 640, 480), &look);
        let word = |index: usize| {
            let mut word = [0u8; 4];
            word.copy_from_slice(&bytes[index * 4..index * 4 + 4]);
            word
        };
        let rect: Vec<i32> = (0..4).map(|index| i32::from_ne_bytes(word(index))).collect();
        assert_eq!(rect, [3, 4, 640, 480]);
        let gains: Vec<f32> = (4..9).map(|index| f32::from_ne_bytes(word(index))).collect();
        assert_eq!(gains, [1.5, 0.5, 2.0, 0.0, 0.5]);
        assert_eq!(u32::from_ne_bytes(word(9)), 2);
        assert_eq!(&bytes[40..], &[0u8; 8]);
    }

    /// An opaque RGBA image of `width` by `height` texels built by `texel(x, y)`.
    fn image(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let texels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        texels
            .flat_map(|(x, y)| {
                let [r, g, b] = texel(x, y);
                [r, g, b, 255]
            })
            .collect()
    }

    /// The present pass over `source` (`width`, `height`, RGBA texels) into a target of `size`, with `look` and the
    /// pipeline `kind`; the target's RGBA bytes.
    fn present(
        context: &crate::GpuContext,
        source: (u32, u32, &[u8]),
        size: (u32, u32),
        look: &PresentLook,
        kind: PresentKind,
    ) -> Vec<u8> {
        use crate::{
            pipelines::{create_present_group, create_present_pipeline},
            resources::upload_texture,
            stage::present_pass,
            tests::level_readback,
        };
        let (device, queue) = (&context.device, &context.queue);
        let texture =
            openosaka_content::DecodedTexture { width: source.0, height: source.1, mips: vec![source.2.to_vec()] };
        let source = upload_texture(device, queue, &device.limits(), "present source", &texture, false).unwrap();
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("present test target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let rect = (0, 0, size.0, size.1);
        let pipeline = create_present_pipeline(device, wgpu::TextureFormat::Rgba8Unorm, &context.present_layout, kind);
        let group =
            create_present_group(device, &context.present_layout, &context.present_sampler, &source.view, rect, look);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        present_pass(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            &pipeline,
            &group,
            rect,
        );
        queue.submit([encoder.finish()]);
        level_readback(device, queue, &target, 0, size)
    }

    /// The pixel `(x, y)` of a tightly packed RGBA image `width` texels wide.
    fn pixel(image: &[u8], width: u32, (x, y): (u32, u32)) -> [u8; 4] {
        let at = ((y * width + x) * 4) as usize;
        [image[at], image[at + 1], image[at + 2], image[at + 3]]
    }

    /// A source whose texels differ from each other in every channel, between 60 and 199 (away from the clamps).
    fn varied() -> Vec<u8> {
        image(4, 4, |x, y| {
            let i = y * 4 + x;
            [(60 + i * 9 % 140) as u8, (70 + i * 13 % 130) as u8, (80 + i * 7 % 120) as u8]
        })
    }

    #[test]
    fn neutral_and_filter_only_looks_copy_the_source_byte_for_byte() {
        let (context, _presenter) = crate::tests::headless((4, 4));
        let source = varied();
        let nearest = PresentLook { filter: UpscaleFilter::Nearest, ..PresentLook::default() };
        let table = [
            ("neutral", PresentLook::default(), PresentLook::default().kind(false)),
            ("filter only, unstretched", nearest, nearest.kind(false)),
            // The processing shader with every gain neutral is an exact copy too.
            ("neutral through the uber shader", PresentLook::default(), PresentKind::Process),
        ];
        for (name, look, kind) in table {
            let shown = present(&context, (4, 4, &source), (4, 4), &look, kind);
            assert_eq!(shown, source, "{name}");
        }
        assert_eq!(PresentLook::default().kind(false), PresentKind::Copy);
    }

    #[test]
    fn grading_moves_pixels_in_the_expected_direction() {
        /// Every pixel of the graded image, with its source pixel, satisfies `holds`.
        fn check(
            context: &crate::GpuContext,
            name: &str,
            change: fn(&mut PresentLook),
            holds: fn([u8; 4], [u8; 4]) -> bool,
        ) {
            let source = varied();
            let mut look = PresentLook::default();
            change(&mut look);
            assert_eq!(look.kind(false), PresentKind::Process, "{name}");
            let shown = present(context, (4, 4, &source), (4, 4), &look, look.kind(false));
            for (index, (got, from)) in shown.chunks(4).zip(source.chunks(4)).enumerate() {
                let (got, from) = ([got[0], got[1], got[2], got[3]], [from[0], from[1], from[2], from[3]]);
                assert!(holds(got, from), "{name}: pixel {index} {from:?} became {got:?}");
            }
        }
        let (context, _presenter) = crate::tests::headless((4, 4));
        let context = &context;
        check(
            context,
            "brightness 50%",
            |look| look.brightness_percent = 50,
            |got, from| (0..3).all(|c| got[c].abs_diff(from[c] / 2) <= 1) && got[3] == 255,
        );
        check(
            context,
            "contrast 200% pushes away from grey",
            |look| look.contrast_percent = 200,
            |got, from| {
                (0..3).all(|c| match from[c] {
                    ..=115 => got[c] < from[c],
                    141.. => got[c] > from[c],
                    _ => true,
                })
            },
        );
        check(
            context,
            "contrast 0% is a flat grey",
            |look| look.contrast_percent = 0,
            |got, _| got[..3].iter().all(|&c| c.abs_diff(128) <= 1),
        );
        check(
            context,
            "saturation 0% is grey",
            |look| look.saturation_percent = 0,
            |got, _| got[0] == got[1] && got[1] == got[2],
        );
        check(
            context,
            "saturation 200% spreads the channels",
            |look| look.saturation_percent = 200,
            |got, from| {
                let spread = |pixel: [u8; 4]| pixel[..3].iter().max().unwrap() - pixel[..3].iter().min().unwrap();
                spread(got) >= spread(from)
            },
        );
        check(
            context,
            "gamma 2 lightens",
            |look| look.gamma_milli = 2000,
            |got, from| (0..3).all(|c| got[c] > from[c]),
        );
        check(
            context,
            "gamma 0.5 darkens",
            |look| look.gamma_milli = 500,
            |got, from| (0..3).all(|c| got[c] < from[c]),
        );
    }

    #[test]
    fn sharpening_steepens_an_edge_and_leaves_flat_areas_alone() {
        let (context, _presenter) = crate::tests::headless((8, 4));
        let source = image(8, 4, |x, _| if x < 4 { [64; 3] } else { [192; 3] });
        let look = PresentLook { sharpen_percent: 100, ..PresentLook::default() };
        let shown = present(&context, (8, 4, &source), (8, 4), &look, look.kind(false));
        for y in 0..4 {
            let at = |x| pixel(&shown, 8, (x, y))[0];
            assert!(at(3) < 64 && at(4) > 192, "the edge's two sides move apart: {} {}", at(3), at(4));
            assert!(
                [0, 1, 2, 5, 6, 7].iter().all(|&x| at(x).abs_diff(if x < 4 { 64 } else { 192 }) <= 1),
                "flat areas stay"
            );
        }
    }

    #[test]
    fn the_upscale_filters_stretch_a_small_source_their_own_way() {
        let (context, _presenter) = crate::tests::headless((12, 4));
        // Distinct colours: a stretched 4 by 4 image shown at 8 by 8, as `graphics.render_scale` 0.5 does.
        let colours = image(4, 4, |x, y| [(40 + x * 50) as u8, (30 + y * 60) as u8, (200 - x * 20 - y * 30) as u8]);
        let stretch = |look: PresentLook, source: (u32, u32, &[u8]), size: (u32, u32)| {
            present(&context, source, size, &look, look.kind(true))
        };
        let nearest = PresentLook { filter: UpscaleFilter::Nearest, ..PresentLook::default() };
        let linear = PresentLook::default();
        let shown = stretch(nearest, (4, 4, &colours), (8, 8));
        for (x, y) in (0..8).flat_map(|y| (0..8).map(move |x| (x, y))) {
            assert_eq!(
                pixel(&shown, 8, (x, y)),
                pixel(&colours, 4, (x / 2, y / 2)),
                "nearest repeats texel ({x}, {y})"
            );
        }
        let shown = stretch(linear, (4, 4, &colours), (8, 8));
        let source_colours: Vec<[u8; 4]> = colours.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
        let blended = shown.chunks(4).filter(|p| !source_colours.contains(&[p[0], p[1], p[2], p[3]])).count();
        assert!(blended > 0, "linear blends colours that the source does not hold");

        // A dark-to-light step: linear stays between the two levels, Catmull-Rom rings past them on both sides.
        let step = image(6, 2, |x, _| if x < 3 { [64; 3] } else { [192; 3] });
        let range = |look: PresentLook| {
            let shown = stretch(look, (6, 2, &step), (12, 4));
            let reds: Vec<u8> = shown.chunks(4).map(|p| p[0]).collect();
            (*reds.iter().min().unwrap(), *reds.iter().max().unwrap())
        };
        let plain = range(linear);
        assert!(plain.0 >= 63 && plain.1 <= 193, "linear stays between the two levels: {plain:?}");
        let bicubic = range(PresentLook { filter: UpscaleFilter::Bicubic, ..linear });
        assert!(bicubic.0 < 64 && bicubic.1 > 192, "bicubic overshoots the step: {bicubic:?}");
        // Weights sum to one: a flat source stays flat.
        let flat = image(4, 4, |_, _| [90, 140, 200]);
        let shown = stretch(PresentLook { filter: UpscaleFilter::Bicubic, ..linear }, (4, 4, &flat), (8, 8));
        assert!(shown.chunks(4).all(|p| p[0].abs_diff(90) <= 1 && p[1].abs_diff(140) <= 1 && p[2].abs_diff(200) <= 1));
    }

    #[test]
    fn render_options_reach_the_presenter_and_separate_the_interface_when_the_view_is_processed() {
        use crate::presenter::RenderOptions;
        let (_context, mut presenter) = crate::tests::headless((64, 48));
        let state = |presenter: &crate::Presenter| {
            let targets = presenter.targets.as_ref().unwrap();
            (targets.scene_kind(), targets.key.world_only)
        };
        assert_eq!(state(&presenter), (PresentKind::Copy, false));
        let table = [
            ("sharpen", RenderOptions { sharpen_percent: 10, ..RenderOptions::default() }, PresentKind::Process, true),
            ("gamma", RenderOptions { gamma_milli: 2200, ..RenderOptions::default() }, PresentKind::Process, true),
            (
                "contrast",
                RenderOptions { contrast_percent: 120, ..RenderOptions::default() },
                PresentKind::Process,
                true,
            ),
            (
                "saturation",
                RenderOptions { saturation_percent: 0, ..RenderOptions::default() },
                PresentKind::Process,
                true,
            ),
            // A filter alone changes nothing about an unscaled view, but still draws the interface apart.
            (
                "filter",
                RenderOptions { upscale_filter: UpscaleFilter::Nearest, ..RenderOptions::default() },
                PresentKind::Copy,
                true,
            ),
            ("neutral again", RenderOptions::default(), PresentKind::Copy, false),
        ];
        for (name, options, kind, world_only) in table {
            presenter.set_render_options(options).unwrap();
            assert_eq!(state(&presenter), (kind, world_only), "{name}");
        }
    }
}
