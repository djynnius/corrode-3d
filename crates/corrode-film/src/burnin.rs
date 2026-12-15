//! Text written onto pictures: shot names, lenses and timecode on an
//! animatic.

use corrode_core::frame::Frame;

/// Capital letters, digits and a little punctuation, each five dots wide
/// and seven high.
const GLYPHS: &[(char, [&str; 7])] = &[
    (
        'A',
        [
            ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
    ),
    (
        'B',
        [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
    ),
    (
        'C',
        [
            ".###.", "#...#", "#....", "#....", "#....", "#...#", ".###.",
        ],
    ),
    (
        'D',
        [
            "####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####.",
        ],
    ),
    (
        'E',
        [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
    ),
    (
        'F',
        [
            "#####", "#....", "#....", "####.", "#....", "#....", "#....",
        ],
    ),
    (
        'G',
        [
            ".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".###.",
        ],
    ),
    (
        'H',
        [
            "#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
    ),
    (
        'I',
        [
            ".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
    ),
    (
        'J',
        [
            "..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##..",
        ],
    ),
    (
        'K',
        [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
    ),
    (
        'L',
        [
            "#....", "#....", "#....", "#....", "#....", "#....", "#####",
        ],
    ),
    (
        'M',
        [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
    ),
    (
        'N',
        [
            "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#",
        ],
    ),
    (
        'O',
        [
            ".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
    ),
    (
        'P',
        [
            "####.", "#...#", "#...#", "####.", "#....", "#....", "#....",
        ],
    ),
    (
        'Q',
        [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
    ),
    (
        'R',
        [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
    ),
    (
        'S',
        [
            ".####", "#....", "#....", ".###.", "....#", "....#", "####.",
        ],
    ),
    (
        'T',
        [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
    ),
    (
        'U',
        [
            "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
    ),
    (
        'V',
        [
            "#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
    ),
    (
        'W',
        [
            "#...#", "#...#", "#...#", "#.#.#", "#.#.#", "##.##", "#...#",
        ],
    ),
    (
        'X',
        [
            "#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#",
        ],
    ),
    (
        'Y',
        [
            "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#..",
        ],
    ),
    (
        'Z',
        [
            "#####", "....#", "...#.", "..#..", ".#...", "#....", "#####",
        ],
    ),
    (
        '0',
        [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
    ),
    (
        '1',
        [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
    ),
    (
        '2',
        [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
    ),
    (
        '3',
        [
            "#####", "...#.", "..#..", "...#.", "....#", "#...#", ".###.",
        ],
    ),
    (
        '4',
        [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
    ),
    (
        '5',
        [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
    ),
    (
        '6',
        [
            "..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###.",
        ],
    ),
    (
        '7',
        [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
    ),
    (
        '8',
        [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
    ),
    (
        '9',
        [
            ".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##..",
        ],
    ),
    (
        ':',
        [
            ".....", "..#..", "..#..", ".....", "..#..", "..#..", ".....",
        ],
    ),
    (
        ';',
        [
            ".....", "..#..", "..#..", ".....", "..#..", "..#..", ".#...",
        ],
    ),
    (
        '.',
        [
            ".....", ".....", ".....", ".....", ".....", ".##..", ".##..",
        ],
    ),
    (
        ',',
        [
            ".....", ".....", ".....", ".....", "..#..", "..#..", ".#...",
        ],
    ),
    (
        '-',
        [
            ".....", ".....", ".....", "#####", ".....", ".....", ".....",
        ],
    ),
    (
        '_',
        [
            ".....", ".....", ".....", ".....", ".....", ".....", "#####",
        ],
    ),
    (
        '/',
        [
            "....#", "....#", "...#.", "..#..", ".#...", "#....", "#....",
        ],
    ),
    (
        '(',
        [
            "...#.", "..#..", ".#...", ".#...", ".#...", "..#..", "...#.",
        ],
    ),
    (
        ')',
        [
            ".#...", "..#..", "...#.", "...#.", "...#.", "..#..", ".#...",
        ],
    ),
    (
        '#',
        [
            ".#.#.", ".#.#.", "#####", ".#.#.", "#####", ".#.#.", ".#.#.",
        ],
    ),
    (
        '%',
        [
            "##..#", "##..#", "...#.", "..#..", ".#...", "#..##", "#..##",
        ],
    ),
    (
        '+',
        [
            ".....", "..#..", "..#..", "#####", "..#..", "..#..", ".....",
        ],
    ),
    (
        '=',
        [
            ".....", ".....", "#####", ".....", "#####", ".....", ".....",
        ],
    ),
    (
        '\'',
        [
            "..#..", "..#..", ".....", ".....", ".....", ".....", ".....",
        ],
    ),
    (
        '!',
        [
            "..#..", "..#..", "..#..", "..#..", "..#..", ".....", "..#..",
        ],
    ),
    (
        '?',
        [
            ".###.", "#...#", "....#", "...#.", "..#..", ".....", "..#..",
        ],
    ),
];

/// Dots across one letter and the gap after it.
const ADVANCE: u32 = 6;
const HEIGHT: u32 = 7;

fn glyph(letter: char) -> Option<&'static [&'static str; 7]> {
    let letter = letter.to_ascii_uppercase();
    GLYPHS
        .iter()
        .find(|(known, _)| *known == letter)
        .map(|(_, rows)| rows)
}

/// Width in pixels of a line of text at a scale.
pub fn text_width(text: &str, scale: u32) -> u32 {
    (text.chars().count() as u32 * ADVANCE).saturating_sub(1) * scale
}

fn put(frame: &mut Frame, x: i64, y: i64, color: [u8; 3]) {
    if x >= 0 && y >= 0 && x < i64::from(frame.width) && y < i64::from(frame.height) {
        let at = (y as usize * frame.width as usize + x as usize) * 4;
        frame.rgba[at..at + 3].copy_from_slice(&color);
    }
}

/// Write text with its top left corner at (`x`, `y`). Each dot of a letter
/// is `scale` pixels square. Letters without a shape are written as `?`,
/// and spaces are left empty.
pub fn draw_text(frame: &mut Frame, x: i64, y: i64, scale: u32, text: &str, color: [u8; 3]) {
    let scale = scale.max(1);
    for (index, letter) in text.chars().enumerate() {
        if letter == ' ' {
            continue;
        }
        let rows = glyph(letter).or(glyph('?')).expect("? has a shape");
        let left = x + i64::from(index as u32 * ADVANCE * scale);
        for (row, dots) in rows.iter().enumerate() {
            for (column, dot) in dots.bytes().enumerate() {
                if dot != b'#' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        put(
                            frame,
                            left + i64::from(column as u32 * scale + dx),
                            y + i64::from(row as u32 * scale + dy),
                            color,
                        );
                    }
                }
            }
        }
    }
}

/// Darken a band across the whole width of the picture.
fn darken_band(frame: &mut Frame, top: u32, height: u32) {
    let width = frame.width as usize;
    for y in top.min(frame.height)..(top + height).min(frame.height) {
        let row = &mut frame.rgba[y as usize * width * 4..(y as usize + 1) * width * 4];
        for pixel in row.as_chunks_mut::<4>().0 {
            for channel in &mut pixel[..3] {
                *channel /= 4;
            }
        }
    }
}

/// Text for the four corners of a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BurnIn {
    pub top_left: String,
    pub top_right: String,
    pub bottom_left: String,
    pub bottom_right: String,
}

/// Write text into the corners of a picture, on darkened bands along its
/// top and bottom edges.
pub fn burn_in(frame: &mut Frame, text: &BurnIn) {
    // Letters about a twentieth of the picture's height.
    let scale = (frame.height / 160).max(1);
    let margin = 2 * scale;
    let band = HEIGHT * scale + 2 * margin;
    if frame.height < band * 3 {
        return;
    }
    let white = [235, 235, 235];
    let width = i64::from(frame.width);
    let right = |text: &str| width - i64::from(margin + text_width(text, scale));

    if !(text.top_left.is_empty() && text.top_right.is_empty()) {
        darken_band(frame, 0, band);
        let y = i64::from(margin);
        draw_text(frame, i64::from(margin), y, scale, &text.top_left, white);
        draw_text(
            frame,
            right(&text.top_right),
            y,
            scale,
            &text.top_right,
            white,
        );
    }
    if !(text.bottom_left.is_empty() && text.bottom_right.is_empty()) {
        darken_band(frame, frame.height - band, band);
        let y = i64::from(frame.height - band + margin);
        draw_text(frame, i64::from(margin), y, scale, &text.bottom_left, white);
        draw_text(
            frame,
            right(&text.bottom_right),
            y,
            scale,
            &text.bottom_right,
            white,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrode_core::color::Display;

    fn grey(width: u32, height: u32) -> Frame {
        Frame {
            width,
            height,
            rgba: vec![200; (width * height * 4) as usize],
            display: Display::Srgb,
        }
    }

    #[test]
    fn every_shape_is_five_by_seven_and_not_blank() {
        for (letter, rows) in GLYPHS {
            assert!(rows.iter().all(|row| row.len() == 5), "{letter}");
            assert!(rows.iter().any(|row| row.contains('#')), "{letter}");
            assert!(
                rows.iter()
                    .all(|row| row.bytes().all(|dot| dot == b'#' || dot == b'.')),
                "{letter}"
            );
        }
        // Everything a burn-in is made of has a shape.
        for letter in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:;.,-_/()#%+='!?".chars() {
            assert!(glyph(letter).is_some(), "{letter}");
        }
        assert_eq!(glyph('q'), glyph('Q'));
    }

    #[test]
    fn draws_the_dots_of_a_letter() {
        let mut frame = grey(12, 9);
        draw_text(&mut frame, 1, 1, 1, "T", [255, 0, 0]);
        // The bar of the T, then its stem.
        for x in 1..6 {
            assert_eq!(frame.pixel(x, 1), [255, 0, 0, 200]);
        }
        for y in 2..8 {
            assert_eq!(frame.pixel(3, y), [255, 0, 0, 200]);
            assert_eq!(frame.pixel(1, y), [200, 200, 200, 200]);
        }
        // Nothing outside the letter's box.
        assert_eq!(frame.pixel(0, 1), [200, 200, 200, 200]);
        assert_eq!(frame.pixel(6, 1), [200, 200, 200, 200]);
    }

    #[test]
    fn text_off_the_edge_is_clipped_not_a_crash() {
        let mut frame = grey(8, 8);
        draw_text(&mut frame, -3, -3, 2, "W W", [0, 0, 0]);
        draw_text(&mut frame, 6, 6, 3, "~", [0, 0, 0]);
        assert_eq!(text_width("", 2), 0);
        assert_eq!(text_width("AB", 2), 22);
    }

    #[test]
    fn burn_in_fills_the_corners_and_leaves_the_middle() {
        let mut frame = grey(480, 270);
        burn_in(
            &mut frame,
            &BurnIn {
                top_left: "DINER".into(),
                top_right: String::new(),
                bottom_left: "12B 35MM".into(),
                bottom_right: "01:00:02:13".into(),
            },
        );
        let count = |x0: u32, y0: u32, x1: u32, y1: u32| {
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|(x, y)| frame.pixel(*x, *y)[0] > 220)
                .count()
        };
        assert!(count(0, 0, 60, 11) > 20);
        assert!(count(0, 259, 60, 270) > 20);
        assert!(count(400, 259, 480, 270) > 20);
        assert_eq!(count(400, 0, 480, 11), 0);
        // The bands are darkened and the middle is untouched.
        assert_eq!(frame.pixel(240, 5), [50, 50, 50, 200]);
        assert_eq!(frame.pixel(240, 135), [200, 200, 200, 200]);
        // The timecode ends two pixels from the right edge.
        assert_eq!(count(478, 259, 480, 270), 0);
        assert!(count(474, 259, 478, 270) > 0);
    }
}
