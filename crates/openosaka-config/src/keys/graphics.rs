//! The `[graphics]` section of the registry: the renderer backend and the quality of the picture.

use toml::Value;

use super::{Key, Kind, as_float, entry, milli_of, milli_value, mismatch, signed_milli};
use crate::defaults::{
    MAX_ANISOTROPY, MAX_MIPMAP_BIAS_MILLI, MAX_RENDER_SCALE_MILLI, MAX_SHARPEN_PERCENT, MIN_MIPMAP_BIAS_MILLI,
    MIN_RENDER_SCALE_MILLI,
};
use crate::{Antialiasing, Backend, PostAa, TextureCompression, UpscaleFilter};

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "graphics.backend",
        "\"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"",
        "\"auto\"",
        "Renderer backend preference. dx12 is Direct3D 12 (Windows only; its software adapter, WARP, serves machines without a GPU driver). auto tries Vulkan then OpenGL; on Windows Vulkan, dx12, OpenGL, then dx12's software adapter.",
        |s| s.graphics.backend,
        "auto" => Backend::Auto,
        "vulkan" => Backend::Vulkan,
        "dx12" => Backend::Dx12,
        "opengl" => Backend::OpenGl,
    ),
    entry(
        "graphics.gpu",
        Kind::Text,
        "\"auto\" | \"high-performance\" | \"low-power\" | adapter name text",
        "\"auto\"",
        "Which GPU renders. auto lets the window prefer the high-performance adapter and the wallpaper the low-power one; high-performance and low-power force that power preference for both; any other text picks the adapter whose name contains it, ignoring case (for example nvidia, radeon, intel or llvmpipe; `openosaka doctor` lists the adapters it can see). An adapter that is not found, or cannot present to the window, warns and falls back to auto. Startup-only.",
        |s| {
            Some(match &s.graphics.gpu {
                crate::Gpu::Auto => super::text_value(crate::Gpu::AUTO),
                crate::Gpu::HighPerformance => super::text_value(crate::Gpu::HIGH_PERFORMANCE),
                crate::Gpu::LowPower => super::text_value(crate::Gpu::LOW_POWER),
                crate::Gpu::Named(name) => super::text_value(name),
            })
        },
        |s, value, _| {
            s.graphics.gpu = match super::as_text(value)? {
                crate::Gpu::AUTO => crate::Gpu::Auto,
                crate::Gpu::HIGH_PERFORMANCE => crate::Gpu::HighPerformance,
                crate::Gpu::LOW_POWER => crate::Gpu::LowPower,
                name => crate::Gpu::Named(name.to_owned()),
            };
            Ok(())
        },
    ),
    bool_key!(
        "graphics.mipmaps",
        "false",
        "Sample the textures' mip chains (trilinear, minification without shimmer); false is the original's level-0-only sampling, byte for byte. UI and mask textures always stay level 0. Startup-only.",
        |s| s.graphics.mipmaps
    ),
    enum_key!(
        "graphics.texture_compression",
        "\"auto\" | \"off\"",
        "\"auto\"",
        "Whether scene textures are kept compressed on the GPU. auto uploads the textures the game stores as UASTC (about half of the texture memory) as BC7, a quarter of the size of RGBA8, on an adapter that supports BC7; a software renderer never does, and the textures that are stored lossless stay RGBA8. The frames then differ from the shipped pixels by at most 7 of 255 on a colour channel (PSNR above 51 dB). off uploads RGBA8 everywhere: the shipped pixels, byte for byte. Window and wallpaper, startup-only.",
        |s| s.graphics.texture_compression,
        "auto" => TextureCompression::Auto,
        "off" => TextureCompression::Off,
    ),
    enum_key!(
        "graphics.antialiasing",
        "\"off\" | \"msaa2\" | \"msaa4\" | \"msaa8\"",
        "\"off\"",
        "Multisample anti-aliasing of the 3D view: msaa2, msaa4 and msaa8 draw 2, 4 or 8 samples per pixel and smooth the jagged edges of the geometry (not the detail inside textures), at the price of GPU memory and fill rate roughly times the sample count. With graphics.render_scale above 1 the two compound: the scene targets are larger by the scale squared (about 133 MB per full-size target at 2 on a 4K output) and the multisampled colour and depth targets hold that times the sample count. off is one sample: the shipped frames byte for byte. A GPU that lacks the count uses the highest one it supports below it (with a warning), or none. The 2D interface is multisampled with the 3D view when both are drawn in one pass (the default); when they are drawn separately (a render_scale other than 1, graphics.sharpen, graphics.post_aa, a color grade or color.ui_brightness) it is drawn afterwards in a pass of its own, without multisampling. Window and wallpaper, startup-only.",
        |s| s.graphics.antialiasing,
        "off" => Antialiasing::Off,
        "msaa2" => Antialiasing::Msaa2,
        "msaa4" => Antialiasing::Msaa4,
        "msaa8" => Antialiasing::Msaa8,
    ),
    enum_key!(
        "graphics.post_aa",
        "\"off\" | \"fxaa\" | \"smaa\"",
        "\"off\"",
        "Post-process anti-aliasing of the 3D view, applied to the finished picture and never to the 2D interface. fxaa (FXAA 3.11) finds the edges that have real contrast and blends them along their length: one extra pass with an early exit away from edges, no extra GPU memory; it softens edges slightly. smaa (SMAA 1x, preset High, a port of the MIT-licensed reference by Jimenez et al.) is sharper and more accurate on diagonals and thin lines and does not blur textures: three extra full-rectangle passes and about 10 bytes of GPU memory per pixel of the rectangle (14 when the scene is resampled first); graphics.sharpen then sees the anti-aliased picture. Flat areas and low-contrast detail stay as they are with both. They help most with graphics.antialiasing off and are redundant, but allowed, with msaa or a render_scale other than 1. Combined with fxaa, graphics.sharpen compares each pixel with its unfiltered neighbours and brings back part of the edge fxaa removed: use a low sharpen value with fxaa, or one of the two. off: the shipped frames byte for byte. Window and wallpaper, startup-only.",
        |s| s.graphics.post_aa,
        "off" => PostAa::Off,
        "fxaa" => PostAa::Fxaa,
        "smaa" => PostAa::Smaa,
    ),
    uint_key!(
        "graphics.anisotropy",
        1,
        MAX_ANISOTROPY as u64,
        "integer 1..=16",
        "16",
        "Anisotropic filtering of the scene textures, in samples along the stretched axis: it keeps floors and walls seen at a slant sharp where plain trilinear filtering blurs them. It applies only with graphics.mipmaps (without them the textures are sampled at level 0, the original's way, byte for byte); 1 turns it off. Costs texture bandwidth, little on any GPU made this decade. Startup-only.",
        u8,
        |s| s.graphics.anisotropy
    ),
    entry(
        "graphics.mipmap_bias",
        Kind::SignedScale { min_milli: MIN_MIPMAP_BIAS_MILLI, max_milli: MAX_MIPMAP_BIAS_MILLI },
        "number -2..=2",
        "-1.0",
        "Mip levels added to the level the sampler picks for the scene textures: negative reads a sharper (larger) level, at the price of some shimmer on fine patterns; positive is softer; 0 is the sampler's own choice. It applies only with graphics.mipmaps. Startup-only.",
        |s| Some(Value::Float(f64::from(s.graphics.mipmap_bias_milli) / 1000.0)),
        |s, value, _| {
            s.graphics.mipmap_bias_milli = signed_milli(as_float(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
    entry(
        "graphics.render_scale",
        Kind::Scale { min_milli: MIN_RENDER_SCALE_MILLI, max_milli: MAX_RENDER_SCALE_MILLI },
        "number 0.25..=2",
        "1.0",
        "How large the 3D view is drawn, as a multiple of the size it is shown at: 1 draws every pixel, the shipped frames byte for byte. A smaller value draws fewer pixels and the presentation stretches them to the window with graphics.upscale_filter (linear by default: a softer picture for much less GPU or CPU work; 0.5 is a quarter of the pixels). A larger value (up to 2) supersamples: the 3D view is drawn into a larger target and the presentation averages it down with an area filter, which smooths edges and the shimmer of fine textures at a GPU cost of about the scale squared (2 is four times the pixels) and the same factor of GPU memory (about 133 MB per full-size target at 2 on a 4K output; with graphics.antialiasing the multisampled colour and depth targets hold that times the sample count). graphics.upscale_filter has no effect above 1. The 2D interface (shop, credits, menu) is drawn at the full size, so it stays sharp; the ending's fade and its credits backdrop are part of the 3D view. A scale the GPU's texture size limit cannot hold is lowered to the largest that fits, with a warning. Window and wallpaper. The canvas, the clicks and the simulation do not change. Startup-only.",
        |s| Some(milli_value(s.graphics.render_scale_milli)),
        |s, value, _| {
            s.graphics.render_scale_milli = milli_of(value)?;
            Ok(())
        },
    ),
    enum_key!(
        "graphics.upscale_filter",
        "\"linear\" | \"nearest\" | \"bicubic\"",
        "\"linear\"",
        "How the 3D view is stretched up when it is drawn smaller than the size it is shown at (graphics.render_scale below 1, or a wallpaper scene shared between outputs of different sizes). linear blends the four nearest pixels (soft); nearest repeats pixels into blocks (crisp, blocky); bicubic is Catmull-Rom interpolation (sharper than linear, a little ringing). A 3D view drawn larger than it is shown (graphics.render_scale above 1, or a larger shared scene) is always averaged down with an area filter, whatever this setting says. The 2D interface is never stretched. Window and wallpaper, startup-only.",
        |s| s.graphics.upscale_filter,
        "linear" => UpscaleFilter::Linear,
        "nearest" => UpscaleFilter::Nearest,
        "bicubic" => UpscaleFilter::Bicubic,
    ),
    uint_key!(
        "graphics.sharpen",
        0,
        MAX_SHARPEN_PERCENT as u64,
        "integer 0..=100",
        "0",
        "Sharpening of the 3D view in percent, a contrast-adaptive filter in the presentation pass that restores the detail a reduced render scale or a soft upscale loses; it works at any render scale, including 1. It compares each pixel with its unfiltered neighbours, so combined with graphics.post_aa fxaa it brings back part of the edge fxaa removed: use a low value with fxaa, or one of the two (smaa is applied first, so sharpening sees the anti-aliased picture). 0 is off: the shipped frames byte for byte. The 2D interface is never sharpened. Window and wallpaper, startup-only.",
        u8,
        |s| s.graphics.sharpen_percent
    ),
];
