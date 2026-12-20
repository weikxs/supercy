//! Images between the Windows clipboard (`CF_DIB` bitmaps) and PNG, which the core stores.

use std::io::Cursor;

/// The size of a `BITMAPINFOHEADER`; newer headers (V4, V5) are longer and start the same way.
const INFO_HEADER: usize = 40;
/// `BI_RGB`: uncompressed pixels.
const BI_RGB: u32 = 0;
/// `BI_BITFIELDS` and `BI_ALPHABITFIELDS`: uncompressed, with channel masks.
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;
/// Images larger than this are not converted (a 8K screen has 33 million pixels).
pub const MAX_PIXELS: u64 = 64_000_000;
/// The largest image a thumbnail is made from while copying (a 5K screen has 14.7 million
/// pixels); larger ones get no thumbnail rather than a long pause.
pub const THUMBNAIL_SOURCE_PIXELS: u64 = 16_000_000;
/// Longer side of the thumbnail stored with an image item, in pixels (as on macOS).
pub const THUMBNAIL_PIXELS: u32 = 160;

/// Decoded straight-alpha RGBA pixels, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Four bytes per pixel.
    pub pixels: Vec<u8>,
}

/// A `CF_DIB` or `CF_DIBV5` bitmap (24 or 32 bits per pixel, uncompressed) as PNG; `None` for
/// other kinds, which the clipboard also offers as PNG when they matter.
#[must_use]
pub fn png_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    encode_png(&rgba_from_dib(dib)?)
}

/// The pixels of a `CF_DIB` or `CF_DIBV5` bitmap.
#[must_use]
pub fn rgba_from_dib(dib: &[u8]) -> Option<Rgba> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = usize::try_from(u32_at(0)?).ok()?;
    let width = i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?);
    let height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    if header < INFO_HEADER || width <= 0 || height == 0 || !matches!(bits, 24 | 32) {
        return None;
    }
    let masked = matches!(compression, BI_BITFIELDS | BI_ALPHABITFIELDS);
    if !(compression == BI_RGB || (masked && bits == 32 && standard_masks(dib)?)) {
        return None;
    }
    let (width, rows) = (width.unsigned_abs(), height.unsigned_abs());
    if u64::from(width) * u64::from(rows) > MAX_PIXELS {
        return None;
    }
    // A plain V3 header is followed by the three masks; V4 and V5 headers hold them inside.
    let masks = match (masked && header == INFO_HEADER, compression) {
        (false, _) => 0,
        (true, BI_ALPHABITFIELDS) => 16,
        (true, _) => 12,
    };
    let colors = usize::try_from(u32_at(32)?).ok()?.checked_mul(4)?;
    let start = header.checked_add(masks)?.checked_add(colors)?;
    let bytes_per_pixel = usize::from(bits / 8);
    let stride = usize::try_from(width)
        .ok()?
        .checked_mul(usize::from(bits))?
        .div_ceil(32)
        * 4;
    let row_count = usize::try_from(rows).ok()?;
    let data = dib.get(start..start.checked_add(stride.checked_mul(row_count)?)?)?;
    let mut pixels = Vec::with_capacity(usize::try_from(width).ok()? * row_count * 4);
    for row in 0..row_count {
        // Positive heights are stored bottom-up.
        let source = if height > 0 { row_count - 1 - row } else { row };
        let line = &data[source * stride..source * stride + stride];
        for pixel in line
            .chunks_exact(bytes_per_pixel)
            .take(usize::try_from(width).ok()?)
        {
            let alpha = if bits == 32 { pixel[3] } else { u8::MAX };
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], alpha]);
        }
    }
    // Most apps leave the fourth byte of BI_RGB pixels at zero: the image is opaque then.
    if bits == 32 && compression == BI_RGB && pixels.chunks_exact(4).all(|p| p[3] == 0) {
        pixels.chunks_exact_mut(4).for_each(|p| p[3] = u8::MAX);
    }
    Some(Rgba {
        width,
        height: rows,
        pixels,
    })
}

/// Whether the channel masks are the usual blue-green-red byte order. They follow a plain
/// header, and sit at the same place inside a V4 or V5 one.
fn standard_masks(dib: &[u8]) -> Option<bool> {
    let mask = |index: usize| -> Option<u32> {
        let at = INFO_HEADER + index * 4;
        Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    Some(mask(0)? == 0x00FF_0000 && mask(1)? == 0x0000_FF00 && mask(2)? == 0x0000_00FF)
}

/// A `CF_DIB` bitmap (32 bits per pixel, bottom-up) of a PNG, for apps that do not read PNG.
#[must_use]
pub fn dib_from_png(png: &[u8]) -> Option<Vec<u8>> {
    let image = decode_png(png)?;
    let width = i32::try_from(image.width).ok()?;
    let height = i32::try_from(image.height).ok()?;
    let size = u32::try_from(image.pixels.len()).ok()?;
    let mut out = Vec::with_capacity(INFO_HEADER + image.pixels.len());
    out.extend_from_slice(&u32::try_from(INFO_HEADER).ok()?.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&BI_RGB.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    let row = usize::try_from(image.width).ok()? * 4;
    for line in image.pixels.chunks_exact(row).rev() {
        for pixel in line.chunks_exact(4) {
            out.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Some(out)
}

/// A small PNG of an image, at most `max_pixels` on its longer side, for the history list.
#[must_use]
pub fn thumbnail(png: &[u8], max_pixels: u32) -> Option<Vec<u8>> {
    let image = decode_png_within(png, THUMBNAIL_SOURCE_PIXELS)?;
    encode_png(&shrink(&image, max_pixels))
}

/// `image` made smaller by averaging, to at most `max_pixels` on its longer side.
#[must_use]
pub fn shrink(image: &Rgba, max_pixels: u32) -> Rgba {
    let longer = image.width.max(image.height);
    if longer <= max_pixels || max_pixels == 0 {
        return image.clone();
    }
    let scale = |side: u32| (u64::from(side) * u64::from(max_pixels) / u64::from(longer)).max(1);
    let (width, height) = (scale(image.width), scale(image.height));
    let mut pixels = Vec::new();
    for y in 0..height {
        let (top, bottom) = span(y, height, image.height);
        for x in 0..width {
            let (left, right) = span(x, width, image.width);
            let mut sum = [0u64; 4];
            for source_y in top..bottom {
                for source_x in left..right {
                    let at = usize::try_from((source_y * u64::from(image.width) + source_x) * 4)
                        .unwrap_or(0);
                    for (total, value) in sum.iter_mut().zip(&image.pixels[at..at + 4]) {
                        *total += u64::from(*value);
                    }
                }
            }
            let count = (bottom - top) * (right - left);
            pixels.extend(
                sum.iter()
                    .map(|total| u8::try_from(total / count).unwrap_or(u8::MAX)),
            );
        }
    }
    Rgba {
        width: u32::try_from(width).unwrap_or(1),
        height: u32::try_from(height).unwrap_or(1),
        pixels,
    }
}

/// The source pixels `[start, end)` that output pixel `index` of `count` covers.
fn span(index: u64, count: u64, source: u32) -> (u64, u64) {
    let source = u64::from(source);
    let start = index * source / count;
    let end = ((index + 1) * source / count).max(start + 1);
    (start, end)
}

/// Decodes a PNG to RGBA; `None` for anything else or above [`MAX_PIXELS`].
#[must_use]
pub fn decode_png(png: &[u8]) -> Option<Rgba> {
    decode_png_within(png, MAX_PIXELS)
}

/// Decodes a PNG of at most `max_pixels` pixels. The size is checked before any pixel memory is
/// taken, since a tiny file can declare a huge image.
#[must_use]
pub fn decode_png_within(png: &[u8], max_pixels: u64) -> Option<Rgba> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let pixels = u64::from(width) * u64::from(height);
    let buffer_bytes = u64::try_from(reader.output_buffer_size()).ok()?;
    if pixels > max_pixels || buffer_bytes > max_pixels.saturating_mul(4) {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let pixels = buffer[..frame.buffer_size()]
        .chunks_exact(channels)
        .flat_map(|pixel| match *pixel {
            [g] => [g, g, g, u8::MAX],
            [g, a] => [g, g, g, a],
            [r, g, b] => [r, g, b, u8::MAX],
            [r, g, b, a] => [r, g, b, a],
            _ => [0; 4],
        })
        .collect();
    Some(Rgba {
        width,
        height,
        pixels,
    })
}

/// Encodes RGBA pixels as PNG.
#[must_use]
pub fn encode_png(image: &Rgba) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.pixels).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bottom-up 2×2 `BI_RGB` bitmap: blue, green on the top row, red, white below.
    fn dib(bits: u16, alpha: u8) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&2i32.to_le_bytes());
        out.extend_from_slice(&2i32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(&[0; 24]);
        let pixel = |b: u8, g: u8, r: u8| -> Vec<u8> {
            if bits == 32 {
                vec![b, g, r, alpha]
            } else {
                vec![b, g, r]
            }
        };
        let pad = if bits == 24 { vec![0, 0] } else { Vec::new() };
        // Bottom row first: red, white.
        out.extend(
            pixel(0, 0, 255)
                .into_iter()
                .chain(pixel(255, 255, 255))
                .chain(pad.clone()),
        );
        out.extend(
            pixel(255, 0, 0)
                .into_iter()
                .chain(pixel(0, 255, 0))
                .chain(pad),
        );
        out
    }

    #[test]
    fn bottom_up_bitmaps_are_read_top_first_and_opaque_when_alpha_is_unused() {
        for bits in [24, 32] {
            let image = rgba_from_dib(&dib(bits, 0)).unwrap();
            assert_eq!((image.width, image.height), (2, 2));
            assert_eq!(
                &image.pixels[..8],
                &[0, 0, 255, 255, 0, 255, 0, 255],
                "{bits} bits"
            );
            assert_eq!(&image.pixels[8..], &[255, 0, 0, 255, 255, 255, 255, 255]);
        }
        let translucent = rgba_from_dib(&dib(32, 128)).unwrap();
        assert_eq!(translucent.pixels[3], 128);
    }

    #[test]
    fn bitmaps_round_trip_through_png() {
        let png = png_from_dib(&dib(32, 0)).unwrap();
        let back = rgba_from_dib(&dib_from_png(&png).unwrap()).unwrap();
        assert_eq!(back, decode_png(&png).unwrap());
    }

    #[test]
    fn unsupported_or_broken_bitmaps_are_refused() {
        let mut eight_bit = dib(32, 0);
        eight_bit[14] = 8;
        assert_eq!(rgba_from_dib(&eight_bit), None);
        let mut compressed = dib(32, 0);
        compressed[16] = 1;
        assert_eq!(rgba_from_dib(&compressed), None);
        assert_eq!(rgba_from_dib(&dib(32, 0)[..50]), None, "pixels cut short");
        assert_eq!(rgba_from_dib(b"tiny"), None);
        assert_eq!(decode_png(b"not a png"), None);
    }

    #[test]
    fn thumbnails_keep_the_aspect_and_average_pixels() {
        let wide = Rgba {
            width: 400,
            height: 100,
            pixels: vec![200; 400 * 100 * 4],
        };
        let small = shrink(&wide, 160);
        assert_eq!((small.width, small.height), (160, 40));
        assert!(small.pixels.iter().all(|&value| value == 200));
        let png = encode_png(&wide).unwrap();
        let thumb = decode_png(&thumbnail(&png, 160).unwrap()).unwrap();
        assert_eq!((thumb.width, thumb.height), (160, 40));
        assert_eq!(shrink(&small, 500), small, "already small enough");
    }

    #[test]
    fn decoding_stops_at_the_pixel_budget_before_taking_memory() {
        let png = encode_png(&Rgba {
            width: 100,
            height: 100,
            pixels: vec![1; 100 * 100 * 4],
        })
        .unwrap();
        assert!(decode_png_within(&png, 10_000).is_some());
        assert_eq!(decode_png_within(&png, 9_999), None);
    }
}
