//! The `[graphics]` section of the registry: the renderer backend and the quality of the picture.

use super::{Key, Kind, entry, milli_of, milli_value};
use crate::defaults::{MIN_RENDER_SCALE_MILLI, RENDER_SCALE_UNIT};
use crate::{Backend, TextureCompression};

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
    entry(
        "graphics.render_scale",
        Kind::Scale { min_milli: MIN_RENDER_SCALE_MILLI, max_milli: RENDER_SCALE_UNIT },
        "number 0.25..=1",
        "1.0",
        "How large the 3D view is drawn, as a fraction of the size it is shown at: 1 draws every pixel, the shipped frames byte for byte; a smaller value draws fewer pixels and the presentation stretches them to the window with linear filtering (a softer picture for much less GPU or CPU work; 0.5 is a quarter of the pixels). The 2D interface (shop, credits, menu) is drawn at the full size, so it stays sharp; the ending's fade and its credits backdrop are part of the 3D view. Window and wallpaper. The canvas, the clicks and the simulation do not change. Startup-only.",
        |s| Some(milli_value(s.graphics.render_scale_milli)),
        |s, value, _| {
            s.graphics.render_scale_milli = milli_of(value)?;
            Ok(())
        },
    ),
];
