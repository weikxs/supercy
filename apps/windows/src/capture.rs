//! Screenshots: the area dragged out on a frozen screen, and the image made from it.

use crate::image::{self, Rgba};

/// A drag shorter than this (pixels) in either direction is a click, not an area.
pub const MINIMUM_SIDE: i32 = 3;

/// A point on the screen, in physical pixels of the virtual desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    /// Left to right.
    pub x: i32,
    /// Top to bottom.
    pub y: i32,
}

/// A rectangle with its left-top corner and size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

impl Area {
    /// The rectangle between two corners, in any order, kept inside `bounds`.
    #[must_use]
    pub fn between(start: Point, end: Point, bounds: Area) -> Self {
        let clamp_x = |x: i32| x.clamp(bounds.x, bounds.x + bounds.width);
        let clamp_y = |y: i32| y.clamp(bounds.y, bounds.y + bounds.height);
        let (left, right) = (clamp_x(start.x.min(end.x)), clamp_x(start.x.max(end.x)));
        let (top, bottom) = (clamp_y(start.y.min(end.y)), clamp_y(start.y.max(end.y)));
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    /// Whether it is large enough to be a screenshot, not a click.
    #[must_use]
    pub fn is_area(&self) -> bool {
        self.width >= MINIMUM_SIDE && self.height >= MINIMUM_SIDE
    }
}

/// The screen as captured: top-down BGRA rows (as `GetDIBits` gives them) and where it sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frozen {
    /// The virtual desktop's rectangle (it can start left of or above 0).
    pub bounds: Area,
    /// Four bytes per pixel, blue first, row by row from the top.
    pub bgra: Vec<u8>,
}

impl Frozen {
    /// The pixels of `area` (screen coordinates) as opaque RGBA; `None` outside the screen or
    /// when the data is short.
    #[must_use]
    pub fn crop(&self, area: Area) -> Option<Rgba> {
        if !area.is_area() {
            return None;
        }
        let left = usize::try_from(area.x - self.bounds.x).ok()?;
        let top = usize::try_from(area.y - self.bounds.y).ok()?;
        let width = usize::try_from(area.width).ok()?;
        let height = usize::try_from(area.height).ok()?;
        let stride = usize::try_from(self.bounds.width).ok()? * 4;
        if (left + width) * 4 > stride {
            return None;
        }
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in top..top + height {
            let start = row * stride + left * 4;
            let line = self.bgra.get(start..start + width * 4)?;
            for pixel in line.chunks_exact(4) {
                pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], u8::MAX]);
            }
        }
        Some(Rgba {
            width: u32::try_from(width).ok()?,
            height: u32::try_from(height).ok()?,
            pixels,
        })
    }
}

/// A screenshot as the history keeps it: PNG and its thumbnail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    /// The image.
    pub png: Vec<u8>,
    /// Its small version for the list.
    pub thumbnail: Option<Vec<u8>>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Encodes a cropped area.
#[must_use]
pub fn shot(pixels: &Rgba) -> Option<Shot> {
    let png = image::encode_png(pixels)?;
    let thumbnail = image::encode_png(&image::shrink(pixels, image::THUMBNAIL_PIXELS));
    Some(Shot {
        png,
        thumbnail,
        width: pixels.width,
        height: pixels.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: -100,
        y: 0,
        width: 200,
        height: 100,
    };

    fn frozen() -> Frozen {
        // Each pixel's blue byte is its column, green its row.
        let mut bgra = Vec::new();
        for y in 0..100u8 {
            for x in 0..200u8 {
                bgra.extend_from_slice(&[x, y, 7, 0]);
            }
        }
        Frozen {
            bounds: SCREEN,
            bgra,
        }
    }

    #[test]
    fn a_drag_in_any_direction_gives_one_area_inside_the_screen() {
        let area = Area::between(Point { x: 50, y: 80 }, Point { x: -150, y: 10 }, SCREEN);
        assert_eq!(
            area,
            Area {
                x: -100,
                y: 10,
                width: 150,
                height: 70
            }
        );
        assert!(area.is_area());
        let click = Area::between(Point { x: 5, y: 5 }, Point { x: 6, y: 7 }, SCREEN);
        assert!(!click.is_area());
    }

    #[test]
    fn cropping_reads_the_right_pixels_as_opaque_rgba() {
        let image = frozen()
            .crop(Area {
                x: -90,
                y: 20,
                width: 3,
                height: 2,
            })
            .unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        // Screen x -90 is column 10; row 20.
        assert_eq!(&image.pixels[..4], &[7, 20, 10, 255]);
        assert_eq!(&image.pixels[4 * 5..], &[7, 21, 12, 255]);
    }

    #[test]
    fn areas_outside_the_screen_or_too_small_are_refused() {
        let screen = frozen();
        assert_eq!(
            screen.crop(Area {
                x: -200,
                y: 0,
                width: 10,
                height: 10
            }),
            None
        );
        assert_eq!(
            screen.crop(Area {
                x: 95,
                y: 0,
                width: 10,
                height: 10
            }),
            None
        );
        assert_eq!(
            screen.crop(Area {
                x: 0,
                y: 95,
                width: 10,
                height: 10
            }),
            None
        );
        assert_eq!(
            screen.crop(Area {
                x: 0,
                y: 0,
                width: 1,
                height: 10
            }),
            None
        );
    }

    #[test]
    fn a_shot_has_png_and_a_small_thumbnail() {
        let pixels = frozen()
            .crop(Area {
                x: -100,
                y: 0,
                width: 200,
                height: 100,
            })
            .unwrap();
        let shot = shot(&pixels).unwrap();
        assert_eq!((shot.width, shot.height), (200, 100));
        let thumb = image::decode_png(&shot.thumbnail.unwrap()).unwrap();
        assert_eq!((thumb.width, thumb.height), (160, 80));
        assert_eq!(image::decode_png(&shot.png).unwrap().pixels, pixels.pixels);
    }
}
