//! Pixel effects: mosaic (block average) and blur (three passes of a separable box blur, close
//! to a Gaussian). Both read and write only the pixels inside their own box.

use tiny_skia::Pixmap;

use super::{to_offset, to_pixel};
use crate::geometry::Rect;

/// Box-blur passes; three approximate a Gaussian.
const BLUR_PASSES: usize = 3;

/// A premultiplied RGBA pixel.
type Pixel = [u8; 4];

/// Numerators [`Divider`] divides exactly: below 2^24, which covers every box-blur sum (at most
/// 255 times the window, plus half the window) for windows up to [`MAX_FAST_WINDOW`].
const NUMERATOR_BITS: u32 = 24;
/// The widest window divided by multiplication; wider ones (never reached with the radius limits)
/// use ordinary division.
const MAX_FAST_WINDOW: u32 = 65_535;

/// Rounded division of box-blur sums by a fixed window. A blur divides every channel of every
/// pixel by the same number; one multiplication and a shift replace that division and give the
/// same quotient (Granlund and Montgomery: with `shift = 24 + ceil(log2 d)` and
/// `multiplier = ceil(2^shift / d)`, `n * multiplier >> shift` is `n / d` for every `n < 2^24`).
#[derive(Clone, Copy, Debug)]
struct Divider {
    window: u32,
    /// Below 2^25, so it fits 32 bits; 0 for windows divided the ordinary way.
    multiplier: u32,
    shift: u32,
}

impl Divider {
    fn new(window: u32) -> Self {
        let window = window.max(1);
        let log = u32::BITS - (window - 1).leading_zeros();
        let shift = NUMERATOR_BITS + log;
        let multiplier = if window <= MAX_FAST_WINDOW {
            u32::try_from((1u64 << shift).div_ceil(u64::from(window))).unwrap_or(0)
        } else {
            0
        };
        Self {
            window,
            multiplier,
            shift,
        }
    }

    /// `sum / window`, rounded to the nearest, as one channel.
    fn channel(self, sum: u32) -> u8 {
        let numerator = sum + self.window / 2;
        let quotient = if self.multiplier == 0 {
            numerator / self.window
        } else {
            u32::try_from((u64::from(numerator) * u64::from(self.multiplier)) >> self.shift)
                .unwrap_or(u32::MAX)
        };
        u8::try_from(quotient).unwrap_or(u8::MAX)
    }

    #[cfg(test)]
    fn pixel(self, sum: [u32; 4]) -> Pixel {
        sum.map(|total| self.channel(total))
    }

    /// Every sum of `sums`, divided, into the bytes of `output`. The common case has no branch
    /// in the loop, so it vectorizes.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the quotient is the average of bytes over the window, so at most 255"
    )]
    fn divide_into(self, sums: &[u32], output: &mut [u8]) {
        if self.multiplier == 0 {
            for (byte, &sum) in output.iter_mut().zip(sums) {
                *byte = self.channel(sum);
            }
            return;
        }
        let (half, multiplier, shift) = (self.window / 2, u64::from(self.multiplier), self.shift);
        for (byte, &sum) in output.iter_mut().zip(sums) {
            *byte = ((u64::from(sum + half) * multiplier) >> shift) as u8;
        }
    }
}

/// The part of `canvas` covered by `rect` (in image pixels), as canvas columns and rows.
struct Area {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    /// Where the effect's own grid starts, in canvas columns and rows (may be negative).
    grid_x: i64,
    grid_y: i64,
}

fn area(canvas: &Pixmap, origin: (f32, f32), rect: &Rect) -> Option<Area> {
    let snapped = rect.round_out().offset(-origin.0, -origin.1);
    #[allow(clippy::cast_precision_loss, reason = "canvas sides are at most 16384")]
    let canvas_rect = Rect::new(0.0, 0.0, canvas.width() as f32, canvas.height() as f32);
    let inside = snapped.intersection(&canvas_rect)?;
    let size = |v: f32| usize::try_from(to_pixel(v)).ok();
    Some(Area {
        left: size(inside.x)?,
        top: size(inside.y)?,
        width: size(inside.width)?,
        height: size(inside.height)?,
        grid_x: i64::from(to_offset(snapped.x)),
        grid_y: i64::from(to_offset(snapped.y)),
    })
}

/// Bytes per canvas row.
fn stride(canvas: &Pixmap) -> usize {
    usize::try_from(canvas.width()).unwrap_or(0) * 4
}

/// Copies the pixels of `area` out of the canvas.
fn read(canvas: &Pixmap, area: &Area) -> Vec<Pixel> {
    let stride = stride(canvas);
    let data = canvas.data();
    (area.top..area.top + area.height)
        .flat_map(|row| {
            let start = row * stride + area.left * 4;
            data[start..start + area.width * 4]
                .chunks_exact(4)
                .map(|p| [p[0], p[1], p[2], p[3]])
        })
        .collect()
}

/// Writes `pixels` back into `area`.
fn write(canvas: &mut Pixmap, area: &Area, pixels: &[Pixel]) {
    let stride = stride(canvas);
    let data = canvas.data_mut();
    for (row, line) in pixels.chunks_exact(area.width).enumerate() {
        let start = (area.top + row) * stride + area.left * 4;
        for (target, pixel) in data[start..start + area.width * 4]
            .chunks_exact_mut(4)
            .zip(line)
        {
            target.copy_from_slice(pixel);
        }
    }
}

/// Replaces each `block`-pixel square of `rect` by its average colour. The grid starts at the
/// box's top-left corner, so the result does not depend on the region being rendered.
pub(super) fn mosaic(canvas: &mut Pixmap, origin: (f32, f32), rect: &Rect, block: u32) {
    let Some(area) = area(canvas, origin, rect) else {
        return;
    };
    let mut pixels = read(canvas, &area);
    let block = i64::from(block.max(1));
    let cell = |position: usize, grid: i64| {
        (i64::try_from(position).unwrap_or(0) - grid).div_euclid(block)
    };
    let columns: Vec<i64> = (0..area.width)
        .map(|x| cell(area.left + x, area.grid_x))
        .collect();
    let rows: Vec<i64> = (0..area.height)
        .map(|y| cell(area.top + y, area.grid_y))
        .collect();
    let mut start_y = 0;
    while start_y < area.height {
        let end_y = (start_y..area.height)
            .find(|y| rows[*y] != rows[start_y])
            .unwrap_or(area.height);
        let mut start_x = 0;
        while start_x < area.width {
            let end_x = (start_x..area.width)
                .find(|x| columns[*x] != columns[start_x])
                .unwrap_or(area.width);
            fill_average(&mut pixels, area.width, (start_x, end_x), (start_y, end_y));
            start_x = end_x;
        }
        start_y = end_y;
    }
    write(canvas, &area, &pixels);
}

fn fill_average(pixels: &mut [Pixel], width: usize, xs: (usize, usize), ys: (usize, usize)) {
    let mut sum = [0u64; 4];
    for y in ys.0..ys.1 {
        for pixel in &pixels[y * width + xs.0..y * width + xs.1] {
            for (total, channel) in sum.iter_mut().zip(pixel) {
                *total += u64::from(*channel);
            }
        }
    }
    let count = u64::try_from((xs.1 - xs.0) * (ys.1 - ys.0))
        .unwrap_or(1)
        .max(1);
    let average = sum.map(|total| u8::try_from((total + count / 2) / count).unwrap_or(u8::MAX));
    for y in ys.0..ys.1 {
        pixels[y * width + xs.0..y * width + xs.1].fill(average);
    }
}

/// Blurs `rect` with radius `radius` pixels; pixels outside the box are never read.
pub(super) fn blur(canvas: &mut Pixmap, origin: (f32, f32), rect: &Rect, radius: u32) {
    let Some(area) = area(canvas, origin, rect) else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }
    let radius = usize::try_from(radius).unwrap_or(usize::MAX);
    let mut pixels = read(canvas, &area);
    let mut scratch = Vec::new();
    for _ in 0..BLUR_PASSES {
        // Across the rows: the rows of the transposed area are the columns here, and blurring
        // whole rows at a time is the fast, vectorizable direction.
        transpose(&pixels, area.width, &mut scratch);
        box_blur_columns(&scratch, area.height, radius, &mut pixels);
        transpose(&pixels, area.height, &mut scratch);
        // Down the columns.
        box_blur_columns(&scratch, area.width, radius, &mut pixels);
    }
    write(canvas, &area, &pixels);
}

/// Side of the square tiles [`transpose`] copies, so both sides stay in the cache.
const TRANSPOSE_TILE: usize = 32;

/// `pixels` (rows `width` long) with rows and columns swapped, into `out`.
fn transpose(pixels: &[Pixel], width: usize, out: &mut Vec<Pixel>) {
    out.clear();
    out.resize(pixels.len(), [0; 4]);
    if width == 0 {
        return;
    }
    let height = pixels.len() / width;
    for top in (0..height).step_by(TRANSPOSE_TILE) {
        for left in (0..width).step_by(TRANSPOSE_TILE) {
            for y in top..(top + TRANSPOSE_TILE).min(height) {
                for x in left..(left + TRANSPOSE_TILE).min(width) {
                    out[x * height + y] = pixels[y * width + x];
                }
            }
        }
    }
}

/// One box-blur pass down every column of the `width`-wide `pixels` into `out`, row by row (all
/// columns at once, so memory is read in order). The same sums as [`box_blur`] on each column.
/// Works on the channels as one flat run of bytes, adding the row entering the window and taking
/// away the row leaving it in one loop, so the compiler can use vector instructions.
fn box_blur_columns(pixels: &[Pixel], width: usize, radius: usize, out: &mut Vec<Pixel>) {
    out.clear();
    if width == 0 || pixels.len() < width {
        return;
    }
    let height = pixels.len() / width;
    let line = width * 4;
    let flat = pixels.as_flattened();
    let row = |i: isize| {
        let y = usize::try_from(i).unwrap_or(0).min(height - 1);
        &flat[y * line..(y + 1) * line]
    };
    let r = isize::try_from(radius).unwrap_or(isize::MAX);
    let divider = Divider::new(u32::try_from(2 * radius + 1).unwrap_or(u32::MAX));
    let mut sums = vec![0u32; line];
    for i in -r..=r {
        for (sum, &channel) in sums.iter_mut().zip(row(i)) {
            *sum += u32::from(channel);
        }
    }
    out.resize(height * width, [0; 4]);
    let target = out.as_flattened_mut();
    for (i, output) in (0..).zip(target.chunks_exact_mut(line)) {
        divider.divide_into(&sums, output);
        let (entering, leaving) = (row(i + r + 1), row(i - r));
        for ((sum, &plus), &minus) in sums.iter_mut().zip(entering).zip(leaving) {
            *sum = *sum + u32::from(plus) - u32::from(minus);
        }
    }
}

/// One box-blur pass over `line` into `out`, repeating the edge pixels beyond the ends: the
/// reference the faster whole-row passes are tested against.
#[cfg(test)]
fn box_blur(line: &[Pixel], radius: usize, out: &mut Vec<Pixel>) {
    out.clear();
    let len = line.len();
    let at = |i: isize| line[usize::try_from(i).unwrap_or(0).min(len - 1)];
    let r = isize::try_from(radius).unwrap_or(isize::MAX);
    let divider = Divider::new(u32::try_from(2 * radius + 1).unwrap_or(u32::MAX));
    let mut sum = [0u32; 4];
    for i in -r..=r {
        add(&mut sum, at(i), true);
    }
    for i in 0..isize::try_from(len).unwrap_or(isize::MAX) {
        out.push(divider.pixel(sum));
        add(&mut sum, at(i + r + 1), true);
        add(&mut sum, at(i - r), false);
    }
}

#[cfg(test)]
fn add(sum: &mut [u32; 4], pixel: Pixel, plus: bool) {
    for (total, channel) in sum.iter_mut().zip(pixel) {
        if plus {
            *total += u32::from(channel);
        } else {
            *total -= u32::from(channel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(width: u32, height: u32, pixel: impl Fn(u32, u32) -> Pixel) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        for y in 0..height {
            for x in 0..width {
                let start = usize::try_from((y * width + x) * 4).unwrap();
                pixmap.data_mut()[start..start + 4].copy_from_slice(&pixel(x, y));
            }
        }
        pixmap
    }

    fn at(pixmap: &Pixmap, x: u32, y: u32) -> Pixel {
        let start = usize::try_from((y * pixmap.width() + x) * 4).unwrap();
        let d = &pixmap.data()[start..start + 4];
        [d[0], d[1], d[2], d[3]]
    }

    #[test]
    fn mosaic_averages_blocks_inside_the_box_only() {
        let mut pixmap = canvas(8, 4, |x, _| {
            if x.is_multiple_of(2) {
                [0, 0, 0, 255]
            } else {
                [200, 100, 50, 255]
            }
        });
        mosaic(&mut pixmap, (0.0, 0.0), &Rect::new(0.0, 0.0, 4.0, 4.0), 2);
        assert_eq!(at(&pixmap, 0, 0), [100, 50, 25, 255]);
        assert_eq!(at(&pixmap, 3, 3), [100, 50, 25, 255]);
        assert_eq!(
            at(&pixmap, 4, 0),
            [0, 0, 0, 255],
            "outside the box is untouched"
        );
        assert_eq!(at(&pixmap, 5, 0), [200, 100, 50, 255]);
    }

    #[test]
    fn mosaic_grid_follows_the_box_not_the_canvas() {
        let mut whole = canvas(6, 1, |x, _| [u8::try_from(x * 10).unwrap(), 0, 0, 255]);
        mosaic(&mut whole, (0.0, 0.0), &Rect::new(1.0, 0.0, 4.0, 1.0), 2);
        let mut shifted = canvas(4, 1, |x, _| {
            [u8::try_from((x + 2) * 10).unwrap(), 0, 0, 255]
        });
        mosaic(&mut shifted, (2.0, 0.0), &Rect::new(1.0, 0.0, 4.0, 1.0), 2);
        assert_eq!(at(&whole, 3, 0), at(&shifted, 1, 0));
        assert_eq!(at(&whole, 1, 0), [15, 0, 0, 255]);
    }

    #[test]
    fn blur_smooths_and_keeps_flat_areas() {
        let mut flat = canvas(6, 6, |_, _| [40, 80, 120, 255]);
        blur(&mut flat, (0.0, 0.0), &Rect::new(0.0, 0.0, 6.0, 6.0), 2);
        assert_eq!(at(&flat, 3, 3), [40, 80, 120, 255]);
        let mut edge = canvas(8, 1, |x, _| {
            if x < 4 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        blur(&mut edge, (0.0, 0.0), &Rect::new(0.0, 0.0, 8.0, 1.0), 1);
        let middle = at(&edge, 4, 0)[0];
        assert!(middle > 100 && middle < 255, "{middle}");
        assert_eq!(at(&edge, 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn the_divider_matches_rounded_division_for_every_blur_sum() {
        let windows = (1..=301).chain([511, 1023, 4095, 32_767, MAX_FAST_WINDOW]);
        for window in windows {
            let divider = Divider::new(window);
            let largest = 255 * window;
            let step = (largest / 20_000).max(1);
            let sums = (0..=largest)
                .step_by(usize::try_from(step).unwrap())
                .chain([largest]);
            for sum in sums {
                let expected = u8::try_from((sum + window / 2) / window).unwrap_or(u8::MAX);
                assert_eq!(divider.channel(sum), expected, "window {window}, sum {sum}");
            }
        }
    }

    #[test]
    fn the_divider_is_exact_for_every_sum_of_small_windows() {
        for window in 1..=65 {
            let divider = Divider::new(window);
            for sum in 0..=255 * window {
                assert_eq!(
                    u32::from(divider.channel(sum)),
                    (sum + window / 2) / window,
                    "window {window}, sum {sum}"
                );
            }
        }
    }

    #[test]
    fn very_wide_windows_fall_back_to_division() {
        let window = MAX_FAST_WINDOW + 2;
        let divider = Divider::new(window);
        assert_eq!(divider.multiplier, 0);
        assert_eq!(divider.channel(255 * window), 255);
        assert_eq!(divider.channel(window / 2 - 1), 0);
        assert_eq!(Divider::new(0).channel(7), 7, "a zero window counts as one");
    }

    /// The blur as first written: every row on its own, then every column, three times.
    fn reference_blur(pixels: &[Pixel], width: usize, radius: usize) -> Vec<Pixel> {
        let mut pixels = pixels.to_vec();
        let mut out = Vec::new();
        let mut columns = Vec::new();
        for _ in 0..BLUR_PASSES {
            for row in pixels.chunks_exact_mut(width) {
                box_blur(row, radius, &mut out);
                row.copy_from_slice(&out);
            }
            box_blur_columns(&pixels, width, radius, &mut columns);
            std::mem::swap(&mut pixels, &mut columns);
        }
        pixels
    }

    #[test]
    fn the_blur_gives_the_same_pixels_as_row_by_row() {
        for (width, height) in [(1, 1), (1, 9), (9, 1), (33, 7), (70, 45)] {
            let image = canvas(width, height, |x, y| {
                let v = u8::try_from((x * 31 + y * 17 + x * y) % 256).unwrap();
                [v / 2, v, 255 - v, 255]
            });
            let w = usize::try_from(width).unwrap();
            let before: Vec<Pixel> = image
                .data()
                .chunks_exact(4)
                .map(|p| [p[0], p[1], p[2], p[3]])
                .collect();
            for radius in [1, 3, 16] {
                let mut blurred = image.clone();
                #[allow(clippy::cast_precision_loss, reason = "small test sizes")]
                let rect = Rect::new(0.0, 0.0, width as f32, height as f32);
                blur(
                    &mut blurred,
                    (0.0, 0.0),
                    &rect,
                    u32::try_from(radius).unwrap(),
                );
                let got: Vec<Pixel> = blurred
                    .data()
                    .chunks_exact(4)
                    .map(|p| [p[0], p[1], p[2], p[3]])
                    .collect();
                assert_eq!(
                    got,
                    reference_blur(&before, w, radius),
                    "{width}x{height}, radius {radius}"
                );
            }
        }
    }

    #[test]
    fn transposing_twice_gives_the_pixels_back() {
        let (width, height) = (45, 70);
        let pixels: Vec<Pixel> = (0..width * height)
            .map(|i| {
                let v = u8::try_from(i % 251).unwrap();
                [v, v, v, 255]
            })
            .collect();
        let mut once = Vec::new();
        transpose(&pixels, width, &mut once);
        assert_eq!(
            once[height], pixels[1],
            "the second column starts at the second pixel"
        );
        let mut twice = Vec::new();
        transpose(&once, height, &mut twice);
        assert_eq!(twice, pixels);
    }

    #[test]
    fn columns_blur_like_each_column_on_its_own() {
        let (width, height) = (7, 5);
        let pixels: Vec<Pixel> = (0..width * height)
            .map(|i| {
                let v = u8::try_from((i * 37 + 11) % 256).unwrap_or(0);
                [v, v / 2, 255 - v, 255]
            })
            .collect();
        for radius in [0, 1, 2, 9] {
            let mut together = Vec::new();
            box_blur_columns(&pixels, width, radius, &mut together);
            let mut out = Vec::new();
            for x in 0..width {
                let column: Vec<Pixel> = (0..height).map(|y| pixels[y * width + x]).collect();
                box_blur(&column, radius, &mut out);
                for (y, pixel) in out.iter().enumerate() {
                    assert_eq!(
                        together[y * width + x],
                        *pixel,
                        "radius {radius}, x {x}, y {y}"
                    );
                }
            }
        }
        let mut empty = vec![[1, 2, 3, 4]];
        box_blur_columns(&[], 0, 3, &mut empty);
        assert!(empty.is_empty());
    }

    #[test]
    fn effects_outside_the_canvas_do_nothing() {
        let mut pixmap = canvas(2, 2, |_, _| [1, 2, 3, 255]);
        let before = pixmap.clone();
        mosaic(&mut pixmap, (0.0, 0.0), &Rect::new(10.0, 10.0, 4.0, 4.0), 2);
        blur(&mut pixmap, (0.0, 0.0), &Rect::new(10.0, 10.0, 4.0, 4.0), 2);
        assert_eq!(pixmap, before);
        let mut single = vec![];
        box_blur(&[[9, 9, 9, 9]], 5, &mut single);
        assert_eq!(single, [[9, 9, 9, 9]]);
    }
}
