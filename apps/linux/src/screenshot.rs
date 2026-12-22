//! Screenshots: the area dragged out on a frozen screen, what the keys held at the end ask for,
//! and the image made from it (as on Windows). On X11 the root window holds every monitor; the
//! overlay shows one window per monitor in GTK's logical pixels, so pointer positions are turned
//! into the root window's physical pixels here.

use crate::image::Rgba;
use crate::input::Held;

/// A drag shorter than this (pixels) in either direction is a click, not an area.
pub const MINIMUM_SIDE: i32 = 3;

/// A point on the screen, in physical pixels of the root window.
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

    /// Its size as the overlay shows it beside the selection: `640 × 480`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{} × {}", self.width, self.height)
    }
}

/// One monitor as GTK describes it on X11: its geometry in logical pixels and its scale (the
/// root window's physical pixels per logical pixel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Left edge, logical.
    pub x: i32,
    /// Top edge, logical.
    pub y: i32,
    /// Width, logical.
    pub width: i32,
    /// Height, logical.
    pub height: i32,
    /// Physical pixels per logical pixel, at least 1.
    pub scale: i32,
}

impl Monitor {
    /// Its rectangle in physical pixels of the root window.
    #[must_use]
    pub fn physical(&self) -> Area {
        let scale = self.scale.max(1);
        Area {
            x: self.x * scale,
            y: self.y * scale,
            width: self.width * scale,
            height: self.height * scale,
        }
    }

    /// The root window's physical point under logical point (`x`, `y`) of this monitor's
    /// overlay window.
    #[must_use]
    // Pointer positions are window coordinates, far inside the i32 range once rounded.
    #[allow(clippy::cast_possible_truncation)]
    pub fn to_screen(&self, x: f64, y: f64) -> Point {
        let scale = f64::from(self.scale.max(1));
        let origin = self.physical();
        Point {
            x: origin.x + (x * scale).round() as i32,
            y: origin.y + (y * scale).round() as i32,
        }
    }
}

/// What to do with the chosen area, from the keys held when the mouse button was released (as
/// on Windows, where Ctrl alone reads the text; Linux has no text recognition, so it copies).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Copy it (no key held, or Ctrl).
    Copy,
    /// Pin it to the screen (Shift).
    Pin,
    /// Save it to a file (Alt).
    Save,
    /// Annotate it (Ctrl and Shift).
    Edit,
}

impl Intent {
    /// The intent for the keys held at the end of the drag.
    #[must_use]
    pub fn of(held: Held) -> Self {
        if held.ctrl && held.shift {
            Self::Edit
        } else if held.alt {
            Self::Save
        } else if held.shift {
            Self::Pin
        } else {
            Self::Copy
        }
    }

    /// Its name in the test log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Pin => "pin",
            Self::Save => "save",
            Self::Edit => "edit",
        }
    }
}

/// The screen as captured: top-down BGRA rows (X11's `ZPixmap` of a 24- or 32-bit screen, with
/// the alpha byte made opaque) and where it sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frozen {
    /// The root window's rectangle.
    pub bounds: Area,
    /// Four bytes per pixel, blue first, row by row from the top.
    pub bgra: Vec<u8>,
}

impl Frozen {
    /// The screen from a `GetImage` reply of `width` × `height` pixels; `None` unless it has
    /// 32 bits per pixel (the depth-24 and depth-32 screens every desktop uses) and enough data.
    /// `msb_first` is the server's image byte order (most significant byte first).
    #[must_use]
    pub fn from_x11(
        data: Vec<u8>,
        width: u16,
        height: u16,
        bits_per_pixel: u8,
        msb_first: bool,
    ) -> Option<Self> {
        if bits_per_pixel != 32 || width == 0 || height == 0 {
            return None;
        }
        let size = usize::from(width) * usize::from(height) * 4;
        let mut bgra = data;
        if bgra.len() < size {
            return None;
        }
        bgra.truncate(size);
        for pixel in bgra.chunks_exact_mut(4) {
            if msb_first {
                pixel.reverse();
            }
            pixel[3] = u8::MAX;
        }
        Some(Self {
            bounds: Area {
                x: 0,
                y: 0,
                width: i32::from(width),
                height: i32::from(height),
            },
            bgra,
        })
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };

    fn frozen() -> Frozen {
        // Each pixel's blue byte is its column, green its row; the alpha byte is X11's padding.
        let mut data = Vec::new();
        for y in 0..100u8 {
            for x in 0..200u8 {
                data.extend_from_slice(&[x, y, 7, 0]);
            }
        }
        Frozen::from_x11(data, 200, 100, 32, false).unwrap()
    }

    #[test]
    fn a_drag_in_any_direction_gives_one_area_inside_the_screen() {
        let area = Area::between(Point { x: 150, y: 80 }, Point { x: -50, y: 10 }, SCREEN);
        assert_eq!(
            area,
            Area {
                x: 0,
                y: 10,
                width: 150,
                height: 70
            }
        );
        assert!(area.is_area());
        assert_eq!(area.label(), "150 × 70");
        let click = Area::between(Point { x: 5, y: 5 }, Point { x: 6, y: 7 }, SCREEN);
        assert!(!click.is_area());
    }

    #[test]
    fn x11_images_become_opaque_bgra_and_odd_formats_are_refused() {
        let screen = frozen();
        assert_eq!(screen.bounds, SCREEN);
        assert_eq!(&screen.bgra[..4], &[0, 0, 7, 255]);
        let swapped = Frozen::from_x11(vec![0, 1, 2, 3], 1, 1, 32, true).unwrap();
        assert_eq!(swapped.bgra, [3, 2, 1, 255], "most significant byte first");
        assert_eq!(Frozen::from_x11(vec![0; 6], 1, 1, 16, false), None);
        assert_eq!(Frozen::from_x11(vec![0; 7], 2, 1, 32, false), None, "short");
        assert_eq!(Frozen::from_x11(Vec::new(), 0, 1, 32, false), None);
        let padded = Frozen::from_x11(vec![9; 12], 2, 1, 32, false).unwrap();
        assert_eq!(padded.bgra.len(), 8, "extra data is dropped");
    }

    #[test]
    fn cropping_reads_the_right_pixels_as_opaque_rgba() {
        let image = frozen()
            .crop(Area {
                x: 10,
                y: 20,
                width: 3,
                height: 3,
            })
            .unwrap();
        assert_eq!((image.width, image.height), (3, 3));
        assert_eq!(&image.pixels[..4], &[7, 20, 10, 255]);
        assert_eq!(&image.pixels[4 * 8..], &[7, 22, 12, 255]);
    }

    #[test]
    fn areas_outside_the_screen_or_too_small_are_refused() {
        let screen = frozen();
        for area in [
            Area {
                x: -10,
                y: 0,
                width: 10,
                height: 10,
            },
            Area {
                x: 195,
                y: 0,
                width: 10,
                height: 10,
            },
            Area {
                x: 0,
                y: 95,
                width: 10,
                height: 10,
            },
            Area {
                x: 0,
                y: 0,
                width: 1,
                height: 10,
            },
        ] {
            assert_eq!(screen.crop(area), None, "{area:?}");
        }
    }

    #[test]
    fn keys_held_at_the_end_choose_what_happens() {
        let none = Held::default();
        assert_eq!(Intent::of(none), Intent::Copy);
        assert_eq!(Intent::of(Held { ctrl: true, ..none }), Intent::Copy);
        assert_eq!(
            Intent::of(Held {
                shift: true,
                ..none
            }),
            Intent::Pin
        );
        assert_eq!(Intent::of(Held { alt: true, ..none }), Intent::Save);
        assert_eq!(
            Intent::of(Held {
                ctrl: true,
                shift: true,
                alt: false
            }),
            Intent::Edit
        );
        assert_eq!(Intent::Edit.name(), "edit");
        assert_eq!(Intent::Pin.name(), "pin");
        assert_eq!(Intent::Save.name(), "save");
        assert_eq!(Intent::Copy.name(), "copy");
    }

    #[test]
    fn monitors_map_logical_points_to_physical_ones() {
        let left = Monitor {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
            scale: 1,
        };
        assert_eq!(left.to_screen(10.0, 20.4), Point { x: 10, y: 20 });
        let hidpi = Monitor {
            x: 1280,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 2,
        };
        assert_eq!(
            hidpi.physical(),
            Area {
                x: 2560,
                y: 0,
                width: 3840,
                height: 2160
            }
        );
        assert_eq!(hidpi.to_screen(100.0, 50.25), Point { x: 2760, y: 101 });
        let broken = Monitor { scale: 0, ..left };
        assert_eq!(
            broken.physical(),
            left.physical(),
            "a scale of 0 counts as 1"
        );
    }
}
