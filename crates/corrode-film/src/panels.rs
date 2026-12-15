//! Finding the panels on a storyboard sheet or a photographed shot list.
//!
//! A sheet is paper with frames on it: drawn boxes, pasted pictures, or a
//! ruled table. This finds the frames and puts them in reading order. It
//! does not read what is in them.

use std::collections::{BTreeMap, HashMap};

use corrode_core::frame::Frame;
use corrode_core::glam::Vec2;

/// A panel's place on its sheet, in pixels from the top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    /// The upright rectangle the panel is in.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Its own corners, when it is seen at a slant: top left, top right,
    /// bottom right, bottom left.
    pub corners: Option<[Vec2; 4]>,
}

/// The side the sheet is shrunk to before looking for panels.
const WORKING_SIZE: u32 = 1100;
/// The least share of the sheet's width and height a panel takes up.
const SMALLEST: f32 = 0.05;
/// A panel taking up more than this share of the sheet is its border.
const WHOLE: f32 = 0.85;
/// How much the brightness must change across an edge, out of 255.
const EDGE: f32 = 6.0;
/// The steepest slope of a side, for a sheet held askew.
const STEEPEST: f32 = 0.25;
/// How far from straight, in pixels, a side may wander.
const WANDER: i32 = 2;
/// The least share of any one side of a panel that must be drawn, and of
/// its sides together.
const SIDE: f32 = 0.7;
const OUTLINE: f32 = 0.84;
/// What a side along the edge of the picture itself counts for.
const CUT_OFF: f32 = 0.8;
/// The most lines looked at each way.
const MOST_LINES: usize = 500;
/// The most sets of four lines weighed against each other.
const MOST_FRAMES: usize = 3000;

/// A picture in greys, or its edges.
struct Plane {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Plane {
    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.width + x]
    }

    fn greys(frame: &Frame) -> Self {
        let values = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
            .collect();
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            values,
        }
    }

    /// The same with across and down swapped.
    fn turned(&self) -> Self {
        let values = (0..self.width)
            .flat_map(|x| (0..self.height).map(move |y| self.at(x, y)))
            .collect();
        Self {
            width: self.height,
            height: self.width,
            values,
        }
    }

    /// Edges that run roughly across: how much brighter it is below than
    /// above where that is greatest, and 0 elsewhere.
    fn edges_across(&self) -> Self {
        let (width, height) = (self.width, self.height);
        let mut change = vec![0.0_f32; width * height];
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let row = |y: usize| self.at(x - 1, y) + 2.0 * self.at(x, y) + self.at(x + 1, y);
                let column = |x: usize| self.at(x, y - 1) + 2.0 * self.at(x, y) + self.at(x, y + 1);
                let down = (row(y + 1) - row(y - 1)) / 4.0;
                let across = (column(x + 1) - column(x - 1)) / 4.0;
                if down.abs() >= EDGE && down.abs() >= 1.5 * across.abs() {
                    change[y * width + x] = down;
                }
            }
        }
        let mut values = vec![0.0; width * height];
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let here = change[y * width + x];
                let above = change[(y - 1) * width + x].abs();
                let below = change[(y + 1) * width + x].abs();
                if here.abs() >= above && here.abs() > below {
                    values[y * width + x] = here;
                }
            }
        }
        Self {
            width,
            height,
            values,
        }
    }
}

/// A straight line that runs roughly across the picture.
struct Line {
    /// How far down it is at the left edge, and how much that grows with
    /// each pixel across.
    start: f32,
    slope: f32,
    /// How many of the pixels to the left of each place have an edge on
    /// the line.
    drawn: Vec<u32>,
    /// For an edge of the picture itself, which nothing is drawn along.
    is_border: bool,
}

impl Line {
    fn down_at(&self, across: f32) -> f32 {
        self.start + self.slope * across
    }

    /// The share of a stretch of the line that is drawn.
    fn share(&self, from: f32, to: f32) -> f32 {
        if self.is_border {
            return CUT_OFF;
        }
        let last = self.drawn.len() - 1;
        let from = (from.round().max(0.0) as usize).min(last);
        let to = (to.round().max(0.0) as usize).min(last);
        if to <= from {
            return 0.0;
        }
        (self.drawn[to] - self.drawn[from]) as f32 / (to - from) as f32
    }
}

/// The edge nearest to a place, looking a little up and down.
fn edge_near(edges: &Plane, x: usize, down: f32, reach: i32) -> Option<f32> {
    let middle = down.round() as i32;
    (0..=reach)
        .flat_map(|off| [middle - off, middle + off])
        .find_map(|y| {
            let inside = y >= 0 && (y as usize) < edges.height;
            (inside && edges.at(x, y as usize) != 0.0).then_some(y as f32)
        })
}

/// The line through points by least squares.
fn through(points: &[(f32, f32)]) -> Option<(f32, f32)> {
    let count = points.len() as f32;
    let mean_x = points.iter().map(|p| p.0).sum::<f32>() / count;
    let mean_y = points.iter().map(|p| p.1).sum::<f32>() / count;
    let spread: f32 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
    let tilt: f32 = points.iter().map(|p| (p.0 - mean_x) * (p.1 - mean_y)).sum();
    (spread > 0.0).then(|| {
        let slope = tilt / spread;
        (mean_y - slope * mean_x, slope)
    })
}

/// Break a run of edge pixels into straight pieces at least `least` long.
fn straight_pieces(run: &[(f32, f32)], least: f32, found: &mut Vec<[(f32, f32); 2]>) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return;
    };
    let length = last.0 - first.0;
    if length < least {
        return;
    }
    let slope = (last.1 - first.1) / length;
    let (worst, off) = run
        .iter()
        .map(|p| (p.1 - first.1 - slope * (p.0 - first.0)).abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("not empty");
    if off > 1.6 {
        straight_pieces(&run[..=worst], least, found);
        straight_pieces(&run[worst..], least, found);
    } else if slope.abs() <= STEEPEST {
        found.push([*first, *last]);
    }
}

/// The straight lines that run roughly across, longest first.
fn lines_across(greys: &Plane, least: f32) -> Vec<Line> {
    let edges = greys.edges_across();
    let (width, height) = (edges.width, edges.height);

    // Follow each run of edge pixels from left to right.
    let mut seen = vec![false; width * height];
    let mut pieces = Vec::new();
    for x in 0..width {
        for y in 0..height {
            if edges.at(x, y) == 0.0 || seen[y * width + x] {
                continue;
            }
            let side = edges.at(x, y).signum();
            let mut run = vec![(x as f32, y as f32)];
            let (mut at_x, mut at_y) = (x, y);
            seen[y * width + x] = true;
            'follow: loop {
                for step in 1..=3 {
                    let next = at_x + step;
                    if next >= width {
                        break;
                    }
                    for y in [at_y, at_y.wrapping_sub(1), at_y + 1] {
                        if y < height && edges.at(next, y) * side > 0.0 && !seen[y * width + next] {
                            seen[y * width + next] = true;
                            run.push((next as f32, y as f32));
                            (at_x, at_y) = (next, y);
                            continue 'follow;
                        }
                    }
                }
                break;
            }
            straight_pieces(&run, least * 0.3, &mut pieces);
        }
    }
    pieces.sort_by(|[a, b], [c, d]| (d.0 - c.0).total_cmp(&(b.0 - a.0)));

    let mut lines: Vec<Line> = Vec::new();
    for [from, to] in pieces {
        let is_known = lines.iter().any(|line| {
            [from, to]
                .iter()
                .all(|end| (line.down_at(end.0) - end.1).abs() <= 1.2)
                && line.share(from.0, to.0) > 0.8
        });
        if is_known {
            continue;
        }
        // Take in what lies along it on either side, for a better fit.
        let mut slope = (to.1 - from.1) / (to.0 - from.0);
        let mut start = from.1 - slope * from.0;
        let (mut left, mut right) = (from.0, to.0);
        for _ in 0..3 {
            let more = (right - left) * 0.5;
            left = (left - more).max(0.0);
            right = (right + more).min(width as f32 - 1.0);
            let points: Vec<(f32, f32)> = (left as usize..=right as usize)
                .filter_map(|x| {
                    Some((
                        x as f32,
                        edge_near(&edges, x, start + slope * x as f32, WANDER)?,
                    ))
                })
                .collect();
            let Some(better) = through(&points) else {
                break;
            };
            (start, slope) = better;
            left = points.first().map_or(left, |p| p.0);
            right = points.last().map_or(right, |p| p.0);
        }
        if slope.abs() > STEEPEST {
            continue;
        }
        let mut drawn = Vec::with_capacity(width + 1);
        let mut total = 0;
        drawn.push(0);
        for x in 0..width {
            let on = edge_near(&edges, x, start + slope * x as f32, WANDER).is_some();
            total += u32::from(on);
            drawn.push(total);
        }
        lines.push(Line {
            start,
            slope,
            drawn,
            is_border: false,
        });
        if lines.len() == MOST_LINES {
            break;
        }
    }
    for start in [0.0, height as f32 - 1.0] {
        lines.push(Line {
            start,
            slope: 0.0,
            drawn: vec![0],
            is_border: true,
        });
    }
    lines
}

/// Four lines that might be a panel.
#[derive(Clone, Copy)]
struct Candidate {
    corners: [Vec2; 4],
    /// How much of its outline is drawn.
    outline: f32,
}

impl Candidate {
    /// The upright rectangle around it: least and greatest corner.
    fn bounds(&self) -> (Vec2, Vec2) {
        let [a, b, c, d] = self.corners;
        (a.min(b).min(c).min(d), a.max(b).max(c).max(d))
    }

    /// Its width and height along its own sides.
    fn size(&self) -> Vec2 {
        let [a, b, c, d] = self.corners;
        Vec2::new(
            (b.distance(a) + c.distance(d)) / 2.0,
            (d.distance(a) + c.distance(b)) / 2.0,
        )
    }

    fn area(&self) -> f32 {
        let size = self.size();
        size.x * size.y
    }

    /// The area it shares with another.
    fn shared(&self, other: &Self) -> f32 {
        let ((a, b), (c, d)) = (self.bounds(), other.bounds());
        let both = (b.min(d) - a.max(c)).max(Vec2::ZERO);
        both.x * both.y
    }

    fn is_clear_of(&self, other: &Self) -> bool {
        self.shared(other) < 0.12 * self.area().min(other.area())
    }

    fn is_like(&self, other: &Self) -> bool {
        let ratio = self.size() / other.size();
        let near = |ratio: f32| (0.87..1.15).contains(&ratio);
        near(ratio.x) && near(ratio.y)
    }
}

/// Every set of four lines that is drawn like a frame.
fn candidates(greys: &Plane) -> Vec<Candidate> {
    let (width, height) = (greys.width as f32, greys.height as f32);
    let (least_width, least_height) = (width * SMALLEST, height * SMALLEST);
    let across = lines_across(greys, least_width);
    let down = lines_across(&greys.turned(), least_height);

    // Where each pair crosses, and which corners of a frame that could be:
    // the line across drawn on to the right or left, and the line down
    // drawn on below or above.
    let crossing = |a: &Line, d: &Line| {
        let x = (d.start + d.slope * a.start) / (1.0 - d.slope * a.slope);
        Vec2::new(x, a.down_at(x))
    };
    let mut crossings = vec![Vec2::ZERO; across.len() * down.len()];
    let mut right_of: Vec<Vec<usize>> = vec![Vec::new(); across.len()];
    let mut below: Vec<Vec<usize>> = vec![Vec::new(); down.len()];
    let mut starts = Vec::new();
    let goes_on =
        |line: &Line, from: f32, to: f32| line.share(from.min(to), from.max(to)) >= SIDE * 0.9;
    for (i, a) in across.iter().enumerate() {
        for (j, d) in down.iter().enumerate() {
            let at = crossing(a, d);
            crossings[i * down.len() + j] = at;
            if at.x < -3.0 || at.y < -3.0 || at.x > width + 3.0 || at.y > height + 3.0 {
                continue;
            }
            let (right, left) = (
                goes_on(a, at.x, at.x + least_width),
                goes_on(a, at.x, at.x - least_width),
            );
            let (under, over) = (
                goes_on(d, at.y, at.y + least_height),
                goes_on(d, at.y, at.y - least_height),
            );
            if right && under {
                starts.push((i, j));
            }
            if left && under {
                right_of[i].push(j);
            }
            if right && over {
                below[j].push(i);
            }
        }
    }

    let mut tried: Vec<Candidate> = Vec::new();
    for (top, left) in starts {
        let at = |i: usize, j: usize| crossings[i * down.len() + j];
        let a = at(top, left);
        for &right in &right_of[top] {
            let b = at(top, right);
            if b.x - a.x < least_width || across[top].share(a.x, b.x) < SIDE {
                continue;
            }
            for &bottom in &below[left] {
                let (c, d) = (at(bottom, right), at(bottom, left));
                let (w, h) = (b.x - a.x, d.y - a.y);
                if h < least_height || w > h * 6.0 || h > w * 4.0 || c.x <= d.x || c.y <= b.y {
                    continue;
                }
                let sides = [
                    across[top].share(a.x, b.x),
                    across[bottom].share(d.x, c.x),
                    down[left].share(a.y, d.y),
                    down[right].share(b.y, c.y),
                ];
                let outline = sides.iter().sum::<f32>() / 4.0;
                let cut_off = [&across[top], &across[bottom], &down[left], &down[right]]
                    .iter()
                    .filter(|line| line.is_border)
                    .count();
                let candidate = Candidate {
                    corners: [a, b, c, d],
                    outline,
                };
                if sides.iter().any(|share| *share < SIDE)
                    || outline < OUTLINE
                    || cut_off > 2
                    || candidate.area() > WHOLE * width * height
                {
                    continue;
                }
                tried.push(candidate);
            }
        }
    }

    // The two edges of a drawn line make nearly the same frame: keep the
    // best drawn of those. They are filed by where their middles are, so
    // that each is compared only with those near it.
    tried.sort_by(|a, b| b.outline.total_cmp(&a.outline));
    let cell = least_width.min(least_height).max(8.0);
    let mut places: HashMap<(i32, i32), Vec<Candidate>> = HashMap::new();
    let mut found = Vec::new();
    for one in tried {
        if found.len() == MOST_FRAMES {
            break;
        }
        let (from, to) = one.bounds();
        let middle = ((from + to) / 2.0 / cell).floor().as_ivec2();
        let is_known = (-1..=1).any(|x| {
            (-1..=1).any(|y| {
                let near = places.get(&(middle.x + x, middle.y + y));
                near.is_some_and(|near| {
                    near.iter()
                        .any(|known| known.shared(&one) > 0.85 * known.area().max(one.area()))
                })
            })
        });
        if !is_known {
            places.entry((middle.x, middle.y)).or_default().push(one);
            found.push(one);
        }
    }
    found
}

/// Find the panels of a sheet, in reading order: rows from the top, each
/// from left to right. Empty when nothing on the sheet looks like one.
///
/// A panel is four straight lines that meet, whatever is drawn over them
/// or beside them. Where lines could be put together in several ways (the
/// cells of a table, or the table; a picture, or the parts its horizon
/// divides it into), what makes the most panels of one size is taken.
pub fn find(sheet: &Frame) -> Vec<Panel> {
    if sheet.width < 64 || sheet.height < 64 {
        return Vec::new();
    }
    // Work on a smaller copy: panels are large things, and this smooths
    // away paper grain.
    let longest = sheet.width.max(sheet.height);
    let shrink = (f64::from(longest) / f64::from(WORKING_SIZE)).max(1.0);
    let small = sheet.resized(
        (f64::from(sheet.width) / shrink).round().max(64.0) as u32,
        (f64::from(sheet.height) / shrink).round().max(64.0) as u32,
    );
    let mut left = candidates(&Plane::greys(&small));
    left.sort_by(|a, b| b.outline.total_cmp(&a.outline));

    let mut kept: Vec<Candidate> = Vec::new();
    while !left.is_empty() {
        // The frames of each size there is that go together without
        // overlapping, the best drawn first.
        let mut sizes = BTreeMap::new();
        for one in &left {
            let size = one.size();
            let step = |length: f32| (length.ln() / 0.06).round() as i32;
            sizes.entry((step(size.x), step(size.y))).or_insert(*one);
        }
        let best = sizes
            .values()
            .map(|typical| {
                let mut group: Vec<Candidate> = Vec::new();
                for other in left.iter().filter(|other| other.is_like(typical)) {
                    if group.iter().all(|one| one.is_clear_of(other)) {
                        group.push(*other);
                    }
                }
                let area: f32 = group
                    .iter()
                    .map(|one| one.area() * one.outline.powi(4))
                    .sum();
                (area * (group.len() as f32).sqrt(), group)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("not empty");
        // Panels on a sheet are of a size. What is much smaller than the
        // rest is a logo or a tick box.
        let largest = kept.iter().map(Candidate::area).fold(0.0, f32::max);
        if best.1[0].area() * 5.0 >= largest {
            kept.extend(best.1);
            left.retain(|one| kept.iter().all(|known| known.is_clear_of(one)));
        } else {
            left.retain(|one| !one.is_like(&best.1[0]));
        }
    }

    // Back to the sheet's own pixels.
    let scale = Vec2::new(
        sheet.width as f32 / small.width as f32,
        sheet.height as f32 / small.height as f32,
    );
    let edge = Vec2::new(sheet.width as f32, sheet.height as f32);
    let panels = kept
        .into_iter()
        .map(|one| {
            let corners = one
                .corners
                .map(|corner| ((corner + 0.5) * scale).clamp(Vec2::ZERO, edge));
            let (from, to) = Candidate { corners, ..one }.bounds();
            let (from, to) = (from.round(), to.round());
            let [a, b, c, d] = corners;
            let off = (a.x - d.x)
                .abs()
                .max((b.x - c.x).abs())
                .max((a.y - b.y).abs())
                .max((c.y - d.y).abs());
            Panel {
                x: from.x as u32,
                y: from.y as u32,
                width: (to.x - from.x) as u32,
                height: (to.y - from.y) as u32,
                corners: (off > 0.015 * (to - from).min_element()).then_some(corners),
            }
        })
        .collect();
    in_reading_order(panels)
}

/// Cut a panel out of its sheet, straightened if it is at a slant.
pub fn cut(sheet: &Frame, panel: &Panel) -> Frame {
    let Some([a, b, c, d]) = panel.corners else {
        return sheet.cropped(panel.x, panel.y, panel.width, panel.height);
    };
    let width = ((b.distance(a) + c.distance(d)) / 2.0).round().max(1.0);
    let height = ((d.distance(a) + c.distance(b)) / 2.0).round().max(1.0);
    // The perspective map from the unit square to the four corners.
    let sum = a - b + c - d;
    let (e, f) = (b - c, d - c);
    let scale = e.perp_dot(f);
    let (g, h) = if scale.abs() > 1e-6 {
        (sum.perp_dot(f) / scale, e.perp_dot(sum) / scale)
    } else {
        (0.0, 0.0)
    };
    let (along, up) = (b - a + b * g, d - a + d * h);
    let mut picture = Frame::filled(width as u32, height as u32, [0, 0, 0]);
    let pixel = |x: f32, y: f32| {
        let x = (x.max(0.0) as u32).min(sheet.width - 1);
        let y = (y.max(0.0) as u32).min(sheet.height - 1);
        sheet.pixel(x, y).map(f32::from)
    };
    for y in 0..picture.height {
        for x in 0..picture.width {
            let (u, v) = ((x as f32 + 0.5) / width, (y as f32 + 0.5) / height);
            let at = (along * u + up * v + a) / (g * u + h * v + 1.0) - 0.5;
            let (base, part) = (at.floor(), at - at.floor());
            let corner = |right: f32, under: f32| pixel(base.x + right, base.y + under);
            let (p, q, r, s) = (
                corner(0.0, 0.0),
                corner(1.0, 0.0),
                corner(0.0, 1.0),
                corner(1.0, 1.0),
            );
            let to = ((y * picture.width + x) * 4) as usize;
            for channel in 0..3 {
                let top = p[channel] + (q[channel] - p[channel]) * part.x;
                let under = r[channel] + (s[channel] - r[channel]) * part.x;
                picture.rgba[to + channel] = (top + (under - top) * part.y).round() as u8;
            }
        }
    }
    picture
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
                corners: None,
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
                    corners: None,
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
            corners: None,
        });
        // A long thin box for the title, and a small tick box.
        sheet.frame(Panel {
            x: 100,
            y: 45,
            width: 1100,
            height: 40,
            corners: None,
        });
        sheet.frame(Panel {
            x: 1290,
            y: 50,
            width: 24,
            height: 24,
            corners: None,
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
                    corners: None,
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

    /// Photograph a sheet: lying at a slant on a dark table, lit from one
    /// side, a little out of focus and with the camera's noise. Gives the
    /// photograph, and where a point of the sheet is in it.
    fn photographed(sheet: &Frame) -> (Frame, impl Fn(Vec2) -> Vec2 + use<>) {
        let size = Vec2::new(sheet.width as f32, sheet.height as f32);
        // Further away at the top, and turned a little.
        let place = move |at: Vec2| {
            let (u, v) = (at.x / size.x, at.y / size.y);
            let depth = 1.0 + 0.18 * (1.0 - v) + 0.05 * u;
            Vec2::new(
                800.0 + (u - 0.5) * 1380.0 / depth + (v - 0.5) * -50.0,
                600.0 + (v - 0.52) * 1010.0 / depth + (u - 0.5) * 45.0,
            )
        };
        let mut photo = Frame::filled(1600, 1200, [52, 40, 31]);
        let mut random = Random(77);
        let mut hits = vec![0.0_f32; 1600 * 1200 * 2];
        for y in 0..sheet.height * 2 {
            for x in 0..sheet.width * 2 {
                let at = Vec2::new(x as f32, y as f32) / 2.0;
                let grey = f32::from(sheet.pixel(x / 2, y / 2)[0]);
                let to = place(at);
                let index = (to.y as usize * 1600 + to.x as usize) * 2;
                hits[index] += grey;
                hits[index + 1] += 1.0;
            }
        }
        for y in 1..1199_usize {
            for x in 1..1599_usize {
                let (mut sum, mut count) = (0.0, 0.0);
                for (ox, oy) in [(0, 0), (1, 0), (0, 1), (2, 1), (1, 2), (1, 1)] {
                    let index = ((y + oy - 1) * 1600 + x + ox - 1) * 2;
                    sum += hits[index];
                    count += hits[index + 1];
                }
                if count == 0.0 {
                    continue;
                }
                let light = 0.95 - 0.5 * (x as f32 / 1600.0) - 0.15 * (y as f32 / 1200.0);
                let noise = random.next(13) as f32 - 6.0;
                let grey = (sum / count * light + noise).clamp(0.0, 255.0) as u8;
                let at = (y * 1600 + x) * 4;
                photo.rgba[at..at + 3].copy_from_slice(&[grey; 3]);
            }
        }
        (photo, place)
    }

    #[test]
    fn finds_and_straightens_the_panels_of_a_photographed_sheet() {
        for (columns, rows) in [(3, 2), (4, 3)] {
            let (sheet, drawn) = storyboard(columns, rows);
            let (photo, place) = photographed(&sheet.frame);
            let found = find(&photo);
            assert_eq!(found.len(), drawn.len(), "{found:?}");
            for (found, drawn) in found.iter().zip(&drawn) {
                let corners = found.corners.expect("it is seen at a slant");
                let (x, y) = (drawn.x as f32, drawn.y as f32);
                let (w, h) = (drawn.width as f32, drawn.height as f32);
                let wanted = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                for (corner, (x, y)) in corners.iter().zip(wanted) {
                    let off = corner.distance(place(Vec2::new(x, y)));
                    assert!(off < 8.0, "{off} pixels off: {found:?}");
                }
            }
        }
    }

    #[test]
    fn finds_frames_that_drawings_and_arrows_run_across() {
        let (mut sheet, drawn) = storyboard(3, 2);
        for panel in &drawn {
            let (x, y) = (f64::from(panel.x), f64::from(panel.y));
            let (w, h) = (f64::from(panel.width), f64::from(panel.height));
            // Out through the side, the top and into the caption.
            sheet.line((x + w * 0.5, y + h * 0.5), (x + w + 30.0, y + h * 0.3), 50);
            sheet.line((x + w * 0.2, y + h * 0.7), (x + w * 0.4, y - 30.0), 50);
            sheet.line((x + w * 0.6, y + h * 0.8), (x + w * 0.7, y + h + 40.0), 50);
        }
        assert_found(&find(&sheet.frame), &drawn, 6);
    }

    #[test]
    fn finds_faint_pencil_frames() {
        let (mut sheet, drawn) = storyboard(3, 2);
        for value in &mut sheet.frame.rgba {
            // Nearly the paper's own brightness.
            *value = 200 + (u32::from(*value) * 40 / 255) as u8;
        }
        assert_found(&find(&sheet.frame), &drawn, 6);
    }

    #[test]
    fn a_slanted_panel_is_cut_out_upright() {
        // Dark below the line from corner to corner and light above it,
        // which stays so from wherever it is seen.
        let corners = [(20.0, 30.0), (170.0, 10.0), (180.0, 140.0), (30.0, 120.0)]
            .map(|(x, y)| Vec2::new(x, y));
        let mut sheet = Frame::filled(200, 150, [255, 0, 0]);
        let [a, b, c, d] = corners;
        for step in 0..400_000 {
            let (u, v) = ((step % 800) as f32 / 799.0, (step / 800) as f32 / 499.0);
            let at = a.lerp(b, u).lerp(d.lerp(c, u), v);
            let grey = if (c - a).perp_dot(at - a) > 0.0 {
                40
            } else {
                200
            };
            let index = ((at.y as u32 * 200 + at.x as u32) * 4) as usize;
            sheet.rgba[index..index + 3].copy_from_slice(&[grey; 3]);
        }
        let panel = Panel {
            x: 20,
            y: 10,
            width: 160,
            height: 130,
            corners: Some(corners),
        };
        let cut = cut(&sheet, &panel);
        for x in (15..cut.width - 15).step_by(10) {
            let y = x * cut.height / cut.width;
            assert_eq!(cut.pixel(x, y + 5), [40, 40, 40, 255]);
            assert_eq!(cut.pixel(x, y - 5), [200, 200, 200, 255]);
        }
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
                    corners: None,
                };
                sheet.sketch(
                    Panel {
                        x: cell.x + 10,
                        y: cell.y + 10,
                        width: 180,
                        height: 180,
                        corners: None,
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
                height: 200,
                corners: None,
            }
        );
        assert_eq!(
            cells[5],
            Panel {
                x: 400,
                y: 200,
                width: 200,
                height: 200,
                corners: None,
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
            corners: None,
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
