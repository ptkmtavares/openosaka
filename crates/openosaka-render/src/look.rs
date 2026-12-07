//! What the present pass does to the 3D view besides copying it: the upscale filter, post-process anti-aliasing,
//! sharpening and colour grading of the settings, in the form the shader's uniform block takes.

use openosaka_config::{
    DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_CONTRAST_PERCENT, DEFAULT_GAMMA_MILLI, DEFAULT_SATURATION_PERCENT,
    DEFAULT_SHARPEN_PERCENT, MAX_SHARPEN_PERCENT, PostAa, UpscaleFilter,
};

use crate::pipelines::PresentKind;

/// Size of the shader's `Presentation` block: a `vec4<i32>` content rectangle, seven 4-byte scalars and padding to the
/// 16-byte alignment of the block. Keep it in sync with `present.wgsl` and [`present_bytes`].
pub(crate) const PRESENT_BYTES: usize = std::mem::size_of::<[u32; 12]>();

/// How the size of a scene target relates to the content rectangle the present pass shows it in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resampling {
    /// The target is the rectangle's size: its pixels are shown as they are.
    Exact,
    /// The target is smaller than the rectangle on each axis it differs on (`graphics.render_scale` below 1): it is
    /// stretched up with the `graphics.upscale_filter`.
    Enlarged,
    /// The target is larger than the rectangle on some axis (`graphics.render_scale` above 1, a shared scene of a larger
    /// output): it is averaged down with an area filter, whatever the `graphics.upscale_filter` says.
    Reduced,
}

impl Resampling {
    /// How a target of `source` (width, height) is shown in a rectangle of `rect`.
    pub(crate) fn of(source: (u32, u32), rect: (u32, u32)) -> Self {
        if source == rect {
            Self::Exact
        } else if source.0 > rect.0 || source.1 > rect.1 {
            Self::Reduced
        } else {
            Self::Enlarged
        }
    }
}

/// The filter, anti-aliasing, sharpening and grading of one presenter's 3D view. The default is neutral: the view is
/// copied or linearly stretched as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PresentLook {
    /// How a scene target of another size is stretched over the content rectangle.
    pub(crate) filter: UpscaleFilter,
    /// `graphics.post_aa`: the post-process anti-aliasing of the view.
    pub(crate) post_aa: PostAa,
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
            post_aa: PostAa::Off,
            sharpen_percent: DEFAULT_SHARPEN_PERCENT,
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            gamma_milli: DEFAULT_GAMMA_MILLI,
            contrast_percent: DEFAULT_CONTRAST_PERCENT,
            saturation_percent: DEFAULT_SATURATION_PERCENT,
        }
    }
}

impl PresentLook {
    /// Whether the pass changes the colours of the pixels it reads (anti-aliasing, sharpening or grading), as opposed
    /// to only choosing how a differently sized scene target is stretched.
    pub(crate) fn processes(&self) -> bool {
        let neutral = Self::default();
        self.post_aa != neutral.post_aa
            || self.sharpen_percent != neutral.sharpen_percent
            || self.brightness_percent != neutral.brightness_percent
            || self.gamma_milli != neutral.gamma_milli
            || self.contrast_percent != neutral.contrast_percent
            || self.saturation_percent != neutral.saturation_percent
    }

    /// The present pipeline kind for a scene target that relates to the content rectangle as `resampling` says. The
    /// exact copy and the linear stretch stay in use whenever the look allows them; a larger target always takes the
    /// processing shader, which holds the area filter. SMAA runs before the pass and leaves it nothing to do, so a
    /// look that differs from neutral only by SMAA still copies.
    pub(crate) fn kind(&self, resampling: Resampling) -> PresentKind {
        match resampling {
            Resampling::Reduced => PresentKind::Process,
            Resampling::Exact if self.differs_beyond_smaa() => PresentKind::Process,
            Resampling::Exact => PresentKind::Copy,
            Resampling::Enlarged if self.processes() || self.filter != UpscaleFilter::Linear => PresentKind::Process,
            Resampling::Enlarged => PresentKind::Resample,
        }
    }

    /// Whether the look differs from neutral by more than asking for SMAA, which runs before the present pass.
    fn differs_beyond_smaa(&self) -> bool {
        let post_aa = if self.post_aa == PostAa::Smaa { PostAa::Off } else { self.post_aa };
        (Self { post_aa, ..*self }).processes()
    }
}

/// The shader's `Presentation` block: the content rectangle `(x, y, width, height)` of the destination, then the
/// brightness gain, the exponent of the gamma, the contrast and saturation gains, the sharpening strength in `0..=1`,
/// the filter code (0 linear, 1 nearest, 2 bicubic) and the anti-aliasing code the shader runs (0 none, 1 FXAA; SMAA
/// has its own passes before this one, so the block says none).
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
    let post_aa: u32 = match look.post_aa {
        PostAa::Off | PostAa::Smaa => 0,
        PostAa::Fxaa => 1,
    };
    let scalars = [
        gain(look.brightness_percent, DEFAULT_BRIGHTNESS_PERCENT),
        // The shader raises the colour to this exponent, `1 / gamma`; the setting's range keeps `gamma_milli` above 0.
        (f32::from(DEFAULT_GAMMA_MILLI) / f32::from(look.gamma_milli.max(1))).to_ne_bytes(),
        gain(look.contrast_percent, DEFAULT_CONTRAST_PERCENT),
        gain(look.saturation_percent, DEFAULT_SATURATION_PERCENT),
        (f32::from(look.sharpen_percent) / f32::from(MAX_SHARPEN_PERCENT)).to_ne_bytes(),
        filter.to_ne_bytes(),
        post_aa.to_ne_bytes(),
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

    use crate::smaa::{SmaaSource, SmaaTargets};

    #[test]
    fn the_neutral_look_keeps_the_exact_copy_and_the_linear_stretch() {
        let neutral = PresentLook::default();
        assert!(!neutral.processes());
        assert_eq!(neutral.kind(Resampling::Exact), PresentKind::Copy);
        assert_eq!(neutral.kind(Resampling::Enlarged), PresentKind::Resample);
        assert_eq!(neutral.kind(Resampling::Reduced), PresentKind::Process, "the area filter lives in the uber shader");
    }

    fn check(change: fn(&mut PresentLook), processes: bool) {
        let mut look = PresentLook::default();
        change(&mut look);
        assert_ne!(look, PresentLook::default());
        assert_eq!(look.processes(), processes);
        // A filter alone changes nothing about a view that is not stretched.
        assert_eq!(look.kind(Resampling::Exact) == PresentKind::Process, processes);
        assert_eq!(look.kind(Resampling::Enlarged), PresentKind::Process);
        assert_eq!(look.kind(Resampling::Reduced), PresentKind::Process);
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
        check(|look| look.post_aa = PostAa::Fxaa, true);
    }

    #[test]
    fn the_block_packs_the_rectangle_then_the_gains_in_the_shaders_order() {
        let look = PresentLook {
            filter: UpscaleFilter::Bicubic,
            post_aa: PostAa::Fxaa,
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
        assert_eq!(u32::from_ne_bytes(word(10)), 1);
        assert_eq!(&bytes[44..], &[0u8; 4]);
    }

    /// A black and white staircase whose edge runs down and to the right by one pixel every two rows.
    fn staircase(size: u32) -> Vec<u8> {
        image(size, size, |x, y| if x >= size / 4 + y / 2 { [255; 3] } else { [0; 3] })
    }

    /// The columns of row `y` that lie at least `margin` pixels from the staircase's edge.
    fn far_from_the_edge(size: u32, y: u32, margin: u32) -> impl Iterator<Item = u32> {
        let edge = size / 4 + y / 2;
        (0..size).filter(move |&x| x + margin <= edge || x >= edge + margin)
    }

    fn without_post_aa_the_exact_view_is_the_copy_and_fxaa_blends_only_the_edge(context: &mut crate::GpuContext) {
        let source = staircase(32);
        let off = PresentLook::default();
        let fxaa = PresentLook { post_aa: PostAa::Fxaa, ..off };
        assert_eq!(present(context, (32, 32, &source), (32, 32), &off, off.kind(Resampling::Exact)), source);
        assert_eq!(present(context, (32, 32, &source), (32, 32), &off, PresentKind::Process), source, "uber shader");

        let shown = present(context, (32, 32, &source), (32, 32), &fxaa, fxaa.kind(Resampling::Exact));
        assert_eq!(fxaa.kind(Resampling::Exact), PresentKind::Process);
        let mut grey = 0;
        for y in 0..32 {
            for x in 0..32 {
                let [r, g, b, a] = pixel(&shown, 32, (x, y));
                assert!(r == g && g == b && a == 255, "({x}, {y}) stays an opaque grey");
                grey += usize::from(r != 0 && r != 255);
            }
            for x in far_from_the_edge(32, y, 4) {
                assert_eq!(pixel(&shown, 32, (x, y)), pixel(&source, 32, (x, y)), "({x}, {y}) is far from the edge");
            }
        }
        assert!(grey >= 20, "the staircase gains intermediate greys along its length: {grey}");
        // The black side next to the edge lightens, the white side darkens: the stairs round off.
        let at = |x, y| pixel(&shown, 32, (x, y))[0];
        assert!((0..32).any(|y| at(8 + y / 2 - 1, y) > 0), "a black pixel beside the edge lightens");
        assert!((0..32).any(|y| at(8 + y / 2, y) < 255), "a white pixel beside the edge darkens");
    }

    fn fxaa_leaves_flat_areas_and_gentle_gradients_exactly_as_they_are(context: &mut crate::GpuContext) {
        let fxaa = PresentLook { post_aa: PostAa::Fxaa, ..PresentLook::default() };
        let flat = image(16, 8, |_, _| [90, 140, 200]);
        // Three levels per pixel: a luma step of 3/255 between neighbours, far below the edge threshold.
        let ramp = image(16, 8, |x, y| [(80 + x * 3 + y) as u8; 3]);
        for (name, source) in [("flat", flat), ("gradient", ramp)] {
            let shown = present(context, (16, 8, &source), (16, 8), &fxaa, PresentKind::Process);
            assert_eq!(shown, source, "{name}");
        }
    }

    fn fxaa_works_on_an_enlarged_and_on_a_reduced_view(context: &mut crate::GpuContext) {
        let off = PresentLook::default();
        let fxaa = PresentLook { post_aa: PostAa::Fxaa, ..off };
        for (name, resampling, size) in [("enlarged", Resampling::Enlarged, 8), ("reduced", Resampling::Reduced, 32)] {
            let source = staircase(size);
            let mut show =
                |look: &PresentLook| present(context, (size, size, &source), (16, 16), look, look.kind(resampling));
            let (plain, smooth) = (show(&off), show(&fxaa));
            assert_eq!(smooth.len(), 16 * 16 * 4, "{name}");
            assert_ne!(plain, smooth, "{name}: the edge changes");
            assert!(smooth.chunks(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]), "{name}: opaque greys");
            for y in 0..16 {
                // The corners of the view hold no edge and match the plain stretch.
                for x in [0, 1, 14, 15] {
                    assert_eq!(pixel(&smooth, 16, (x, y)), pixel(&plain, 16, (x, y)), "{name}: ({x}, {y})");
                }
            }
        }
    }

    /// FXAA runs first: sharpening moves pixels only around the edge, grading is applied to the anti-aliased pixels,
    /// and the upscale filters leave the corners and the borders of the view as the plain stretch has them.
    fn fxaa_composes_with_sharpening_grading_and_the_upscale_filters(context: &mut crate::GpuContext) {
        let source = image(32, 32, |x, y| if x >= 8 + y / 2 { [192; 3] } else { [64; 3] });
        let fxaa = PresentLook { post_aa: PostAa::Fxaa, ..PresentLook::default() };
        let mut show = |look: &PresentLook| present(context, (32, 32, &source), (32, 32), look, PresentKind::Process);
        let smooth = show(&fxaa);

        let sharp = show(&PresentLook { sharpen_percent: 100, ..fxaa });
        assert_ne!(sharp, smooth, "sharpening moves the edge pixels");
        for y in 0..32 {
            for x in far_from_the_edge(32, y, 4) {
                assert_eq!(
                    pixel(&sharp, 32, (x, y)),
                    pixel(&smooth, 32, (x, y)),
                    "({x}, {y}) is flat: sharpening keeps it"
                );
            }
        }

        let graded = show(&PresentLook { contrast_percent: 120, ..fxaa });
        for (at, (smooth, graded)) in smooth.chunks(4).zip(graded.chunks(4)).enumerate() {
            let expected = ((f32::from(smooth[0]) / 255.0 - 0.5) * 1.2 + 0.5).clamp(0.0, 1.0) * 255.0;
            assert!((f32::from(graded[0]) - expected).abs() <= 2.0, "pixel {at}: {} from {}", graded[0], smooth[0]);
        }

        let small = staircase(8);
        for filter in [UpscaleFilter::Nearest, UpscaleFilter::Bicubic] {
            let mut show =
                |look: &PresentLook| present(context, (8, 8, &small), (16, 16), look, look.kind(Resampling::Enlarged));
            let (plain, smooth) =
                (show(&PresentLook { filter, ..PresentLook::default() }), show(&PresentLook { filter, ..fxaa }));
            assert_ne!(plain, smooth, "{filter:?}: the edge changes");
            assert!(smooth.chunks(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]), "{filter:?}: opaque greys");
            for y in 0..16 {
                for x in [0, 1, 14, 15] {
                    assert_eq!(pixel(&smooth, 16, (x, y)), pixel(&plain, 16, (x, y)), "{filter:?}: ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn fxaa_present_cases() {
        let (mut context, _presenter) = crate::tests::headless((32, 32));
        without_post_aa_the_exact_view_is_the_copy_and_fxaa_blends_only_the_edge(&mut context);
        fxaa_leaves_flat_areas_and_gentle_gradients_exactly_as_they_are(&mut context);
        fxaa_works_on_an_enlarged_and_on_a_reduced_view(&mut context);
        fxaa_composes_with_sharpening_grading_and_the_upscale_filters(&mut context);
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

    /// The texture of `source` (`width`, `height`, RGBA texels).
    fn upload_source(context: &crate::GpuContext, source: (u32, u32, &[u8])) -> crate::resources::GpuTexture {
        let (device, queue) = (&context.device, &context.queue);
        let texture =
            openosaka_content::DecodedTexture { width: source.0, height: source.1, mips: vec![source.2.to_vec()] };
        crate::resources::upload_texture(device, queue, &device.limits(), "present source", &texture, false).unwrap()
    }

    /// The present pass over `source` (`width`, `height`, RGBA texels) into a target of `size`, with `look` and the
    /// pipeline `kind`; the target's RGBA bytes.
    fn present(
        context: &mut crate::GpuContext,
        source: (u32, u32, &[u8]),
        size: (u32, u32),
        look: &PresentLook,
        kind: PresentKind,
    ) -> Vec<u8> {
        let texture = upload_source(context, source);
        present_view(context, &texture.view, size, look, kind)
    }

    /// [`present`] over a texture that is already on the GPU.
    fn present_view(
        context: &mut crate::GpuContext,
        source: &wgpu::TextureView,
        size: (u32, u32),
        look: &PresentLook,
        kind: PresentKind,
    ) -> Vec<u8> {
        use crate::{pipelines::create_present_group, stage::present_pass, tests::level_readback};
        let pipeline = context.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, kind);
        let (device, queue) = (&context.device, &context.queue);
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
        let group = create_present_group(device, &context.present_layout, &context.present_sampler, source, rect, look);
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

    /// The SMAA passes over `source` shown in a rectangle of `size` with the upscale `filter`: the targets, which hold
    /// the result, and its RGBA bytes.
    fn smooth(
        context: &mut crate::GpuContext,
        source: (u32, u32, &[u8]),
        size: (u32, u32),
        filter: UpscaleFilter,
    ) -> (SmaaTargets, Vec<u8>) {
        let texture = upload_source(context, source);
        let targets = SmaaTargets::new(
            &context.smaa,
            &SmaaSource { view: &texture.view, size: (source.0, source.1), filter },
            size,
        )
        .unwrap();
        let pipeline = targets.view_kind().map(|kind| context.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, kind));
        let (device, queue) = (&context.device, &context.queue);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        targets.encode(&mut encoder, pipeline.as_ref(), None).unwrap();
        queue.submit([encoder.finish()]);
        let bytes = crate::tests::level_readback(device, queue, targets.output().texture(), 0, size);
        assert_eq!(context.take_uncaptured_error(), None, "the passes are valid");
        (targets, bytes)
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

    fn neutral_and_filter_only_looks_copy_the_source_byte_for_byte(context: &mut crate::GpuContext) {
        let source = varied();
        let nearest = PresentLook { filter: UpscaleFilter::Nearest, ..PresentLook::default() };
        let table = [
            ("neutral", PresentLook::default(), PresentLook::default().kind(Resampling::Exact)),
            ("filter only, unstretched", nearest, nearest.kind(Resampling::Exact)),
            // The processing shader with every gain neutral is an exact copy too.
            ("neutral through the uber shader", PresentLook::default(), PresentKind::Process),
        ];
        for (name, look, kind) in table {
            let shown = present(context, (4, 4, &source), (4, 4), &look, kind);
            assert_eq!(shown, source, "{name}");
        }
        assert_eq!(PresentLook::default().kind(Resampling::Exact), PresentKind::Copy);
    }

    fn grading_moves_pixels_in_the_expected_direction(context: &mut crate::GpuContext) {
        /// Every pixel of the graded image, with its source pixel, satisfies `holds`.
        fn check(
            context: &mut crate::GpuContext,
            name: &str,
            change: fn(&mut PresentLook),
            holds: fn([u8; 4], [u8; 4]) -> bool,
        ) {
            let source = varied();
            let mut look = PresentLook::default();
            change(&mut look);
            assert_eq!(look.kind(Resampling::Exact), PresentKind::Process, "{name}");
            let shown = present(context, (4, 4, &source), (4, 4), &look, look.kind(Resampling::Exact));
            for (index, (got, from)) in shown.chunks(4).zip(source.chunks(4)).enumerate() {
                let (got, from) = ([got[0], got[1], got[2], got[3]], [from[0], from[1], from[2], from[3]]);
                assert!(holds(got, from), "{name}: pixel {index} {from:?} became {got:?}");
            }
        }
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

    fn sharpening_steepens_an_edge_and_leaves_flat_areas_alone(context: &mut crate::GpuContext) {
        let source = image(8, 4, |x, _| if x < 4 { [64; 3] } else { [192; 3] });
        let look = PresentLook { sharpen_percent: 100, ..PresentLook::default() };
        let shown = present(context, (8, 4, &source), (8, 4), &look, look.kind(Resampling::Exact));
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
    fn grading_and_sharpening_present_cases() {
        let (mut context, _presenter) = crate::tests::headless((8, 4));
        neutral_and_filter_only_looks_copy_the_source_byte_for_byte(&mut context);
        grading_moves_pixels_in_the_expected_direction(&mut context);
        sharpening_steepens_an_edge_and_leaves_flat_areas_alone(&mut context);
    }

    #[test]
    fn the_upscale_filters_stretch_a_small_source_their_own_way() {
        let (mut context, _presenter) = crate::tests::headless((12, 4));
        // Distinct colours: a stretched 4 by 4 image shown at 8 by 8, as `graphics.render_scale` 0.5 does.
        let colours = image(4, 4, |x, y| [(40 + x * 50) as u8, (30 + y * 60) as u8, (200 - x * 20 - y * 30) as u8]);
        let mut stretch = |look: PresentLook, source: (u32, u32, &[u8]), size: (u32, u32)| {
            present(&mut context, source, size, &look, look.kind(Resampling::Enlarged))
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
        let mut range = |look: PresentLook| {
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
    fn a_larger_source_is_averaged_over_each_pixels_footprint_whatever_the_upscale_filter() {
        let (mut context, _presenter) = crate::tests::headless((8, 4));
        let mut down = |source: (u32, u32, &[u8]), size: (u32, u32), look: PresentLook| {
            present(&mut context, source, size, &look, look.kind(Resampling::Reduced))
        };
        let linear = PresentLook::default();
        let nearest = PresentLook { filter: UpscaleFilter::Nearest, ..linear };
        let bicubic = PresentLook { filter: UpscaleFilter::Bicubic, ..linear };

        // A one-pixel checkerboard at twice the size: each pixel's 2 by 2 block holds two black and two white texels.
        let checker = image(16, 8, |x, y| if (x + y) % 2 == 0 { [0; 3] } else { [255; 3] });
        for (name, look) in [("linear", linear), ("nearest", nearest), ("bicubic", bicubic)] {
            let shown = down((16, 8, &checker), (8, 4), look);
            assert!(
                shown.chunks(4).all(|p| p[..3].iter().all(|c| (127..=128).contains(c)) && p[3] == 255),
                "{name}: uniform mid grey: {:?}",
                &shown[..8]
            );
        }

        // A vertical edge between texel columns 4 and 5: only the pixel whose block straddles it is intermediate.
        let edge = image(16, 8, |x, _| if x < 5 { [0; 3] } else { [255; 3] });
        let shown = down((16, 8, &edge), (8, 4), linear);
        for y in 0..4 {
            let row: Vec<u8> = (0..8).map(|x| pixel(&shown, 8, (x, y))[0]).collect();
            assert!(row[..2].iter().all(|&c| c <= 1) && row[3..].iter().all(|&c| c >= 254), "flat sides: {row:?}");
            assert!((127..=128).contains(&row[2]), "the edge pixel is the mean: {row:?}");
        }

        // Weights sum to one, at the exact ratio and at fractional ones.
        let flat = |width, height| image(width, height, |_, _| [90, 140, 200]);
        for source in [(16, 8), (12, 6), (9, 8)] {
            let shown = down((source.0, source.1, &flat(source.0, source.1)), (8, 4), linear);
            assert!(
                shown.chunks(4).all(|p| p[0].abs_diff(90) <= 1 && p[1].abs_diff(140) <= 1 && p[2].abs_diff(200) <= 1),
                "a flat {source:?} stays flat"
            );
        }

        // At a ratio of 1.5 a lone white texel in a black field lights pixel 4, whose footprint [6, 7.5] holds it, and
        // also pixel 3: the filter is tent-like, so pixel 3's tap at 5.625 reaches the texel with a small weight. A
        // single bilinear tap at the pixel's centre would skip it for one of them. Only the texel's own row is lit.
        let lone = image(12, 4, |x, y| if (x, y) == (6, 1) { [255; 3] } else { [0; 3] });
        let shown = down((12, 4, &lone), (8, 4), linear);
        let lit: Vec<(u32, u32)> =
            (0..4).flat_map(|y| (0..8).map(move |x| (x, y))).filter(|&at| pixel(&shown, 8, at)[0] > 0).collect();
        assert_eq!(lit, [(3, 1), (4, 1)], "the texel lights pixel 4, whose footprint holds it, and its left neighbour");
    }

    #[test]
    fn a_smaller_source_keeps_its_stretch_and_is_not_averaged() {
        let (mut context, _presenter) = crate::tests::headless((8, 8));
        let checker = image(4, 4, |x, y| if (x + y) % 2 == 0 { [0; 3] } else { [255; 3] });
        let linear = PresentLook::default();
        let shown = present(&mut context, (4, 4, &checker), (8, 8), &linear, linear.kind(Resampling::Enlarged));
        let reds: Vec<u8> = shown.chunks(4).map(|p| p[0]).collect();
        assert!(reds.iter().any(|&c| c < 64) && reds.iter().any(|&c| c > 192), "the contrast stays: {reds:?}");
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
            // A filter alone changes nothing about an unscaled view: it keeps the exact copy and the interface in the scene.
            (
                "filter",
                RenderOptions { upscale_filter: UpscaleFilter::Nearest, ..RenderOptions::default() },
                PresentKind::Copy,
                false,
            ),
            ("fxaa", RenderOptions { post_aa: PostAa::Fxaa, ..RenderOptions::default() }, PresentKind::Process, true),
            ("smaa", RenderOptions { post_aa: PostAa::Smaa, ..RenderOptions::default() }, PresentKind::Copy, true),
            ("neutral again", RenderOptions::default(), PresentKind::Copy, false),
        ];
        for (name, options, kind, world_only) in table {
            presenter.set_render_options(options).unwrap();
            assert_eq!(state(&presenter), (kind, world_only), "{name}");
        }
    }

    /// The grey levels a black and white image holds beyond pure black and pure white.
    fn intermediate_greys(image: &[u8]) -> usize {
        image.chunks(4).filter(|p| p[0] != 0 && p[0] != 255).count()
    }

    fn smaa_rounds_a_staircase_along_its_edge_and_keeps_pure_black_and_white_away_from_it(
        context: &mut crate::GpuContext,
    ) {
        let source = staircase(32);
        let fxaa = PresentLook { post_aa: PostAa::Fxaa, ..PresentLook::default() };
        let by_fxaa = present(context, (32, 32, &source), (32, 32), &fxaa, PresentKind::Process);
        let (_targets, shown) = smooth(context, (32, 32, &source), (32, 32), UpscaleFilter::Linear);
        assert_eq!(shown.len(), source.len());
        for y in 0..32 {
            for x in 0..32 {
                let [r, g, b, a] = pixel(&shown, 32, (x, y));
                assert!(r == g && g == b && a == 255, "({x}, {y}) stays an opaque grey");
            }
            for x in far_from_the_edge(32, y, 3) {
                assert_eq!(pixel(&shown, 32, (x, y)), pixel(&source, 32, (x, y)), "({x}, {y}) is far from the edge");
            }
        }
        let (grey, by_fxaa) = (intermediate_greys(&shown), intermediate_greys(&by_fxaa));
        assert!(grey >= 20 && grey * 4 >= by_fxaa, "intermediate greys along the staircase: {grey} (FXAA {by_fxaa})");
        let at = |x, y| pixel(&shown, 32, (x, y))[0];
        assert!((0..32).any(|y| at(8 + y / 2 - 1, y) > 0), "a black pixel beside the edge lightens");
        assert!((0..32).any(|y| at(8 + y / 2, y) < 255), "a white pixel beside the edge darkens");
    }

    fn smaa_leaves_straight_edges_flat_areas_and_edges_below_its_threshold_exactly_as_they_are(
        context: &mut crate::GpuContext,
    ) {
        fn check(context: &mut crate::GpuContext, name: &str, source: &[u8]) {
            let (_targets, shown) = smooth(context, (16, 8, source), (16, 8), UpscaleFilter::Linear);
            assert!(shown == source, "{name}");
        }
        check(context, "flat", &image(16, 8, |_, _| [90, 140, 200]));
        check(context, "vertical edge", &image(16, 8, |x, _| if x >= 8 { [255; 3] } else { [0; 3] }));
        check(context, "horizontal edge", &image(16, 8, |_, y| if y >= 4 { [255; 3] } else { [0; 3] }));
        // A luma step of 3/255 between neighbours, far below the threshold of 1/10.
        check(context, "gradient", &image(16, 8, |x, y| [(80 + x * 3 + y) as u8; 3]));
        // A diagonal step of 20/255 (0.078) is no edge either.
        check(context, "faint staircase", &image(16, 8, |x, y| if x >= 4 + y / 2 { [20; 3] } else { [0; 3] }));
    }

    /// SMAA reads the view at the rectangle's size: a smaller scene is stretched with the upscale filter, a larger one is
    /// averaged down, exactly as the present pass does it, and the result is the same as for that view given as it is.
    /// Sharpening and grading then read the anti-aliased view.
    fn smaa_composes_with_resampling_sharpening_and_grading(context: &mut crate::GpuContext) {
        let off = PresentLook::default();
        let cases = [
            (Resampling::Enlarged, 8, UpscaleFilter::Linear),
            (Resampling::Enlarged, 8, UpscaleFilter::Nearest),
            (Resampling::Enlarged, 8, UpscaleFilter::Bicubic),
            (Resampling::Reduced, 32, UpscaleFilter::Linear),
            (Resampling::Reduced, 32, UpscaleFilter::Nearest),
        ];
        for (resampling, size, filter) in cases {
            let name = format!("{resampling:?} from {size} with {filter:?}");
            let source = staircase(size);
            let (targets, shown) = smooth(context, (size, size, &source), (16, 16), filter);
            assert!(targets.view_kind().is_some(), "{name}: the scene is resampled first");
            let look = PresentLook { filter, ..off };
            let view = present(context, (size, size, &source), (16, 16), &look, look.kind(resampling));
            let (_targets, expected) = smooth(context, (16, 16, &view), (16, 16), filter);
            assert!(shown == expected, "{name}: SMAA runs on the resampled view");
            assert!(shown.chunks(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]), "{name}: opaque greys");
        }
        let (targets, _) = smooth(context, (16, 16, &staircase(16)), (16, 16), UpscaleFilter::Linear);
        assert!(targets.view_kind().is_none(), "a scene of the rectangle's size is read as it is");

        let source = image(32, 32, |x, y| if x >= 8 + y / 2 { [192; 3] } else { [64; 3] });
        let (targets, smoothed) = smooth(context, (32, 32, &source), (32, 32), UpscaleFilter::Linear);
        let smaa = PresentLook { post_aa: PostAa::Smaa, ..off };
        assert!(
            present_view(context, targets.output(), (32, 32), &smaa, PresentKind::Process) == smoothed,
            "the present pass shows the anti-aliased view as it is"
        );
        let sharp = present_view(
            context,
            targets.output(),
            (32, 32),
            &PresentLook { sharpen_percent: 100, ..smaa },
            PresentKind::Process,
        );
        assert!(sharp != smoothed, "sharpening moves the edge pixels");
        for y in 0..32 {
            for x in far_from_the_edge(32, y, 4) {
                assert_eq!(pixel(&sharp, 32, (x, y)), pixel(&smoothed, 32, (x, y)), "({x}, {y}) is flat");
            }
        }
        let raw = PresentLook { sharpen_percent: 100, ..off };
        let sharp_raw = present(context, (32, 32, &source), (32, 32), &raw, PresentKind::Process);
        assert!(sharp != sharp_raw, "sharpening reads the anti-aliased view, not the scene");
        let graded = present_view(
            context,
            targets.output(),
            (32, 32),
            &PresentLook { contrast_percent: 120, ..smaa },
            PresentKind::Process,
        );
        for (at, (smoothed, graded)) in smoothed.chunks(4).zip(graded.chunks(4)).enumerate() {
            let expected = ((f32::from(smoothed[0]) / 255.0 - 0.5) * 1.2 + 0.5).clamp(0.0, 1.0) * 255.0;
            assert!((f32::from(graded[0]) - expected).abs() <= 2.0, "pixel {at}: {} from {}", graded[0], smoothed[0]);
        }
        assert_eq!(context.take_uncaptured_error(), None);
    }

    #[test]
    fn smaa_is_not_a_shader_pass_of_the_present_block() {
        let code = |post_aa| {
            let bytes = present_bytes((0, 0, 16, 16), &PresentLook { post_aa, ..PresentLook::default() });
            u32::from_ne_bytes([bytes[40], bytes[41], bytes[42], bytes[43]])
        };
        assert_eq!([code(PostAa::Off), code(PostAa::Fxaa), code(PostAa::Smaa)], [0, 1, 0]);
    }

    /// SMAA's output is the rectangle's size and already anti-aliased: a look that differs from neutral only by SMAA
    /// copies it exactly, as the shader would with every gain neutral; any other change still takes the shader.
    fn a_look_that_only_asks_for_smaa_copies_its_output_exactly(context: &mut crate::GpuContext) {
        let smaa = PresentLook { post_aa: PostAa::Smaa, ..PresentLook::default() };
        assert!(smaa.processes(), "the interface is still drawn apart");
        assert_eq!(smaa.kind(Resampling::Exact), PresentKind::Copy);
        assert_eq!(PresentLook { sharpen_percent: 1, ..smaa }.kind(Resampling::Exact), PresentKind::Process);
        assert_eq!(PresentLook { gamma_milli: 1001, ..smaa }.kind(Resampling::Exact), PresentKind::Process);
        let (targets, _) = smooth(context, (32, 32, &staircase(32)), (32, 32), UpscaleFilter::Linear);
        let mut show = |kind| present_view(context, targets.output(), (32, 32), &smaa, kind);
        assert!(show(PresentKind::Copy) == show(PresentKind::Process), "the copy is the shader's identity");
    }

    /// A one-pixel black and white diagonal at 45 degrees is found by the diagonal searches: both sides of it blend.
    fn smaa_blends_both_sides_of_a_one_pixel_diagonal(context: &mut crate::GpuContext) {
        let source = image(24, 24, |x, y| if x >= y + 4 { [255; 3] } else { [0; 3] });
        let (_targets, shown) = smooth(context, (24, 24, &source), (24, 24), UpscaleFilter::Linear);
        let at = |x: u32, y: u32| pixel(&shown, 24, (x, y))[0];
        let rows = 8..16;
        let dark_side = rows.clone().filter(|&y| at(y + 3, y) > 0).count();
        let light_side = rows.clone().filter(|&y| at(y + 4, y) < 255).count();
        assert!(dark_side >= 6 && light_side >= 6, "dark side {dark_side}, light side {light_side} of 8 rows");
        for y in rows {
            assert_eq!([at(y, y), at(y + 8, y)], [0, 255], "row {y} keeps its flat sides");
        }
    }

    #[test]
    fn smaa_present_cases() {
        let (mut context, _presenter) = crate::tests::headless((32, 32));
        smaa_rounds_a_staircase_along_its_edge_and_keeps_pure_black_and_white_away_from_it(&mut context);
        smaa_leaves_straight_edges_flat_areas_and_edges_below_its_threshold_exactly_as_they_are(&mut context);
        smaa_composes_with_resampling_sharpening_and_grading(&mut context);
        a_look_that_only_asks_for_smaa_copies_its_output_exactly(&mut context);
        smaa_blends_both_sides_of_a_one_pixel_diagonal(&mut context);
    }
}
