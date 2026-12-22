//! The `[graphics]` section of the registry: the renderer backend and the quality of the picture.

use super::{Key, Kind, Scope, as_float, entry, milli_of, milli_value, mismatch, signed_milli, signed_milli_value};
use crate::defaults::{
    MAX_ANISOTROPY, MAX_MIPMAP_BIAS_MILLI, MAX_RENDER_SCALE_MILLI, MAX_SHARPEN_PERCENT, MIN_MIPMAP_BIAS_MILLI,
    MIN_RENDER_SCALE_MILLI,
};
use crate::reload::Group;
use crate::{Antialiasing, Backend, Gpu, PostAa, TextureCompression, UpscaleFilter};

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "graphics.backend",
        Scope::Shared,
        "\"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"",
        "\"auto\"",
        "Renderer backend. auto tries Vulkan then OpenGL (on Windows: Vulkan, dx12, OpenGL); dx12 is Windows only.",
        |s| s.graphics.backend,
        "auto" => Backend::Auto,
        "vulkan" => Backend::Vulkan,
        "dx12" => Backend::Dx12,
        "opengl" => Backend::OpenGl,
    ),
    entry(
        "graphics.gpu",
        Scope::Shared,
        Kind::Text,
        "\"auto\" | \"high-performance\" | \"low-power\" | adapter name text",
        "\"auto\"",
        "Which GPU renders: auto, high-performance, low-power, or part of an adapter name (see `openosaka doctor`). Falls back to auto if not found.",
        |s| {
            Some(match &s.graphics.gpu {
                Gpu::Auto => super::text_value(Gpu::AUTO),
                Gpu::HighPerformance => super::text_value(Gpu::HIGH_PERFORMANCE),
                Gpu::LowPower => super::text_value(Gpu::LOW_POWER),
                Gpu::Named(name) => super::text_value(name),
            })
        },
        |s, value, _| {
            s.graphics.gpu = match super::as_text(value)? {
                Gpu::AUTO => Gpu::Auto,
                Gpu::HIGH_PERFORMANCE => Gpu::HighPerformance,
                Gpu::LOW_POWER => Gpu::LowPower,
                name => Gpu::Named(name.to_owned()),
            };
            Ok(())
        },
    ),
    bool_key!(
        "graphics.mipmaps",
        Scope::Shared,
        "false",
        "Use the textures' mip chains for smoother minification; false samples level 0 only, like the original.",
        |s| s.graphics.mipmaps
    ),
    bool_key!(
        "graphics.room_shadows",
        Scope::Shared,
        "false",
        "Draw soft shadows from room geometry and Osaka in place of the painted ones. Needs Vulkan or Direct3D 12. Warns and stays off when unsupported.",
        |s| s.graphics.room_shadows
    ),
    bool_key!(
        "graphics.mod_shaders",
        Scope::Shared,
        "true",
        "Let mods draw with their own shaders: material effects and screen effects. false draws their models with the game's shading and no screen effect.",
        |s| s.graphics.mod_shaders
    ),
    enum_key!(
        "graphics.texture_compression",
        Scope::Shared,
        "\"auto\" | \"off\"",
        "\"auto\"",
        "Keep scene textures compressed on the GPU (BC7) when the adapter supports it, with a tiny colour difference; off uploads them uncompressed.",
        |s| s.graphics.texture_compression,
        "auto" => TextureCompression::Auto,
        "off" => TextureCompression::Off,
    ),
    enum_key!(
        "graphics.antialiasing",
        Scope::Shared,
        "\"off\" | \"msaa2\" | \"msaa4\" | \"msaa8\"",
        "\"off\"",
        "Multisample anti-aliasing of the 3D view: msaa2, msaa4 or msaa8 samples per pixel; off is one sample. Needs GPU memory.",
        |s| s.graphics.antialiasing,
        "off" => Antialiasing::Off,
        "msaa2" => Antialiasing::Msaa2,
        "msaa4" => Antialiasing::Msaa4,
        "msaa8" => Antialiasing::Msaa8,
    ),
    enum_key!(
        "graphics.post_aa",
        Scope::Shared,
        "\"off\" | \"fxaa\" | \"smaa\"",
        "\"off\"",
        "Post-process anti-aliasing of the 3D view: fxaa is fast and soft, smaa is sharper but heavier; off disables it.",
        |s| s.graphics.post_aa,
        "off" => PostAa::Off,
        "fxaa" => PostAa::Fxaa,
        "smaa" => PostAa::Smaa,
    )
    .frontend(Group::Render),
    uint_key!(
        "graphics.anisotropy",
        Scope::Shared,
        1,
        MAX_ANISOTROPY,
        "integer 1..=16",
        "16",
        "Anisotropic filtering of scene textures for sharper slanted floors and walls; 1 is off. Only with graphics.mipmaps.",
        u8,
        |s| s.graphics.anisotropy
    ),
    entry(
        "graphics.mipmap_bias",
        Scope::Shared,
        Kind::SignedScale { min_milli: MIN_MIPMAP_BIAS_MILLI, max_milli: MAX_MIPMAP_BIAS_MILLI },
        "number -2..=2",
        "-1.0",
        "Mip level offset for scene textures: negative is sharper, positive softer, 0 is the sampler's choice. Only with graphics.mipmaps.",
        |s| Some(signed_milli_value(s.graphics.mipmap_bias_milli)),
        |s, value, _| {
            s.graphics.mipmap_bias_milli = signed_milli(as_float(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
    entry(
        "graphics.render_scale",
        Scope::Shared,
        Kind::Scale { min_milli: MIN_RENDER_SCALE_MILLI, max_milli: MAX_RENDER_SCALE_MILLI },
        "number 0.25..=2",
        "1.0",
        "Size of the 3D view relative to the window: below 1 renders fewer pixels and stretches them, above 1 supersamples. The 2D interface stays sharp.",
        |s| Some(milli_value(s.graphics.render_scale_milli)),
        |s, value, _| {
            s.graphics.render_scale_milli = milli_of(value)?;
            Ok(())
        },
    )
    .frontend(Group::Render),
    enum_key!(
        "graphics.upscale_filter",
        Scope::Shared,
        "\"linear\" | \"nearest\" | \"bicubic\"",
        "\"linear\"",
        "How a 3D view rendered below 1x is stretched: linear is smooth, nearest is blocky, bicubic is sharper.",
        |s| s.graphics.upscale_filter,
        "linear" => UpscaleFilter::Linear,
        "nearest" => UpscaleFilter::Nearest,
        "bicubic" => UpscaleFilter::Bicubic,
    )
    .frontend(Group::Render),
    uint_key!(
        "graphics.sharpen",
        Scope::Shared,
        0,
        MAX_SHARPEN_PERCENT,
        "integer 0..=100",
        "0",
        "Sharpening of the 3D view in percent; 0 is off. Use a low value with graphics.post_aa fxaa.",
        u8,
        |s| s.graphics.sharpen_percent
    )
    .frontend(Group::Render),
];
