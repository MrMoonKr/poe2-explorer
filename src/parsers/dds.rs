//! Texture decoding on every core.

use image_dds::error::CreateImageError;
use image_dds::{ImageFormat, Surface};
use rayon::prelude::*;

/// Rows of 4×4 blocks one thread decodes at a time.
const STRIP: usize = 16;
/// Below this many stored bytes, threads cost more than they save.
const SMALL: usize = 64 << 10;

fn in_blocks(format: ImageFormat) -> bool {
    use ImageFormat::*;
    matches!(
        format,
        BC1RgbaUnorm | BC1RgbaUnormSrgb | BC2RgbaUnorm | BC2RgbaUnormSrgb | BC3RgbaUnorm | BC3RgbaUnormSrgb | BC4RUnorm | BC4RSnorm
            | BC5RgUnorm | BC5RgSnorm | BC6hRgbUfloat | BC6hRgbSfloat | BC7RgbaUnorm | BC7RgbaUnormSrgb
    )
}

/// One mip level as RGBA8, the same as `image_dds::image_from_dds` gives.
pub fn image_from_dds(dds: &ddsfile::Dds, mipmap: u32) -> Result<image::RgbaImage, CreateImageError> {
    match Surface::from_dds(dds).ok().and_then(|surface| decode_strips(&surface, mipmap)) {
        Some(image) => Ok(image),
        None => image_dds::image_from_dds(dds, mipmap),
    }
}

/// The level decoded in strips, or `None` where it is not a large flat block-compressed one.
fn decode_strips(surface: &Surface<&[u8]>, mipmap: u32) -> Option<image::RgbaImage> {
    if surface.layers != 1 || surface.depth != 1 || mipmap >= surface.mipmaps || !in_blocks(surface.image_format) {
        return None;
    }
    let stored = surface.get(0, 0, mipmap).filter(|stored| stored.len() >= SMALL)?;
    let (width, height) = ((surface.width >> mipmap).max(1), (surface.height >> mipmap).max(1));
    let rows = height.div_ceil(4) as usize;
    if !stored.len().is_multiple_of(rows) {
        return None;
    }
    let strip_bytes = stored.len() / rows * STRIP;
    let strip_pixels = width as usize * 4 * STRIP * 4;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    pixels
        .par_chunks_mut(strip_pixels)
        .zip(stored.par_chunks(strip_bytes))
        .try_for_each(|(out, data)| {
            let height = (out.len() / (width as usize * 4)) as u32;
            let strip = Surface { width, height, depth: 1, layers: 1, mipmaps: 1, image_format: surface.image_format, data };
            let decoded = strip.decode_rgba8().ok()?;
            (decoded.data.len() == out.len()).then(|| out.copy_from_slice(&decoded.data))
        })?;
    image::RgbaImage::from_raw(width, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_give_the_same_image_as_the_whole() {
        for (width, height) in [(512, 512), (510, 333)] {
            for image_format in [ImageFormat::BC1RgbaUnorm, ImageFormat::BC3RgbaUnormSrgb, ImageFormat::BC5RgUnorm, ImageFormat::BC7RgbaUnorm] {
                let block = if image_format == ImageFormat::BC1RgbaUnorm { 8 } else { 16 };
                let size = |mip: u32| ((width >> mip) as usize).div_ceil(4) * ((height >> mip) as usize).div_ceil(4) * block;
                let mut noise = 1u32;
                let data: Vec<u8> = (0..size(0) + size(1))
                    .map(|_| {
                        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (noise >> 24) as u8
                    })
                    .collect();
                let surface = Surface { width, height, depth: 1, layers: 1, mipmaps: 2, image_format, data: &data[..] };
                let dds = surface.to_dds().unwrap();
                for mip in 0..2 {
                    let whole = image_dds::image_from_dds(&dds, mip).unwrap();
                    assert!(image_from_dds(&dds, mip).unwrap() == whole, "{image_format:?} {width}×{height} mip {mip}");
                    assert_eq!(decode_strips(&surface, mip).is_some(), size(mip) >= SMALL);
                }
            }
        }
    }
}
