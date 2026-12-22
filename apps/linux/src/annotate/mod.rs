//! The annotation editor's choices and gestures, without any window: the tools and their keys,
//! the palette, what a drag, a stroke or a click becomes, and where the image sits in the
//! window. Positions are base-image pixels; style sizes are points, as the core expects (the
//! same rules as on macOS and Windows; this module follows the Windows shell's `annotate`).
//! `keys` maps the editor's keys, `font` finds a font for text and step numbers.

pub mod font;
pub mod keys;

use cy_ffi::{
    AnnotationColor, AnnotationPoint, AnnotationRect, AnnotationShapeKind, AnnotationStyle,
};

/// A drag shorter than this (pixels) is a click, not a box or a line.
const MINIMUM_DRAG: f32 = 3.0;
/// Stroke points closer than this (pixels) to the previous one are dropped.
const MINIMUM_STEP: f32 = 1.0;
/// Points of one stroke, at most (the core refuses more).
const MAXIMUM_POINTS: usize = 10_000;

/// What a drag or a click draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Select a shape to move or delete it.
    Select,
    /// A rectangle.
    Rect,
    /// An ellipse.
    Ellipse,
    /// A straight line.
    Line,
    /// An arrow.
    Arrow,
    /// A freehand stroke.
    Pen,
    /// A highlighter stroke.
    Highlighter,
    /// Text (click, then type).
    Text,
    /// A numbered circle (click).
    Step,
    /// Pixelation.
    Mosaic,
    /// Blur.
    Blur,
    /// Deletes the shapes it passes over.
    Eraser,
    /// The part of the image to keep.
    Crop,
}

impl Tool {
    /// Every tool, in toolbar order.
    pub const ALL: [Self; 13] = [
        Self::Select,
        Self::Rect,
        Self::Ellipse,
        Self::Line,
        Self::Arrow,
        Self::Pen,
        Self::Highlighter,
        Self::Text,
        Self::Step,
        Self::Mosaic,
        Self::Blur,
        Self::Eraser,
        Self::Crop,
    ];

    /// The key that chooses it (as on macOS).
    #[must_use]
    pub fn key(self) -> char {
        match self {
            Self::Select => 'v',
            Self::Rect => 'r',
            Self::Ellipse => 'o',
            Self::Line => 'l',
            Self::Arrow => 'a',
            Self::Pen => 'p',
            Self::Highlighter => 'h',
            Self::Text => 't',
            Self::Step => 'n',
            Self::Mosaic => 'm',
            Self::Blur => 'b',
            Self::Eraser => 'e',
            Self::Crop => 'c',
        }
    }

    /// The tool of a key, if any.
    #[must_use]
    pub fn from_key(key: char) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tool| tool.key() == key.to_ascii_lowercase())
    }

    /// Whether a drag with it follows the pointer's path (pen, highlighter, eraser) rather than
    /// two corners.
    #[must_use]
    pub fn is_stroke(self) -> bool {
        matches!(self, Self::Pen | Self::Highlighter | Self::Eraser)
    }
}

/// Red, orange, yellow, green, blue, purple, black, white.
pub const COLORS: [AnnotationColor; 8] = [
    color(235, 64, 52),
    color(255, 149, 0),
    color(255, 221, 0),
    color(52, 199, 89),
    color(0, 122, 255),
    color(175, 82, 222),
    color(0, 0, 0),
    color(255, 255, 255),
];

/// Line widths in points; also the strength of mosaic and blur.
pub const WIDTHS: [f32; 3] = [2.0, 4.0, 8.0];

const fn color(r: u8, g: u8, b: u8) -> AnnotationColor {
    AnnotationColor { r, g, b, a: 255 }
}

/// The colour and width in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    color: usize,
    width: usize,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new()
    }
}

impl Palette {
    /// Red, middle width.
    #[must_use]
    pub fn new() -> Self {
        Self { color: 0, width: 1 }
    }

    /// The colour in use.
    #[must_use]
    pub fn color(self) -> AnnotationColor {
        COLORS[self.color % COLORS.len()]
    }

    /// The line width in use.
    #[must_use]
    pub fn width(self) -> f32 {
        WIDTHS[self.width % WIDTHS.len()]
    }

    /// The next colour, round the list.
    #[must_use]
    pub fn next_color(self) -> Self {
        Self {
            color: (self.color + 1) % COLORS.len(),
            ..self
        }
    }

    /// The next width, round the list.
    #[must_use]
    pub fn next_width(self) -> Self {
        Self {
            width: (self.width + 1) % WIDTHS.len(),
            ..self
        }
    }

    /// The style new shapes get.
    #[must_use]
    pub fn style(self) -> AnnotationStyle {
        AnnotationStyle {
            color: self.color(),
            stroke_width: self.width(),
            opacity: 1.0,
        }
    }
}

fn distance(a: AnnotationPoint, b: AnnotationPoint) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// The box between two corners; with `square` its sides are equal, anchored at `start`.
#[must_use]
pub fn box_between(start: AnnotationPoint, end: AnnotationPoint, square: bool) -> AnnotationRect {
    let (mut dx, mut dy) = (end.x - start.x, end.y - start.y);
    if square {
        let side = dx.abs().max(dy.abs());
        dx = side.copysign(dx);
        dy = side.copysign(dy);
    }
    AnnotationRect {
        x: start.x.min(start.x + dx),
        y: start.y.min(start.y + dy),
        width: dx.abs(),
        height: dy.abs(),
    }
}

/// The end of a line from `start`; with `snap` it turns to the nearest multiple of 45°.
#[must_use]
pub fn line_end(start: AnnotationPoint, end: AnnotationPoint, snap: bool) -> AnnotationPoint {
    if !snap {
        return end;
    }
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let length = dx.hypot(dy);
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    AnnotationPoint {
        x: start.x + length * angle.cos(),
        y: start.y + length * angle.sin(),
    }
}

/// A stroke without points too close together, never more than the core accepts.
#[must_use]
pub fn simplified(points: &[AnnotationPoint]) -> Vec<AnnotationPoint> {
    let mut kept: Vec<AnnotationPoint> = Vec::new();
    for &point in points {
        if kept
            .last()
            .is_some_and(|last| distance(*last, point) < MINIMUM_STEP)
        {
            continue;
        }
        kept.push(point);
        if kept.len() == MAXIMUM_POINTS {
            break;
        }
    }
    kept
}

/// Mosaic block size (points) for a strength (the line width).
#[must_use]
pub fn mosaic_block(strength: f32) -> u32 {
    // In range by the clamp: 4 to 64.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let block = (strength * 3.0).round().clamp(4.0, 64.0) as u32;
    block
}

/// Blur radius (points) for a strength.
#[must_use]
pub fn blur_radius(strength: f32) -> f32 {
    (strength * 2.5).clamp(2.0, 50.0)
}

/// The shape a drag makes with `tool`, or `None` when the drag is too short or the tool draws
/// strokes or clicks. `constrain` is Shift: squares, circles and 45° lines.
#[must_use]
pub fn drag_shape(
    tool: Tool,
    start: AnnotationPoint,
    end: AnnotationPoint,
    constrain: bool,
    strength: f32,
) -> Option<AnnotationShapeKind> {
    if distance(start, end) < MINIMUM_DRAG {
        return None;
    }
    let rect = box_between(start, end, constrain);
    let free = box_between(start, end, false);
    match tool {
        Tool::Rect => Some(AnnotationShapeKind::Rect {
            rect,
            filled: false,
        }),
        Tool::Ellipse => Some(AnnotationShapeKind::Ellipse {
            rect,
            filled: false,
        }),
        Tool::Line => Some(AnnotationShapeKind::Line {
            from: start,
            to: line_end(start, end, constrain),
        }),
        Tool::Arrow => Some(AnnotationShapeKind::Arrow {
            from: start,
            to: line_end(start, end, constrain),
        }),
        Tool::Mosaic => Some(AnnotationShapeKind::Mosaic {
            rect: free,
            block: mosaic_block(strength),
        }),
        Tool::Blur => Some(AnnotationShapeKind::Blur {
            rect: free,
            radius: blur_radius(strength),
        }),
        Tool::Pen
        | Tool::Highlighter
        | Tool::Step
        | Tool::Select
        | Tool::Text
        | Tool::Eraser
        | Tool::Crop => None,
    }
}

/// A freehand stroke with the pen or the highlighter, or `None` for other tools or a dot.
#[must_use]
pub fn stroke_shape(tool: Tool, points: &[AnnotationPoint]) -> Option<AnnotationShapeKind> {
    let kept = simplified(points);
    if kept.len() < 2 {
        return None;
    }
    match tool {
        Tool::Pen => Some(AnnotationShapeKind::Pen { points: kept }),
        Tool::Highlighter => Some(AnnotationShapeKind::Highlighter { points: kept }),
        _ => None,
    }
}

/// Radius of the eraser, in points (as on macOS).
pub const ERASER_RADIUS: f32 = 8.0;
/// Size of new text, in points.
pub const TEXT_SIZE: f32 = 20.0;

/// The crop box a drag makes, kept inside the image; `None` when it is too small.
#[must_use]
pub fn crop_box(
    start: AnnotationPoint,
    end: AnnotationPoint,
    width: u32,
    height: u32,
) -> Option<AnnotationRect> {
    let rect = box_between(start, end, false);
    let left = rect.x.max(0.0);
    let top = rect.y.max(0.0);
    // Image sides are far below the range where f32 loses whole pixels.
    #[allow(clippy::cast_precision_loss)]
    let (right, bottom) = (
        (rect.x + rect.width).min(width as f32),
        (rect.y + rect.height).min(height as f32),
    );
    (right - left >= MINIMUM_DRAG && bottom - top >= MINIMUM_DRAG).then_some(AnnotationRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// What a click makes: a numbered circle with the step tool (the core numbers it).
#[must_use]
pub fn click_shape(tool: Tool, point: AnnotationPoint) -> Option<AnnotationShapeKind> {
    (tool == Tool::Step).then_some(AnnotationShapeKind::Step {
        center: point,
        number: 0,
    })
}

/// Where the image sits in the window: shown at `scale` (screen pixels per image pixel) with
/// its left-top corner at (`left`, `top`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Window pixels per image pixel (images are never enlarged past the screen's pixels).
    pub scale: f32,
    /// Left edge on the window.
    pub left: i32,
    /// Top edge on the window.
    pub top: i32,
}

// Window coordinates and image sizes are far below the range where these conversions lose
// anything that matters on screen.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
impl View {
    /// The image fitted and centred into an area of `width` × `height` at (`left`, `top`),
    /// never larger than one image pixel per screen pixel.
    #[must_use]
    pub fn fit(image: (u32, u32), area: (i32, i32, i32, i32)) -> Self {
        Self::fit_scaled(image, area, 1)
    }

    /// As [`View::fit`] in GTK's logical pixels on a screen of `screen_scale` physical pixels
    /// per logical one, where one image pixel takes 1 / `screen_scale` of a window pixel at most.
    #[must_use]
    pub fn fit_scaled(image: (u32, u32), area: (i32, i32, i32, i32), screen_scale: i32) -> Self {
        let (left, top, width, height) = area;
        let (image_width, image_height) = (image.0.max(1) as f32, image.1.max(1) as f32);
        let scale = (width.max(1) as f32 / image_width)
            .min(height.max(1) as f32 / image_height)
            .min(1.0 / screen_scale.max(1) as f32);
        let shown = |side: f32| (side * scale).round() as i32;
        Self {
            scale,
            left: left + (width - shown(image_width)) / 2,
            top: top + (height - shown(image_height)) / 2,
        }
    }

    /// The image point under window point (`x`, `y`).
    #[must_use]
    pub fn to_image(self, x: i32, y: i32) -> AnnotationPoint {
        AnnotationPoint {
            x: (x - self.left) as f32 / self.scale,
            y: (y - self.top) as f32 / self.scale,
        }
    }

    /// The window point of an image point.
    #[must_use]
    pub fn to_window(self, point: AnnotationPoint) -> (i32, i32) {
        (
            self.left + (point.x * self.scale).round() as i32,
            self.top + (point.y * self.scale).round() as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> AnnotationPoint {
        AnnotationPoint { x, y }
    }

    #[test]
    fn keys_choose_tools() {
        assert_eq!(Tool::from_key('R'), Some(Tool::Rect));
        assert_eq!(Tool::from_key('b'), Some(Tool::Blur));
        assert_eq!(Tool::from_key('z'), None);
        for tool in Tool::ALL {
            assert_eq!(Tool::from_key(tool.key()), Some(tool));
        }
    }

    #[test]
    fn drags_make_boxes_lines_and_effects() {
        let rect = box_between(point(50.0, 40.0), point(10.0, 10.0), false);
        assert_eq!(
            rect,
            AnnotationRect {
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 30.0
            }
        );
        let square = box_between(point(10.0, 10.0), point(50.0, 20.0), true);
        assert_eq!(
            square,
            AnnotationRect {
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 40.0
            }
        );
        let snapped = line_end(point(0.0, 0.0), point(10.0, 1.0), true);
        assert!((snapped.y).abs() < 1e-4 && (snapped.x - 10.05).abs() < 0.01);
        assert!(
            drag_shape(Tool::Rect, point(0.0, 0.0), point(1.0, 1.0), false, 4.0).is_none(),
            "a click"
        );
        assert_eq!(
            drag_shape(Tool::Mosaic, point(0.0, 0.0), point(20.0, 20.0), true, 4.0),
            Some(AnnotationShapeKind::Mosaic {
                rect: AnnotationRect {
                    x: 0.0,
                    y: 0.0,
                    width: 20.0,
                    height: 20.0
                },
                block: 12
            })
        );
        assert!(drag_shape(Tool::Pen, point(0.0, 0.0), point(20.0, 20.0), false, 4.0).is_none());
    }

    #[test]
    fn strokes_drop_close_points_and_dots() {
        let points = [point(0.0, 0.0), point(0.5, 0.0), point(5.0, 0.0)];
        assert_eq!(
            stroke_shape(Tool::Pen, &points),
            Some(AnnotationShapeKind::Pen {
                points: vec![point(0.0, 0.0), point(5.0, 0.0)]
            })
        );
        assert_eq!(stroke_shape(Tool::Highlighter, &[point(1.0, 1.0)]), None);
        assert!(click_shape(Tool::Step, point(3.0, 4.0)).is_some());
        assert!(click_shape(Tool::Rect, point(3.0, 4.0)).is_none());
    }

    #[test]
    fn crop_boxes_stay_inside_the_image() {
        assert_eq!(
            crop_box(point(-20.0, -20.0), point(50.0, 60.0), 40, 100),
            Some(AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 60.0
            })
        );
        assert_eq!(crop_box(point(50.0, 50.0), point(80.0, 80.0), 40, 40), None);
        assert!(drag_shape(Tool::Crop, point(0.0, 0.0), point(30.0, 30.0), false, 4.0).is_none());
        assert!(Tool::Eraser.is_stroke() && !Tool::Select.is_stroke());
    }

    #[test]
    fn effect_strengths_stay_in_range() {
        assert_eq!(mosaic_block(1.0), 4);
        assert_eq!(mosaic_block(100.0), 64);
        assert!((blur_radius(8.0) - 20.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_palette_cycles_and_styles() {
        let palette = Palette::new();
        assert_eq!(palette.color(), COLORS[0]);
        assert!((palette.width() - 4.0).abs() < f32::EPSILON);
        let changed = palette.next_color().next_width().next_width();
        assert_eq!(changed.color(), COLORS[1]);
        assert!((changed.width() - 2.0).abs() < f32::EPSILON);
        assert!((changed.style().opacity - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_view_fits_without_enlarging_and_maps_both_ways() {
        let big = View::fit((2000, 1000), (0, 40, 1000, 600));
        assert!((big.scale - 0.5).abs() < f32::EPSILON);
        assert_eq!((big.left, big.top), (0, 90));
        let back = big.to_image(500, 340);
        assert!((back.x - 1000.0).abs() < 0.01 && (back.y - 500.0).abs() < 0.01);
        assert_eq!(big.to_window(point(1000.0, 500.0)), (500, 340));
        let small = View::fit((100, 50), (0, 0, 1000, 600));
        assert!((small.scale - 1.0).abs() < f32::EPSILON, "never enlarged");
        assert_eq!((small.left, small.top), (450, 275));
        let hidpi = View::fit_scaled((100, 50), (0, 0, 1000, 600), 2);
        assert!(
            (hidpi.scale - 0.5).abs() < f32::EPSILON,
            "one image pixel per screen pixel"
        );
        assert_eq!((hidpi.left, hidpi.top), (475, 287));
    }
}
