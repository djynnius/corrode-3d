//! Putting a rendered shot next to the picture it is meant to match.

use corrode_core::frame::Frame;

use crate::burnin;

/// How a reference of another shape is made to fit the render's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// All of the reference, with bars where the shapes differ.
    #[default]
    Contain,
    /// The reference fills the picture, losing its edges where the shapes
    /// differ.
    Cover,
    /// The reference is squeezed to the picture's shape.
    Stretch,
}

/// A reference picture made the size of a render.
pub fn fitted(reference: &Frame, width: u32, height: u32, fit: Fit) -> Frame {
    if reference.width == 0 || reference.height == 0 {
        return Frame::filled(width, height, [0, 0, 0]);
    }
    let wider = u64::from(reference.width) * u64::from(height)
        > u64::from(width) * u64::from(reference.height);
    let scaled = |side: u32, from: u32, to: u32| {
        ((u64::from(side) * u64::from(to) + u64::from(from) / 2) / u64::from(from)).max(1) as u32
    };
    match fit {
        Fit::Stretch => reference.resized(width, height),
        Fit::Contain => {
            let (w, h) = if wider {
                (
                    width,
                    scaled(reference.height, reference.width, width).min(height),
                )
            } else {
                (
                    scaled(reference.width, reference.height, height).min(width),
                    height,
                )
            };
            let mut out = Frame::filled(width, height, [0, 0, 0]);
            out.paste(&reference.resized(w, h), (width - w) / 2, (height - h) / 2);
            out
        }
        Fit::Cover => {
            let (w, h) = if wider {
                (
                    scaled(reference.width, reference.height, height).max(width),
                    height,
                )
            } else {
                (
                    width,
                    scaled(reference.height, reference.width, width).max(height),
                )
            };
            reference
                .resized(w, h)
                .cropped((w - width) / 2, (h - height) / 2, width, height)
        }
    }
}

/// The two pictures next to each other, each with its name on it. Both
/// must be the same size.
pub fn side_by_side(render: &Frame, reference: &Frame) -> Frame {
    let gap = (render.width / 100).max(2);
    let mut out = Frame::filled(render.width * 2 + gap, render.height, [0, 0, 0]);
    out.paste(render, 0, 0);
    out.paste(reference, render.width + gap, 0);
    let scale = (render.height / 160).max(1);
    for (text, x) in [("RENDER", 0), ("REFERENCE", render.width + gap)] {
        label(&mut out, i64::from(x), 0, scale, text);
    }
    out
}

/// Text on a dark plate, so that it reads on any picture.
fn label(frame: &mut Frame, x: i64, y: i64, scale: u32, text: &str) {
    let margin = i64::from(2 * scale);
    let width = i64::from(burnin::text_width(text, scale)) + 2 * margin;
    let height = i64::from(7 * scale) + 2 * margin;
    for row in y.max(0)..(y + height).min(i64::from(frame.height)) {
        for column in x.max(0)..(x + width).min(i64::from(frame.width)) {
            let at = (row as usize * frame.width as usize + column as usize) * 4;
            for channel in 0..3 {
                frame.rgba[at + channel] /= 4;
            }
        }
    }
    burnin::draw_text(frame, x + margin, y + margin, scale, text, [235, 235, 235]);
}

/// The reference laid over the render. At an opacity of 0 only the render
/// shows, at 1 only the reference.
pub fn overlay(render: &Frame, reference: &Frame, opacity: f32) -> Frame {
    let opacity = opacity.clamp(0.0, 1.0);
    let mut out = render.clone();
    for (pixel, other) in out.rgba.iter_mut().zip(&reference.rgba) {
        *pixel = (f32::from(*pixel) * (1.0 - opacity) + f32::from(*other) * opacity).round() as u8;
    }
    for alpha in out.rgba.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    out
}

/// Where the two differ: black where they are the same, brighter the
/// further apart they are.
pub fn difference(render: &Frame, reference: &Frame) -> Frame {
    let mut out = render.clone();
    for (pixel, other) in out.rgba.iter_mut().zip(&reference.rgba) {
        *pixel = pixel.abs_diff(*other);
    }
    for alpha in out.rgba.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    out
}

fn brightness(frame: &Frame) -> Vec<f64> {
    frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])) / 255.0
        })
        .collect()
}

/// How far apart two pictures of the same size are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    /// Mean difference in brightness, from 0 (the same) to 1.
    pub mean_difference: f64,
    /// Root of the mean squared difference in brightness, which weighs
    /// large differences more.
    pub rms_difference: f64,
    /// How well the outlines line up, whatever the shading: 1 when edges
    /// fall in the same places, about 0 when they have nothing to do with
    /// each other. This is the one to watch when matching a drawing.
    pub outline_match: f64,
}

/// How strongly brightness changes at each point of a small copy of a
/// picture.
fn outlines(frame: &Frame) -> Vec<f64> {
    const WIDTH: u32 = 96;
    let height = (u64::from(frame.height) * u64::from(WIDTH) / u64::from(frame.width.max(1)))
        .clamp(8, 512) as u32;
    let small = brightness(&frame.resized(WIDTH, height));
    let (w, h) = (WIDTH as usize, height as usize);
    let at = |x: usize, y: usize| small[y * w + x];
    let mut edges = Vec::with_capacity((w - 2) * (h - 2));
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let across = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1);
            let down = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1);
            edges.push(across.hypot(down));
        }
    }
    edges
}

/// Measure how alike two pictures of the same size are.
pub fn likeness(render: &Frame, reference: &Frame) -> Likeness {
    let (a, b) = (brightness(render), brightness(reference));
    let count = a.len().max(1) as f64;
    let mean_difference = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f64>() / count;
    let rms_difference =
        (a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / count).sqrt();

    let (a, b) = (outlines(render), outlines(reference));
    let count = a.len().max(1) as f64;
    let (mean_a, mean_b) = (a.iter().sum::<f64>() / count, b.iter().sum::<f64>() / count);
    let mut together = 0.0;
    let (mut spread_a, mut spread_b) = (0.0, 0.0);
    for (a, b) in a.iter().zip(&b) {
        together += (a - mean_a) * (b - mean_b);
        spread_a += (a - mean_a).powi(2);
        spread_b += (b - mean_b).powi(2);
    }
    let spread = (spread_a * spread_b).sqrt();
    Likeness {
        mean_difference,
        rms_difference,
        outline_match: if spread > 1e-12 {
            together / spread
        } else {
            0.0
        },
    }
}

/// Pictures laid out in rows on one sheet, each with a caption on it,
/// such as its timecode. Every picture is made `cell_width` wide and the
/// shape of the first.
pub fn contact_sheet(pictures: &[(Frame, String)], columns: u32, cell_width: u32) -> Frame {
    let Some((first, _)) = pictures.first() else {
        return Frame::filled(1, 1, [0, 0, 0]);
    };
    let columns = columns.clamp(1, pictures.len() as u32);
    let cell_height = ((u64::from(first.height) * u64::from(cell_width)
        / u64::from(first.width.max(1))) as u32)
        .max(1);
    let gap = (cell_width / 40).max(2);
    let rows = (pictures.len() as u32).div_ceil(columns);
    let mut sheet = Frame::filled(
        columns * cell_width + (columns + 1) * gap,
        rows * cell_height + (rows + 1) * gap,
        [24, 24, 24],
    );
    let scale = (cell_height / 90).max(1);
    for (index, (picture, caption)) in pictures.iter().enumerate() {
        let x = gap + (index as u32 % columns) * (cell_width + gap);
        let y = gap + (index as u32 / columns) * (cell_height + gap);
        sheet.paste(
            &fitted(picture, cell_width, cell_height, Fit::Contain),
            x,
            y,
        );
        if !caption.is_empty() {
            label(&mut sheet, i64::from(x), i64::from(y), scale, caption);
        }
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey picture with a lighter box in it.
    fn boxed(width: u32, height: u32, left: u32, top: u32, size: u32) -> Frame {
        let mut frame = Frame::filled(width, height, [60, 60, 60]);
        frame.paste(&Frame::filled(size, size, [200, 200, 200]), left, top);
        frame
    }

    #[test]
    fn fits_a_reference_of_another_shape() {
        // A square reference: left half red, right half blue.
        let mut reference = Frame::filled(100, 100, [255, 0, 0]);
        reference.paste(&Frame::filled(50, 100, [0, 0, 255]), 50, 0);

        let contained = fitted(&reference, 200, 100, Fit::Contain);
        assert_eq!((contained.width, contained.height), (200, 100));
        assert_eq!(contained.pixel(10, 50), [0, 0, 0, 255]);
        assert_eq!(contained.pixel(60, 50), [255, 0, 0, 255]);
        assert_eq!(contained.pixel(140, 50), [0, 0, 255, 255]);
        assert_eq!(contained.pixel(190, 50), [0, 0, 0, 255]);

        let covered = fitted(&reference, 200, 100, Fit::Cover);
        assert_eq!(covered.pixel(10, 50), [255, 0, 0, 255]);
        assert_eq!(covered.pixel(190, 50), [0, 0, 255, 255]);

        let stretched = fitted(&reference, 200, 100, Fit::Stretch);
        assert_eq!(stretched.pixel(95, 5), [255, 0, 0, 255]);
        assert_eq!(stretched.pixel(105, 5), [0, 0, 255, 255]);

        // A wide reference in a tall picture.
        let tall = fitted(&Frame::filled(300, 100, [9, 9, 9]), 100, 200, Fit::Contain);
        assert_eq!(tall.pixel(50, 100), [9, 9, 9, 255]);
        assert_eq!(tall.pixel(50, 10), [0, 0, 0, 255]);
        assert_eq!((tall.width, tall.height), (100, 200));
    }

    #[test]
    fn overlay_and_difference() {
        let a = Frame::filled(4, 4, [200, 100, 0]);
        let b = Frame::filled(4, 4, [0, 100, 50]);
        assert_eq!(overlay(&a, &b, 0.0), a);
        assert_eq!(overlay(&a, &b, 1.0), b);
        assert_eq!(overlay(&a, &b, 0.5).pixel(1, 1), [100, 100, 25, 255]);
        assert_eq!(difference(&a, &b).pixel(2, 2), [200, 0, 50, 255]);
        assert_eq!(difference(&a, &a).pixel(0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn side_by_side_holds_both_with_names() {
        let a = Frame::filled(320, 180, [10, 200, 10]);
        let b = Frame::filled(320, 180, [10, 10, 200]);
        let both = side_by_side(&a, &b);
        assert_eq!(both.height, 180);
        assert!(both.width > 640);
        assert_eq!(both.pixel(160, 150), [10, 200, 10, 255]);
        assert_eq!(both.pixel(both.width - 160, 150), [10, 10, 200, 255]);
        // The names are written in the top left corner of each.
        let lettered = |from: u32| {
            (from..from + 60)
                .flat_map(|x| (0..12).map(move |y| (x, y)))
                .any(|(x, y)| both.pixel(x, y) == [235, 235, 235, 255])
        };
        assert!(lettered(0) && lettered(both.width - 320));
    }

    #[test]
    fn likeness_follows_how_well_outlines_line_up() {
        let picture = boxed(320, 180, 100, 40, 80);
        let same = likeness(&picture, &picture);
        assert_eq!(same.mean_difference, 0.0);
        assert!((same.outline_match - 1.0).abs() < 1e-9);

        // The same box drawn as a dark outline on white paper: nothing
        // like it in brightness, but the outlines agree.
        let mut drawing = Frame::filled(320, 180, [240, 240, 240]);
        drawing.paste(&Frame::filled(80, 80, [20, 20, 20]), 100, 40);
        drawing.paste(&Frame::filled(72, 72, [240, 240, 240]), 104, 44);
        let drawn = likeness(&picture, &drawing);
        assert!(drawn.mean_difference > 0.3);
        assert!(drawn.outline_match > 0.6, "{drawn:?}");

        // Moved a little, it matches less; moved right away, not at all.
        let near = likeness(&boxed(320, 180, 115, 40, 80), &drawing);
        let far = likeness(&boxed(320, 180, 220, 90, 80), &drawing);
        assert!(near.outline_match < drawn.outline_match);
        assert!(far.outline_match < near.outline_match);
        assert!(far.outline_match < 0.15, "{far:?}");
        // A blank picture has no outlines to match.
        let blank = Frame::filled(320, 180, [128, 128, 128]);
        assert_eq!(likeness(&blank, &drawing).outline_match, 0.0);
    }

    #[test]
    fn contact_sheets_lay_pictures_out_in_rows() {
        let pictures: Vec<(Frame, String)> = (0..5)
            .map(|index| {
                (
                    Frame::filled(160, 90, [40 * index as u8 + 20; 3]),
                    format!("00:00:0{index}:00"),
                )
            })
            .collect();
        let sheet = contact_sheet(&pictures, 3, 160);
        // Three across and two down, with gaps of four pixels.
        assert_eq!(
            (sheet.width, sheet.height),
            (3 * 160 + 4 * 4, 2 * 90 + 3 * 4)
        );
        assert_eq!(sheet.pixel(4 + 80, 4 + 80), [20, 20, 20, 255]);
        assert_eq!(sheet.pixel(4 + 164 + 80, 4 + 94 + 80), [180, 180, 180, 255]);
        // The last place is empty.
        assert_eq!(
            sheet.pixel(sheet.width - 20, sheet.height - 20),
            [24, 24, 24, 255]
        );
        assert_eq!(contact_sheet(&[], 3, 160).width, 1);
    }
}
