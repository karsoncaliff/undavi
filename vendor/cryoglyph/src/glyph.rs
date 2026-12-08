//! Undavi's patch (see PATCHED.md): glyphs placed exactly, and blurred.
//!
//! A glyph is drawn into the atlas at the nearest quarter pixel, as cosmic-text does,
//! and its quad is then moved by what's left (less than an eighth of a pixel) and
//! sampled smoothly, so text that moves slowly glides. Every glyph has a clear border
//! [`PAD`] wide in the atlas, so smooth sampling never reaches another one.

use crate::{CacheKey, FontSystem, SwashCache, SwashContent, SwashImage};
use cosmic_text::{CacheKeyFlags, LayoutGlyph, PhysicalGlyph};
use wgpu::{Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect};

/// The clear border around each glyph in the atlas, in texels.
pub(crate) const PAD: u32 = 1;
/// Blur comes in steps of this much (px), so blurred glyphs can be kept and reused.
const BLUR_STEP: f32 = 0.5;
/// The most it blurs: 16 px.
const MAX_BLUR: u8 = 32;

/// A glyph in an atlas: cosmic-text's key, and how much it's blurred (in steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub(crate) key: CacheKey,
    pub(crate) blur: u8,
}

impl GlyphKey {
    /// For `key`, blurred by `blur` px (a Gaussian's radius; 0 is sharp).
    pub(crate) fn new(key: CacheKey, blur: f32) -> Self {
        let steps = (blur / BLUR_STEP).round().clamp(0.0, f32::from(MAX_BLUR));
        Self {
            key,
            blur: steps as u8,
        }
    }
}

/// Where `glyph` goes, placed exactly: its key and whole pixels as
/// [`LayoutGlyph::physical`] has them (but without hinting, and to a quarter pixel up
/// and down too), and what's left to move it by (px, across and down).
pub(crate) fn place_exactly(
    glyph: &LayoutGlyph,
    offset: (f32, f32),
    scale: f32,
) -> (PhysicalGlyph, [f32; 2]) {
    let x = (glyph.x + glyph.font_size * glyph.x_offset).mul_add(scale, offset.0);
    let y = (glyph.y - glyph.font_size * glyph.y_offset).mul_add(scale, offset.1);
    // The rasterizer's offset is up, as in a font, where the screen's is down: so the
    // key is made for -y, and its whole pixels are turned back.
    let (cache_key, x_int, y_up) = CacheKey::new(
        glyph.font_id,
        glyph.glyph_id,
        glyph.font_size * scale,
        (x, -y),
        glyph.font_weight,
        glyph.cache_key_flags | CacheKeyFlags::DISABLE_HINTING,
    );
    let y_int = -y_up;
    let drawn_x = x_int as f32 + cache_key.x_bin.as_float();
    let drawn_y = y_int as f32 - cache_key.y_bin.as_float();
    (
        PhysicalGlyph {
            cache_key,
            x: x_int,
            y: y_int,
        },
        [x - drawn_x, y - drawn_y],
    )
}

/// The glyph's image, blurred as its key says.
pub(crate) fn image(
    cache: &mut SwashCache,
    font_system: &mut FontSystem,
    key: GlyphKey,
) -> Option<SwashImage> {
    let mut image = cache.get_image_uncached(font_system, key.key)?;
    if key.blur > 0 && image.placement.width > 0 && image.placement.height > 0 {
        blur(&mut image, f32::from(key.blur) * BLUR_STEP);
    }
    Some(image)
}

/// Blur `image` with a Gaussian of `radius` px (two standard deviations), made bigger
/// so none of it is cut off.
fn blur(image: &mut SwashImage, radius: f32) {
    let sigma = (radius / 2.0).max(0.1);
    let reach = (3.0 * sigma).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=2 * reach)
        .map(|k| {
            let d = k as f32 - reach as f32;
            (-(d * d) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);

    let channels = match image.content {
        SwashContent::Color => 4,
        SwashContent::Mask | SwashContent::SubpixelMask => 1,
    };
    let (w, h) = (image.placement.width as usize, image.placement.height as usize);
    let (bw, bh) = (w + 2 * reach, h + 2 * reach);
    // Across, from the image into a wider one...
    let mut across = vec![0f32; bw * h * channels];
    for y in 0..h {
        for x in 0..bw {
            for c in 0..channels {
                let mut sum = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    // The source column: x - reach shifted by the kernel's place.
                    let sx = x + k;
                    if sx >= 2 * reach && sx - 2 * reach < w {
                        let from = (y * w + sx - 2 * reach) * channels + c;
                        sum += weight * f32::from(image.data[from]);
                    }
                }
                across[(y * bw + x) * channels + c] = sum;
            }
        }
    }
    // ...then down, into a taller one.
    let mut out = vec![0u8; bw * bh * channels];
    for y in 0..bh {
        for x in 0..bw {
            for c in 0..channels {
                let mut sum = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let sy = y + k;
                    if sy >= 2 * reach && sy - 2 * reach < h {
                        sum += weight * across[((sy - 2 * reach) * bw + x) * channels + c];
                    }
                }
                out[(y * bw + x) * channels + c] = sum.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    image.data = out;
    image.placement.left -= reach as i32;
    image.placement.top += reach as i32;
    image.placement.width = bw as u32;
    image.placement.height = bh as u32;
}

/// Put a glyph's `image` into an atlas `texture` with its top left at `at`, inside a
/// clear border [`PAD`] wide (its allocation, which is that much bigger all round).
pub(crate) fn upload(queue: &Queue, texture: &Texture, at: (u32, u32), image: &SwashImage, channels: usize) {
    let (w, h) = (image.placement.width as usize, image.placement.height as usize);
    let pad = PAD as usize;
    let (pw, ph) = (w + 2 * pad, h + 2 * pad);
    let mut data = vec![0u8; pw * ph * channels];
    for y in 0..h {
        let from = y * w * channels;
        let to = ((y + pad) * pw + pad) * channels;
        data[to..to + w * channels].copy_from_slice(&image.data[from..from + w * channels]);
    }
    queue.write_texture(
        TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d {
                x: at.0 - PAD,
                y: at.1 - PAD,
                z: 0,
            },
            aspect: TextureAspect::All,
        },
        &data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((pw * channels) as u32),
            rows_per_image: None,
        },
        Extent3d {
            width: pw as u32,
            height: ph as u32,
            depth_or_array_layers: 1,
        },
    );
}
