//! Finding the panels on a storyboard sheet or a photographed shot list.
//!
//! A sheet is paper with frames on it: drawn boxes, pasted pictures, or a
//! ruled table. This finds the frames and puts them in reading order. It
//! does not read what is in them.

use corrode_core::frame::Frame;

/// A rectangle of a picture, in pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Panel {
    fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    fn holds(&self, other: &Self) -> bool {
        // With a little slack, since edges are found to the nearest pixel.
        let slack = 2;
        other.x + slack >= self.x
            && other.y + slack >= self.y
            && other.x + other.width <= self.x + self.width + slack
            && other.y + other.height <= self.y + self.height + slack
    }
}

/// The side the sheet is shrunk to before looking for panels.
const WORKING_SIZE: u32 = 1000;
/// Side of the squares the paper's brightness is judged in.
const BLOCK: usize = 16;
/// How much darker than the paper around it counts as ink.
const INK: f32 = 0.8;
/// The least share of the sheet's width and height a panel takes up.
const SMALLEST: f32 = 0.06;
/// The least share of a panel's outline that must be drawn.
const OUTLINE: f32 = 0.75;
/// The share of a row or column that must be ink for it to be a ruled
/// line.
const RULED: f32 = 0.8;

struct Mask {
    width: usize,
    height: usize,
    ink: Vec<bool>,
}

/// Which pixels are ink: darker than the paper near them. Judging against
/// nearby paper rather than one level copes with a sheet photographed in
/// uneven light.
fn ink_mask(frame: &Frame) -> Mask {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let grey: Vec<f32> = frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
        .collect();

    // The paper's brightness in each block: that of its lighter pixels.
    let across = width.div_ceil(BLOCK);
    let down = height.div_ceil(BLOCK);
    let mut paper = vec![0.0_f32; across * down];
    let mut values = Vec::with_capacity(BLOCK * BLOCK);
    for by in 0..down {
        for bx in 0..across {
            values.clear();
            for y in by * BLOCK..((by + 1) * BLOCK).min(height) {
                for x in bx * BLOCK..((bx + 1) * BLOCK).min(width) {
                    values.push(grey[y * width + x]);
                }
            }
            values.sort_by(f32::total_cmp);
            paper[by * across + bx] = values[(values.len() * 9 / 10).min(values.len() - 1)];
        }
    }
    // A block inside a dark picture has no paper in it, so take the
    // brightest block within reach: a sixth of the sheet each way.
    let reach = (across.max(down) / 6).max(2);
    let mut widened = vec![0.0_f32; across * down];
    for by in 0..down {
        for bx in 0..across {
            let mut best = 0.0_f32;
            for x in bx.saturating_sub(reach)..(bx + reach + 1).min(across) {
                best = best.max(paper[by * across + x]);
            }
            widened[by * across + bx] = best;
        }
    }
    for by in 0..down {
        for bx in 0..across {
            let mut best = 0.0_f32;
            for y in by.saturating_sub(reach)..(by + reach + 1).min(down) {
                best = best.max(widened[y * across + bx]);
            }
            paper[by * across + bx] = best;
        }
    }

    let mut ink = vec![false; width * height];
    for y in 0..height {
        for x in 0..width {
            let level = paper[(y / BLOCK) * across + x / BLOCK];
            ink[y * width + x] = grey[y * width + x] < level * INK;
        }
    }
    Mask { width, height, ink }
}

/// A patch of ink that hangs together.
struct Blot {
    label: u32,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

/// Runs of `true` at least `least` long, as (start, end) with end past
/// the last.
fn runs(flags: &[bool], wanted: bool, least: usize) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = None;
    for (index, flag) in flags.iter().chain([&!wanted]).enumerate() {
        match (start, *flag == wanted) {
            (None, true) => start = Some(index),
            (Some(from), false) => {
                if index - from >= least {
                    found.push((from, index));
                }
                start = None;
            }
            _ => {}
        }
    }
    found
}

/// Find the panels of a sheet, in reading order: rows from the top, each
/// from left to right. Empty when nothing on the sheet looks like one.
pub fn find(sheet: &Frame) -> Vec<Panel> {
    if sheet.width < 16 || sheet.height < 16 {
        return Vec::new();
    }
    // Work on a smaller copy: panels are large things, and this smooths
    // away paper grain.
    let longest = sheet.width.max(sheet.height);
    let shrink = (f64::from(longest) / f64::from(WORKING_SIZE)).max(1.0);
    let small = sheet.resized(
        (f64::from(sheet.width) / shrink).round().max(1.0) as u32,
        (f64::from(sheet.height) / shrink).round().max(1.0) as u32,
    );
    let mask = ink_mask(&small);
    let (width, height) = (mask.width, mask.height);

    // Label each patch of ink that hangs together.
    let mut labels = vec![0_u32; width * height];
    let mut blots: Vec<Blot> = Vec::new();
    let mut pending = Vec::new();
    for start in 0..width * height {
        if !mask.ink[start] || labels[start] != 0 {
            continue;
        }
        let label = blots.len() as u32 + 1;
        let mut blot = Blot {
            label,
            left: width,
            top: height,
            right: 0,
            bottom: 0,
        };
        labels[start] = label;
        pending.push(start);
        while let Some(at) = pending.pop() {
            let (x, y) = (at % width, at / width);
            blot.left = blot.left.min(x);
            blot.right = blot.right.max(x);
            blot.top = blot.top.min(y);
            blot.bottom = blot.bottom.max(y);
            let mut visit = |next: usize| {
                if mask.ink[next] && labels[next] == 0 {
                    labels[next] = label;
                    pending.push(next);
                }
            };
            if x > 0 {
                visit(at - 1);
            }
            if x + 1 < width {
                visit(at + 1);
            }
            if y > 0 {
                visit(at - width);
            }
            if y + 1 < height {
                visit(at + width);
            }
        }
        blots.push(blot);
    }

    let least_width = (width as f32 * SMALLEST) as usize;
    let least_height = (height as f32 * SMALLEST) as usize;
    let mut panels: Vec<Panel> = Vec::new();
    for blot in &blots {
        let (w, h) = (blot.right - blot.left + 1, blot.bottom - blot.top + 1);
        if w < least_width || h < least_height || w > h * 6 || h > w * 4 {
            continue;
        }
        let mine = |x: usize, y: usize| labels[y * width + x] == blot.label;

        // A panel has an outline: along most of each side, the ink starts
        // close to the edge of the space it takes up.
        let margin = (w.min(h) / 25).max(3);
        let mut outlined = 0;
        for y in blot.top..=blot.bottom {
            let from_left = (blot.left..=blot.right).position(|x| mine(x, y));
            let from_right = (blot.left..=blot.right).rev().position(|x| mine(x, y));
            outlined += usize::from(from_left.is_some_and(|gap| gap <= margin));
            outlined += usize::from(from_right.is_some_and(|gap| gap <= margin));
        }
        for x in blot.left..=blot.right {
            let from_top = (blot.top..=blot.bottom).position(|y| mine(x, y));
            let from_bottom = (blot.top..=blot.bottom).rev().position(|y| mine(x, y));
            outlined += usize::from(from_top.is_some_and(|gap| gap <= margin));
            outlined += usize::from(from_bottom.is_some_and(|gap| gap <= margin));
        }
        if (outlined as f32) < OUTLINE * (2 * (w + h)) as f32 {
            continue;
        }

        // Ruled lines running the whole way across or down divide it
        // into cells: one for a single frame, many for a table.
        let line_rows: Vec<bool> = (blot.top..=blot.bottom)
            .map(|y| {
                let ink = (blot.left..=blot.right).filter(|x| mine(*x, y)).count();
                ink as f32 >= RULED * w as f32
            })
            .collect();
        let line_columns: Vec<bool> = (blot.left..=blot.right)
            .map(|x| {
                let ink = (blot.top..=blot.bottom).filter(|y| mine(x, *y)).count();
                ink as f32 >= RULED * h as f32
            })
            .collect();
        let rows = runs(&line_rows, false, least_height);
        let columns = runs(&line_columns, false, least_width);
        if rows.len() * columns.len() >= 1 && (rows.len() > 1 || columns.len() > 1) {
            for (top, bottom) in &rows {
                for (left, right) in &columns {
                    panels.push(Panel {
                        x: (blot.left + left) as u32,
                        y: (blot.top + top) as u32,
                        width: (right - left) as u32,
                        height: (bottom - top) as u32,
                    });
                }
            }
        } else {
            panels.push(Panel {
                x: blot.left as u32,
                y: blot.top as u32,
                width: w as u32,
                height: h as u32,
            });
        }
    }

    // A box around several panels is the page's border or a title block,
    // not a panel; and a box inside a panel is part of the drawing.
    let around_several: Vec<bool> = panels
        .iter()
        .map(|outer| {
            panels
                .iter()
                .filter(|inner| *inner != outer && outer.holds(inner))
                .count()
                >= 2
        })
        .collect();
    let mut kept: Vec<Panel> = panels
        .iter()
        .zip(&around_several)
        .filter(|(_, around)| !**around)
        .map(|(panel, _)| *panel)
        .collect();
    let all = kept.clone();
    kept.retain(|panel| {
        !all.iter()
            .any(|outer| outer != panel && outer.area() > panel.area() && outer.holds(panel))
    });
    // Panels on a sheet are of a size. What is much smaller than the
    // largest is a logo or a tick box.
    let largest = kept.iter().map(Panel::area).max().unwrap_or(0);
    kept.retain(|panel| panel.area() * 5 >= largest);

    // Back to the sheet's own pixels.
    let scale_x = f64::from(sheet.width) / width as f64;
    let scale_y = f64::from(sheet.height) / height as f64;
    let panels = kept
        .into_iter()
        .map(|panel| {
            let x = (f64::from(panel.x) * scale_x).round() as u32;
            let y = (f64::from(panel.y) * scale_y).round() as u32;
            Panel {
                x,
                y,
                width: ((f64::from(panel.width) * scale_x).round() as u32).min(sheet.width - x),
                height: ((f64::from(panel.height) * scale_y).round() as u32).min(sheet.height - y),
            }
        })
        .collect();
    in_reading_order(panels)
}

/// Divide a sheet evenly into rows and columns, for sheets whose panels
/// cannot be found: the panels of each row from left to right, rows from
/// the top.
pub fn grid(sheet: &Frame, rows: u32, columns: u32) -> Vec<Panel> {
    let (rows, columns) = (rows.max(1), columns.max(1));
    let mut panels = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let x = sheet.width * column / columns;
            let y = sheet.height * row / rows;
            panels.push(Panel {
                x,
                y,
                width: sheet.width * (column + 1) / columns - x,
                height: sheet.height * (row + 1) / rows - y,
            });
        }
    }
    panels.retain(|panel| panel.width > 0 && panel.height > 0);
    panels
}

/// Rows from the top, each from left to right. Panels are in one row when
/// they overlap by more than half their height.
pub fn in_reading_order(mut panels: Vec<Panel>) -> Vec<Panel> {
    panels.sort_by_key(|panel| (panel.y, panel.x));
    let mut rows: Vec<Vec<Panel>> = Vec::new();
    for panel in panels {
        let row = rows.iter_mut().find(|row| {
            let first = row[0];
            let top = first.y.max(panel.y);
            let bottom = (first.y + first.height).min(panel.y + panel.height);
            bottom > top && (bottom - top) * 2 > first.height.min(panel.height)
        });
        match row {
            Some(row) => row.push(panel),
            None => rows.push(vec![panel]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|panel| panel.x);
    }
    rows.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that are the same on every run.
    struct Random(u32);

    impl Random {
        fn next(&mut self, below: u32) -> u32 {
            self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let word = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
            ((word >> 22) ^ word) % below.max(1)
        }
    }

    struct Sheet {
        frame: Frame,
        /// Turn everything drawn by this many degrees about the middle,
        /// as a sheet photographed askew is.
        turn: f64,
    }

    impl Sheet {
        fn new(width: u32, height: u32) -> Self {
            Self {
                frame: Frame::filled(width, height, [236, 234, 228]),
                turn: 0.0,
            }
        }

        fn dot(&mut self, x: f64, y: f64, grey: u8) {
            let (cx, cy) = (
                f64::from(self.frame.width) / 2.0,
                f64::from(self.frame.height) / 2.0,
            );
            let (sin, cos) = self.turn.to_radians().sin_cos();
            let (dx, dy) = (x - cx, y - cy);
            let (x, y) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
            // Two pixels across, so that a turned line has no holes.
            for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (x as i64 + ox, y as i64 + oy);
                if px >= 0
                    && py >= 0
                    && px < i64::from(self.frame.width)
                    && py < i64::from(self.frame.height)
                {
                    let at = (py as usize * self.frame.width as usize + px as usize) * 4;
                    self.frame.rgba[at..at + 3].copy_from_slice(&[grey; 3]);
                }
            }
        }

        fn line(&mut self, from: (f64, f64), to: (f64, f64), grey: u8) {
            let steps = ((to.0 - from.0).abs().max((to.1 - from.1).abs()) * 2.0) as u32 + 1;
            for step in 0..=steps {
                let t = f64::from(step) / f64::from(steps);
                self.dot(
                    from.0 + (to.0 - from.0) * t,
                    from.1 + (to.1 - from.1) * t,
                    grey,
                );
            }
        }

        /// The outline of a box, a few pixels thick.
        fn frame(&mut self, panel: Panel) {
            let (x0, y0) = (f64::from(panel.x), f64::from(panel.y));
            let (x1, y1) = (x0 + f64::from(panel.width), y0 + f64::from(panel.height));
            for inset in 0..3 {
                let i = f64::from(inset);
                self.line((x0 + i, y0 + i), (x1 - i, y0 + i), 40);
                self.line((x1 - i, y0 + i), (x1 - i, y1 - i), 40);
                self.line((x1 - i, y1 - i), (x0 + i, y1 - i), 40);
                self.line((x0 + i, y1 - i), (x0 + i, y0 + i), 40);
            }
        }

        /// A rough drawing inside a box: a figure and a horizon.
        fn sketch(&mut self, panel: Panel, random: &mut Random) {
            let (x, y) = (f64::from(panel.x), f64::from(panel.y));
            let (w, h) = (f64::from(panel.width), f64::from(panel.height));
            let horizon = y + h * (0.4 + f64::from(random.next(30)) / 100.0);
            self.line((x + 8.0, horizon), (x + w - 8.0, horizon), 90);
            let cx = x + w * (0.3 + f64::from(random.next(40)) / 100.0);
            self.line((cx, y + h * 0.3), (cx, y + h * 0.8), 60);
            self.line(
                (cx - w * 0.08, y + h * 0.45),
                (cx + w * 0.08, y + h * 0.45),
                60,
            );
            for _ in 0..6 {
                let a = (
                    x + 10.0 + f64::from(random.next(panel.width - 20)),
                    y + 10.0 + f64::from(random.next(panel.height - 20)),
                );
                let b = (a.0 + f64::from(random.next(40)) - 20.0, a.1 + 12.0);
                self.line(a, b, 110);
            }
        }

        /// Lines of handwriting under a box.
        fn caption(&mut self, panel: Panel, random: &mut Random) {
            let x = f64::from(panel.x);
            for row in 0..3 {
                let y = f64::from(panel.y + panel.height) + 14.0 + f64::from(row) * 14.0;
                let mut at = x + 4.0;
                while at < x + f64::from(panel.width) * 0.8 {
                    let word = 10.0 + f64::from(random.next(30));
                    self.line((at, y), (at + word, y + 2.0), 70);
                    self.line((at + 3.0, y - 4.0), (at + word * 0.5, y + 4.0), 70);
                    at += word + 8.0;
                }
            }
        }

        /// Darken towards one corner, as a sheet lit from one side is.
        fn light_unevenly(&mut self) {
            let (width, height) = (self.frame.width, self.frame.height);
            for y in 0..height {
                for x in 0..width {
                    let fall = 1.0
                        - 0.35 * (f64::from(x) / f64::from(width))
                        - 0.2 * (f64::from(y) / f64::from(height));
                    let at = ((y * width + x) * 4) as usize;
                    for channel in 0..3 {
                        let value = f64::from(self.frame.rgba[at + channel]) * fall;
                        self.frame.rgba[at + channel] = value as u8;
                    }
                }
            }
        }
    }

    fn storyboard(columns: u32, rows: u32) -> (Sheet, Vec<Panel>) {
        let mut sheet = Sheet::new(1400, 1000);
        let mut random = Random(11);
        let mut panels = Vec::new();
        let (w, h) = (1200 / columns - 40, 800 / rows - 90);
        for row in 0..rows {
            for column in 0..columns {
                panels.push(Panel {
                    x: 100 + column * (1200 / columns) + 20,
                    y: 100 + row * (800 / rows) + 10,
                    width: w,
                    height: h,
                });
            }
        }
        for panel in &panels {
            sheet.frame(*panel);
            sheet.sketch(*panel, &mut random);
            sheet.caption(*panel, &mut random);
        }
        (sheet, panels)
    }

    /// Whether the panels found are the ones drawn, in order, to within a
    /// few pixels.
    fn assert_found(found: &[Panel], drawn: &[Panel], slack: u32) {
        assert_eq!(found.len(), drawn.len(), "{found:?}");
        for (found, drawn) in found.iter().zip(drawn) {
            for (a, b) in [
                (found.x, drawn.x),
                (found.y, drawn.y),
                (found.x + found.width, drawn.x + drawn.width),
                (found.y + found.height, drawn.y + drawn.height),
            ] {
                assert!(a.abs_diff(b) <= slack, "{found:?} is not {drawn:?}");
            }
        }
    }

    #[test]
    fn finds_drawn_frames_in_reading_order_and_ignores_handwriting() {
        for (columns, rows) in [(3, 2), (4, 3), (2, 1), (1, 1)] {
            let (sheet, drawn) = storyboard(columns, rows);
            assert_found(&find(&sheet.frame), &drawn, 6);
        }
    }

    #[test]
    fn a_border_around_the_page_and_a_title_box_are_not_panels() {
        let (mut sheet, drawn) = storyboard(3, 2);
        sheet.frame(Panel {
            x: 30,
            y: 30,
            width: 1340,
            height: 940,
        });
        // A long thin box for the title, and a small tick box.
        sheet.frame(Panel {
            x: 100,
            y: 45,
            width: 1100,
            height: 40,
        });
        sheet.frame(Panel {
            x: 1290,
            y: 50,
            width: 24,
            height: 24,
        });
        assert_found(&find(&sheet.frame), &drawn, 6);
    }

    #[test]
    fn copes_with_uneven_light_and_a_sheet_a_little_askew() {
        let (mut sheet, drawn) = storyboard(3, 2);
        sheet.light_unevenly();
        assert_found(&find(&sheet.frame), &drawn, 6);

        let mut sheet = Sheet::new(1400, 1000);
        sheet.turn = 1.5;
        let mut random = Random(5);
        for panel in &drawn {
            sheet.frame(*panel);
            sheet.sketch(*panel, &mut random);
        }
        sheet.light_unevenly();
        // Turned, each frame takes up a little more room.
        assert_found(&find(&sheet.frame), &drawn, 30);
    }

    #[test]
    fn finds_pictures_pasted_on_paper() {
        let mut sheet = Sheet::new(1200, 900);
        let mut drawn = Vec::new();
        for row in 0..2_u32 {
            for column in 0..3_u32 {
                let panel = Panel {
                    x: 60 + column * 380,
                    y: 80 + row * 400,
                    width: 320,
                    height: 180,
                };
                // A picture: mid and dark greys all over, lighter above.
                for y in panel.y..panel.y + panel.height {
                    for x in panel.x..panel.x + panel.width {
                        let grey = if y < panel.y + 60 {
                            150
                        } else {
                            40 + ((x * 7 + y * 3) % 60) as u8
                        };
                        let at = ((y * 1200 + x) * 4) as usize;
                        sheet.frame.rgba[at..at + 3].copy_from_slice(&[grey; 3]);
                    }
                }
                drawn.push(panel);
            }
        }
        assert_found(&find(&sheet.frame), &drawn, 4);
    }

    #[test]
    fn divides_a_ruled_table_into_its_cells() {
        let mut sheet = Sheet::new(1000, 800);
        // Three rows of four cells sharing their lines.
        for row in 0..=3 {
            let y = 100.0 + f64::from(row) * 200.0;
            for thickness in 0..3 {
                let t = f64::from(thickness);
                sheet.line((100.0, y + t), (900.0, y + t), 30);
            }
        }
        for column in 0..=4 {
            let x = 100.0 + f64::from(column) * 200.0;
            for thickness in 0..3 {
                let t = f64::from(thickness);
                sheet.line((x + t, 100.0), (x + t, 700.0), 30);
            }
        }
        let mut drawn = Vec::new();
        let mut random = Random(3);
        for row in 0..3_u32 {
            for column in 0..4_u32 {
                let cell = Panel {
                    x: 100 + column * 200,
                    y: 100 + row * 200,
                    width: 200,
                    height: 200,
                };
                sheet.sketch(
                    Panel {
                        x: cell.x + 10,
                        y: cell.y + 10,
                        width: 180,
                        height: 180,
                    },
                    &mut random,
                );
                drawn.push(cell);
            }
        }
        assert_found(&find(&sheet.frame), &drawn, 8);
    }

    #[test]
    fn a_blank_sheet_has_no_panels_and_a_grid_divides_it_evenly() {
        let sheet = Sheet::new(600, 400);
        assert!(find(&sheet.frame).is_empty());
        assert!(find(&Frame::filled(4, 4, [0, 0, 0])).is_empty());
        let cells = grid(&sheet.frame, 2, 3);
        assert_eq!(cells.len(), 6);
        assert_eq!(
            cells[0],
            Panel {
                x: 0,
                y: 0,
                width: 200,
                height: 200
            }
        );
        assert_eq!(
            cells[5],
            Panel {
                x: 400,
                y: 200,
                width: 200,
                height: 200
            }
        );
    }

    #[test]
    fn reading_order_goes_by_rows_even_when_panels_sit_unevenly() {
        let panel = |x, y| Panel {
            x,
            y,
            width: 100,
            height: 80,
        };
        // The second row's first panel is higher than its second, and the
        // first row's are given out of order.
        let ordered = in_reading_order(vec![
            panel(300, 210),
            panel(160, 12),
            panel(20, 20),
            panel(20, 190),
            panel(300, 5),
        ]);
        let places: Vec<(u32, u32)> = ordered.iter().map(|panel| (panel.x, panel.y)).collect();
        assert_eq!(
            places,
            [(20, 20), (160, 12), (300, 5), (20, 190), (300, 210)]
        );
    }
}
