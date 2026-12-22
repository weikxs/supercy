//! PNG images: the small thumbnail stored with a copied image, and the tray icon's pixels.

use std::io::Cursor;

/// Images larger than this are not decoded (an 8K screen has 33 million pixels).
pub const MAX_PIXELS: u64 = 64_000_000;
/// The largest image a thumbnail is made from while copying (a 5K screen has 14.7 million
/// pixels); larger ones get no thumbnail rather than a long pause.
pub const THUMBNAIL_SOURCE_PIXELS: u64 = 16_000_000;
/// Longer side of the thumbnail stored with an image item, in pixels (as on macOS and Windows).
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
            pixels.extend(average(image, (left, right), (top, bottom)));
        }
    }
    Rgba {
        width: u32::try_from(width).unwrap_or(1),
        height: u32::try_from(height).unwrap_or(1),
        pixels,
    }
}

/// The average colour of the source pixels in columns `x` and rows `y` (both `[start, end)`).
fn average(image: &Rgba, x: (u64, u64), y: (u64, u64)) -> [u8; 4] {
    let mut sum = [0u64; 4];
    for row in y.0..y.1 {
        for column in x.0..x.1 {
            let at = usize::try_from((row * u64::from(image.width) + column) * 4).unwrap_or(0);
            if let Some(pixel) = image.pixels.get(at..at + 4) {
                for (total, value) in sum.iter_mut().zip(pixel) {
                    *total += u64::from(*value);
                }
            }
        }
    }
    let count = ((y.1 - y.0) * (x.1 - x.0)).max(1);
    sum.map(|total| u8::try_from(total / count).unwrap_or(u8::MAX))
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

/// The pixels as ARGB32 in network byte order, as a `StatusNotifierItem` icon takes them.
#[must_use]
pub fn argb32(image: &Rgba) -> Vec<u8> {
    image
        .pixels
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
        .collect()
}

/// The pixels as cairo's `ARGB32`: premultiplied alpha in native-endian 32-bit words, for
/// drawing the editor's image and the pins.
#[must_use]
pub fn cairo_argb32(image: &Rgba) -> Vec<u8> {
    image
        .pixels
        .chunks_exact(4)
        .flat_map(|pixel| {
            let alpha = u32::from(pixel[3]);
            let premultiply = |channel: u8| (u32::from(channel) * alpha + 127) / 255;
            let word = (alpha << 24)
                | (premultiply(pixel[0]) << 16)
                | (premultiply(pixel[1]) << 8)
                | premultiply(pixel[2]);
            word.to_ne_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_become_premultiplied_words_for_cairo() {
        let image = Rgba {
            width: 2,
            height: 1,
            pixels: vec![255, 128, 0, 255, 200, 100, 50, 0],
        };
        let words: Vec<u32> = cairo_argb32(&image)
            .chunks_exact(4)
            .map(|bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect();
        assert_eq!(words, [0xFFFF_8000, 0]);
        let half = Rgba {
            width: 1,
            height: 1,
            pixels: vec![255, 0, 0, 128],
        };
        assert_eq!(cairo_argb32(&half), 0x8080_0000u32.to_ne_bytes());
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
        assert_eq!(decode_png(b"not a png"), None);
    }

    #[test]
    fn pixels_become_argb_for_the_tray() {
        let image = Rgba {
            width: 1,
            height: 1,
            pixels: vec![1, 2, 3, 4],
        };
        assert_eq!(argb32(&image), [4, 1, 2, 3]);
        let icon = decode_png(include_bytes!("../assets/supercy.png")).unwrap();
        assert_eq!(argb32(&icon).len(), icon.pixels.len());
    }
}
