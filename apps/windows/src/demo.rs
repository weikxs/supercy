//! Demo content for the README screenshots (`supercy --screenshots <folder>`): made-up copies,
//! a picture drawn in code and a few shapes on it. Nothing here comes from the user's data; the
//! screenshot run keeps its history in a temporary folder with an in-memory key.

use std::ffi::OsString;
use std::path::PathBuf;

use cy_ffi::{
    AnnotationCommand, AnnotationPoint, AnnotationRect, AnnotationShapeKind, AnnotationStyle,
    SourceApp,
};

use crate::annotate::COLORS;
use crate::image::Rgba;

/// The hidden command-line flag that renders the screenshots into the folder after it.
pub const FLAG: &str = "--screenshots";

/// One made-up copy: its text and the app it came from.
#[derive(Clone, Copy, Debug)]
pub struct Clip {
    /// The copied text.
    pub text: &'static str,
    /// The app's id.
    pub app_id: &'static str,
    /// The app's name.
    pub app_name: &'static str,
}

impl Clip {
    /// The app the copy came from, as the core records it.
    #[must_use]
    pub fn source(self) -> SourceApp {
        SourceApp {
            bundle_id: self.app_id.to_owned(),
            name: self.app_name.to_owned(),
        }
    }
}

const EDITOR: (&str, &str) = ("com.example.editor", "Demo Editor");
const BROWSER: (&str, &str) = ("com.example.browser", "Demo Browser");
const NOTES: (&str, &str) = ("com.example.notes", "Demo Notes");

const fn clip(text: &'static str, app: (&'static str, &'static str)) -> Clip {
    Clip {
        text,
        app_id: app.0,
        app_name: app.1,
    }
}

/// What is copied, oldest first.
pub const CLIPS: [Clip; 5] = [
    clip("demo@example.com", EDITOR),
    clip(
        "会议纪要：周五下午三点，评审 Supercy 的新版本。\n1. 截图与标注\n2. 拼音搜索\n3. 片段分组",
        NOTES,
    ),
    clip(
        "let greeting = \"Hello from Supercy\";\nprintln!(\"{greeting}\");",
        EDITOR,
    ),
    clip("https://example.com/demo", BROWSER),
    clip("Hello from Supercy", NOTES),
];

/// The picture is copied after this many of the texts.
pub const PICTURE_AFTER: usize = 3;
/// The copied text that is pinned.
pub const PINNED: &str = "demo@example.com";
/// The text selected in the list, so its lines show in the preview.
pub const SELECTED_PREFIX: &str = "会议纪要";
/// A search by the first letters of a Chinese phrase's pinyin (会议纪要).
pub const PINYIN_QUERY: &str = "hyjy";
/// The picture's width in pixels.
pub const PICTURE_WIDTH: u32 = 800;
/// The picture's height in pixels.
pub const PICTURE_HEIGHT: u32 = 480;

/// The folder after [`FLAG`] in the command line (without the program name), if it is there.
#[must_use]
pub fn screenshots_folder<I: IntoIterator<Item = OsString>>(args: I) -> Option<PathBuf> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == FLAG {
            return args.next().map(PathBuf::from);
        }
    }
    None
}

/// A made-up picture: a diagonal gradient with a window-like card (title bar, lines of "text"
/// and a bar chart), drawn pixel by pixel.
#[must_use]
pub fn picture(width: u32, height: u32) -> Rgba {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&pixel(x, y, width, height));
        }
    }
    Rgba {
        width,
        height,
        pixels,
    }
}

const BLUE: [u8; 3] = [69, 115, 242];
const PURPLE: [u8; 3] = [158, 89, 230];
const CORAL: [u8; 3] = [250, 140, 115];
const CARD: [u8; 3] = [248, 248, 250];
const TITLE_BAR: [u8; 3] = [229, 229, 234];
const LINE: [u8; 3] = [200, 200, 206];
const DOTS: [[u8; 3]; 3] = [[255, 95, 87], [255, 189, 46], [40, 201, 64]];
const BARS: [u32; 6] = [35, 60, 45, 80, 55, 70];
const LINES: [u32; 6] = [34, 30, 36, 22, 32, 26];

fn pixel(x: u32, y: u32, width: u32, height: u32) -> [u8; 4] {
    let [red, green, blue] =
        card_pixel(x, y, width, height).unwrap_or_else(|| gradient(x, y, width, height));
    [red, green, blue, 255]
}

/// Blue at the top left, purple in the middle, coral at the bottom right.
fn gradient(x: u32, y: u32, width: u32, height: u32) -> [u8; 3] {
    let span = (width + height).max(2);
    let t = x + y;
    let half = span / 2;
    if t < half {
        mix(BLUE, PURPLE, t, half)
    } else {
        mix(PURPLE, CORAL, t - half, span - half)
    }
}

fn mix(from: [u8; 3], to: [u8; 3], t: u32, span: u32) -> [u8; 3] {
    let channel = |a: u8, b: u8| {
        let value =
            (u32::from(a) * (span - t.min(span)) + u32::from(b) * t.min(span)) / span.max(1);
        u8::try_from(value).unwrap_or(u8::MAX)
    };
    [
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
    ]
}

/// The card's colour at (`x`, `y`), or `None` outside it.
fn card_pixel(x: u32, y: u32, width: u32, height: u32) -> Option<[u8; 3]> {
    let (left, right) = (width / 12, width * 11 / 12);
    let (top, bottom) = (height / 8, height * 7 / 8);
    let radius = 16;
    if x < left || x >= right || y < top || y >= bottom {
        return None;
    }
    let corner_x = if x < left + radius {
        Some(left + radius - x)
    } else {
        (x >= right - radius).then(|| x + radius + 1 - right)
    };
    let corner_y = if y < top + radius {
        Some(top + radius - y)
    } else {
        (y >= bottom - radius).then(|| y + radius + 1 - bottom)
    };
    if let (Some(dx), Some(dy)) = (corner_x, corner_y)
        && dx * dx + dy * dy > radius * radius
    {
        return None;
    }
    let (inner_x, inner_y) = (x - left, y - top);
    let card_width = right - left;
    if inner_y < 28 {
        return Some(title_bar_pixel(inner_x, inner_y));
    }
    // Lines of "text" on the left, a bar chart on the right.
    for (index, length) in LINES.iter().enumerate() {
        let line_top = 56 + 34 * u32::try_from(index).unwrap_or(0);
        if (line_top..line_top + 12).contains(&inner_y)
            && (40..40 + card_width * length / 100).contains(&inner_x)
        {
            return Some(LINE);
        }
    }
    let chart_bottom = bottom - top - 40;
    let chart_height = (bottom - top) / 2;
    for (index, value) in BARS.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(0);
        let bar_left = card_width / 2 + 40 + index * 42;
        let bar_top = chart_bottom - chart_height * value / 100;
        if (bar_left..bar_left + 28).contains(&inner_x)
            && (bar_top..chart_bottom).contains(&inner_y)
        {
            return Some(mix(CARD, BLUE, 4 + index, 10));
        }
    }
    Some(CARD)
}

fn title_bar_pixel(x: u32, y: u32) -> [u8; 3] {
    for (index, color) in DOTS.iter().enumerate() {
        let center_x = 24 + 22 * u32::try_from(index).unwrap_or(0);
        let (dx, dy) = (x.abs_diff(center_x), y.abs_diff(14));
        if dx * dx + dy * dy <= 36 {
            return *color;
        }
    }
    TITLE_BAR
}

/// A few shapes of each kind on the picture (in its pixels, at one pixel per point).
#[must_use]
pub fn shapes() -> Vec<AnnotationCommand> {
    let style = |color: usize, width: f32| AnnotationStyle {
        color: COLORS[color],
        stroke_width: width,
        opacity: 1.0,
    };
    let point = |x: f32, y: f32| AnnotationPoint { x, y };
    let rect = |x: f32, y: f32, width: f32, height: f32| AnnotationRect {
        x,
        y,
        width,
        height,
    };
    let add =
        |kind: AnnotationShapeKind, style: AnnotationStyle| AnnotationCommand::Add { kind, style };
    vec![
        add(
            AnnotationShapeKind::Rect {
                rect: rect(92.0, 100.0, 270.0, 212.0),
                filled: false,
            },
            style(0, 4.0),
        ),
        add(
            AnnotationShapeKind::Step {
                center: point(362.0, 100.0),
                number: 1,
            },
            style(4, 4.0),
        ),
        add(
            AnnotationShapeKind::Arrow {
                from: point(640.0, 50.0),
                to: point(380.0, 140.0),
            },
            style(0, 4.0),
        ),
        add(
            AnnotationShapeKind::Mosaic {
                rect: rect(100.0, 178.0, 180.0, 58.0),
                block: 8,
            },
            style(0, 4.0),
        ),
        add(
            AnnotationShapeKind::Highlighter {
                points: vec![point(100.0, 292.0), point(280.0, 292.0)],
            },
            style(2, 8.0),
        ),
        add(
            AnnotationShapeKind::Step {
                center: point(402.0, 182.0),
                number: 2,
            },
            style(4, 4.0),
        ),
        add(
            AnnotationShapeKind::Text {
                origin: point(420.0, 168.0),
                text: "Hello from Supercy".to_owned(),
                font_size: 24.0,
            },
            style(0, 4.0),
        ),
        add(
            AnnotationShapeKind::Ellipse {
                rect: rect(530.0, 214.0, 100.0, 56.0),
                filled: false,
            },
            style(3, 4.0),
        ),
    ]
}

/// The area from (`left`, `top`) up to (`right`, `bottom`) of a top-down BGRA bitmap `width`
/// pixels wide, as opaque RGBA (a window drawn by Windows has no meaningful alpha). Pixels
/// outside the bitmap come out black.
#[must_use]
pub fn opaque_rgba(
    bgra: &[u8],
    width: u32,
    (left, top, right, bottom): (u32, u32, u32, u32),
) -> Rgba {
    let mut pixels = Vec::new();
    for y in top..bottom {
        for x in left..right {
            let at = usize::try_from((u64::from(y) * u64::from(width) + u64::from(x)) * 4)
                .unwrap_or(usize::MAX);
            match bgra.get(at..at.saturating_add(4)) {
                Some([blue, green, red, _]) => {
                    pixels.extend_from_slice(&[*red, *green, *blue, 255])
                }
                _ => pixels.extend_from_slice(&[0, 0, 0, 255]),
            }
        }
    }
    Rgba {
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_folder_follows_the_flag() {
        assert_eq!(
            screenshots_folder(args(&["--screenshots", "out"])),
            Some(PathBuf::from("out"))
        );
        assert_eq!(
            screenshots_folder(args(&["-x", "--screenshots", "a b"])),
            Some(PathBuf::from("a b"))
        );
        assert_eq!(screenshots_folder(args(&["--screenshots"])), None);
        assert_eq!(screenshots_folder(args(&[])), None);
        assert_eq!(screenshots_folder(args(&["out"])), None);
    }

    #[test]
    fn the_picture_has_a_gradient_and_a_card() {
        let image = picture(PICTURE_WIDTH, PICTURE_HEIGHT);
        assert_eq!(image.pixels.len(), 800 * 480 * 4);
        let at = |x: usize, y: usize| {
            let start = (y * 800 + x) * 4;
            image.pixels[start..start + 4].to_vec()
        };
        assert_eq!(at(0, 0), vec![69, 115, 242, 255]);
        assert_eq!(at(799, 479)[3], 255);
        assert_ne!(at(0, 0), at(799, 479));
        // Inside the card, between the lines and the chart.
        assert_eq!(at(380, 400), vec![248, 248, 250, 255]);
        // The card's corners are round: its very corner shows the gradient.
        assert_ne!(at(66, 60), vec![248, 248, 250, 255]);
        // The first dot of the title bar.
        assert_eq!(at(66 + 24, 60 + 14), vec![255, 95, 87, 255]);
    }

    #[test]
    fn the_shapes_lie_on_the_picture() {
        let shapes = shapes();
        assert_eq!(shapes.len(), 8);
        for shape in &shapes {
            let AnnotationCommand::Add { kind, .. } = shape else {
                panic!("only shapes are added");
            };
            let points = match kind {
                AnnotationShapeKind::Rect { rect, .. }
                | AnnotationShapeKind::Ellipse { rect, .. }
                | AnnotationShapeKind::Mosaic { rect, .. } => vec![
                    point_of(rect.x, rect.y),
                    point_of(rect.x + rect.width, rect.y + rect.height),
                ],
                AnnotationShapeKind::Arrow { from, to } => vec![*from, *to],
                AnnotationShapeKind::Step { center, .. } => vec![*center],
                AnnotationShapeKind::Text { origin, .. } => vec![*origin],
                AnnotationShapeKind::Highlighter { points } => points.clone(),
                other => panic!("unexpected shape {other:?}"),
            };
            for point in points {
                assert!((0.0..=800.0).contains(&point.x) && (0.0..=480.0).contains(&point.y));
            }
        }
    }

    #[test]
    fn a_window_bitmap_is_cropped_to_opaque_rgba() {
        // 3 × 2 pixels, BGRA with a zero alpha, as GDI leaves it.
        let bgra: Vec<u8> = (0..6u8).flat_map(|n| [n, 10 + n, 20 + n, 0]).collect();
        let image = opaque_rgba(&bgra, 3, (1, 0, 3, 2));
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(
            image.pixels,
            vec![
                21, 11, 1, 255, 22, 12, 2, 255, 24, 14, 4, 255, 25, 15, 5, 255
            ]
        );
        let outside = opaque_rgba(&bgra, 3, (2, 1, 4, 2));
        assert_eq!(outside.pixels, vec![25, 15, 5, 255, 0, 0, 0, 255]);
    }

    fn point_of(x: f32, y: f32) -> AnnotationPoint {
        AnnotationPoint { x, y }
    }

    #[test]
    fn copies_name_their_demo_apps() {
        assert!(
            CLIPS
                .iter()
                .all(|clip| clip.app_id.starts_with("com.example."))
        );
        assert_eq!(CLIPS[0].source().name, "Demo Editor");
        assert!(CLIPS.iter().any(|clip| clip.text == PINNED));
        assert!(
            CLIPS
                .iter()
                .any(|clip| clip.text.starts_with(SELECTED_PREFIX))
        );
        assert!(PICTURE_AFTER <= CLIPS.len());
    }
}
