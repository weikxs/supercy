//! Images pinned to the screen: their zoom and size (as on Windows). GTK reports the wheel in
//! steps (1.0 a notch, positive towards the user) rather than Windows' 120 units a notch.

/// Smallest zoom.
pub const MIN_ZOOM: f32 = 0.1;
/// Largest zoom.
pub const MAX_ZOOM: f32 = 5.0;
/// One notch of the wheel (120 units) zooms by this factor.
const STEP: f32 = 1.1;
/// Units of one wheel notch.
const NOTCH: f32 = 120.0;

/// The zoom after turning the wheel by `delta` units (positive: away from the user, larger).
#[must_use]
pub fn zoomed(zoom: f32, delta: i16) -> f32 {
    let notches = f32::from(delta) / NOTCH;
    (zoom * STEP.powf(notches)).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// GTK's vertical scroll (`dy`, positive towards the user) as wheel units (positive away from
/// the user), so a notch zooms by the same step as on Windows; smooth scrolling gives fractions.
#[must_use]
// Clamped into the i16 range before the conversion.
#[allow(clippy::cast_possible_truncation)]
pub fn wheel_delta(dy: f64) -> i16 {
    (-dy * f64::from(NOTCH))
        .round()
        .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

/// The window size for an image of `width` × `height` pixels at `zoom`, at least 1 × 1.
#[must_use]
// The value is rounded and kept inside the i32 range before the conversion.
#[allow(clippy::cast_possible_truncation)]
pub fn size(width: u32, height: u32, zoom: f32) -> (i32, i32) {
    let side = |pixels: u32| {
        let scaled = (f64::from(pixels) * f64::from(zoom)).round();
        // In range: pixels are at most a few tens of thousands and zoom at most 5.
        if scaled < 1.0 {
            1
        } else {
            scaled.min(f64::from(i32::MAX)) as i32
        }
    };
    (side(width), side(height))
}

/// The new left-top corner so the point under the pointer stays put while zooming from `old`
/// to `new` size; `pointer` is relative to the window's left-top corner.
#[must_use]
pub fn anchored(
    origin: (i32, i32),
    pointer: (i32, i32),
    old: (i32, i32),
    new: (i32, i32),
) -> (i32, i32) {
    let keep = |start: i32, at: i32, before: i32, after: i32| {
        if before <= 0 {
            return start;
        }
        let moved = i64::from(at) * i64::from(after) / i64::from(before);
        start + at - i32::try_from(moved).unwrap_or(at)
    };
    (
        keep(origin.0, pointer.0, old.0, new.0),
        keep(origin.1, pointer.1, old.1, new.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_zooms_in_steps_within_limits() {
        assert!((zoomed(1.0, 120) - 1.1).abs() < 1e-5);
        assert!((zoomed(1.1, -120) - 1.0).abs() < 1e-5);
        assert!((zoomed(4.9, 1200) - MAX_ZOOM).abs() < f32::EPSILON);
        assert!((zoomed(0.11, -1200) - MIN_ZOOM).abs() < f32::EPSILON);
    }

    #[test]
    fn gtk_scrolling_turns_into_wheel_units() {
        assert_eq!(wheel_delta(-1.0), 120, "a notch away from the user");
        assert_eq!(wheel_delta(1.0), -120);
        assert_eq!(wheel_delta(0.25), -30, "smooth scrolling");
        assert_eq!(wheel_delta(1e9), i16::MIN);
        assert!((zoomed(1.0, wheel_delta(-1.0)) - 1.1).abs() < 1e-5);
    }

    #[test]
    fn sizes_scale_and_never_vanish() {
        assert_eq!(size(200, 100, 1.0), (200, 100));
        assert_eq!(size(200, 100, 0.5), (100, 50));
        assert_eq!(size(3, 3, 0.1), (1, 1));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        // Pointer at the middle of a 200-wide window at x 1000: doubling keeps the middle there.
        assert_eq!(
            anchored((1000, 500), (100, 50), (200, 100), (400, 200)),
            (900, 450)
        );
        assert_eq!(anchored((0, 0), (0, 0), (200, 100), (100, 50)), (0, 0));
        assert_eq!(
            anchored((7, 8), (5, 5), (0, 0), (10, 10)),
            (7, 8),
            "no size yet"
        );
    }
}
