//! The arithmetic of repainting: which part of a window a change touches, and the pixel order
//! 32-bit GDI bitmaps use. Plain integers and bytes, so it is tested on every platform; `win`
//! hands the results to Windows.

/// A rectangle on a window in pixels; `right` and `bottom` are exclusive, as in a Win32 `RECT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The first column inside.
    pub left: i32,
    /// The first row inside.
    pub top: i32,
    /// The first column past the right edge.
    pub right: i32,
    /// The first row past the bottom edge.
    pub bottom: i32,
}

impl Bounds {
    /// The smallest rectangle holding both points, given in any order, their pixels included.
    #[must_use]
    pub fn between(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            left: a.0.min(b.0),
            top: a.1.min(b.1),
            right: a.0.max(b.0).saturating_add(1),
            bottom: a.1.max(b.1).saturating_add(1),
        }
    }

    /// The smallest rectangle holding every point; `None` without points.
    #[must_use]
    pub fn around(points: impl IntoIterator<Item = (i32, i32)>) -> Option<Self> {
        points
            .into_iter()
            .map(|point| Self::between(point, point))
            .reduce(Self::union)
    }

    /// The smallest rectangle holding both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Grown by `by` pixels on every side (a pen's width drawn over the edges).
    #[must_use]
    pub fn inflate(self, by: i32) -> Self {
        Self {
            left: self.left.saturating_sub(by),
            top: self.top.saturating_sub(by),
            right: self.right.saturating_add(by),
            bottom: self.bottom.saturating_add(by),
        }
    }

    /// Whether it holds no pixel.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

/// What a change touches: where something was drawn before it and where it is drawn after it.
#[must_use]
pub fn changed(before: Option<Bounds>, after: Option<Bounds>) -> Option<Bounds> {
    match (before, after) {
        (Some(before), Some(after)) => Some(before.union(after)),
        (one, other) => one.or(other),
    }
    .filter(|bounds| !bounds.is_empty())
}

/// Turns RGBA pixels into BGRA in place, the order of 32-bit GDI bitmaps; bytes past the last
/// whole pixel are left alone.
pub fn rgba_to_bgra(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_orders_the_corners_and_includes_both_pixels() {
        let bounds = Bounds::between((10, 20), (4, 2));

        assert_eq!(
            bounds,
            Bounds {
                left: 4,
                top: 2,
                right: 11,
                bottom: 21
            }
        );
    }

    #[test]
    fn a_single_point_is_one_pixel() {
        let bounds = Bounds::between((3, 3), (3, 3));

        assert_eq!(
            (bounds.right - bounds.left, bounds.bottom - bounds.top),
            (1, 1)
        );
        assert!(!bounds.is_empty());
    }

    #[test]
    fn around_holds_every_point() {
        let bounds = Bounds::around([(5, 5), (-2, 9), (7, -1)]);

        assert_eq!(
            bounds,
            Some(Bounds {
                left: -2,
                top: -1,
                right: 8,
                bottom: 10
            })
        );
    }

    #[test]
    fn around_nothing_is_none() {
        assert_eq!(Bounds::around(Vec::new()), None);
    }

    #[test]
    fn union_holds_both() {
        let a = Bounds::between((0, 0), (2, 2));
        let b = Bounds::between((5, -3), (6, 1));

        assert_eq!(
            a.union(b),
            Bounds {
                left: 0,
                top: -3,
                right: 7,
                bottom: 3
            }
        );
    }

    #[test]
    fn inflate_grows_every_side_without_overflowing() {
        let grown = Bounds::between((0, 0), (1, 1)).inflate(3);
        let huge = Bounds {
            left: i32::MIN,
            top: i32::MIN,
            right: i32::MAX,
            bottom: i32::MAX,
        }
        .inflate(5);

        assert_eq!(
            grown,
            Bounds {
                left: -3,
                top: -3,
                right: 5,
                bottom: 5
            }
        );
        assert_eq!(huge.left, i32::MIN);
        assert_eq!(huge.right, i32::MAX);
    }

    #[test]
    fn empty_when_an_edge_is_not_past_the_other() {
        let flat = Bounds {
            left: 4,
            top: 0,
            right: 4,
            bottom: 10,
        };

        assert!(flat.is_empty());
    }

    #[test]
    fn changed_is_the_union_of_old_and_new() {
        let old = Bounds::between((0, 0), (10, 10));
        let new = Bounds::between((5, 5), (20, 8));

        assert_eq!(changed(Some(old), Some(new)), Some(old.union(new)));
    }

    #[test]
    fn changed_takes_whichever_side_exists() {
        let only = Bounds::between((1, 1), (2, 2));

        assert_eq!(changed(Some(only), None), Some(only));
        assert_eq!(changed(None, Some(only)), Some(only));
        assert_eq!(changed(None, None), None);
    }

    #[test]
    fn changed_drops_an_empty_area() {
        let empty = Bounds {
            left: 3,
            top: 3,
            right: 3,
            bottom: 3,
        };

        assert_eq!(changed(Some(empty), None), None);
    }

    #[test]
    fn swaps_red_and_blue_in_every_pixel() {
        let mut pixels = vec![1, 2, 3, 4, 5, 6, 7, 8];

        rgba_to_bgra(&mut pixels);

        assert_eq!(pixels, vec![3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn leaves_a_partial_pixel_alone() {
        let mut pixels = vec![1, 2, 3, 4, 9, 9];

        rgba_to_bgra(&mut pixels);

        assert_eq!(pixels, vec![3, 2, 1, 4, 9, 9]);
    }
}
