//! Plans and elevations: a set drawn from above or from the side, with
//! its lights and the cameras of its shots.
//!
//! A drawing is a list of simple marks in metres, which can be written as
//! SVG or drawn into a picture.

use corrode_core::frame::Frame;
use corrode_core::glam::{Vec2, Vec3};
use corrode_core::scene::View as CameraView;

use crate::burnin::{draw_text, text_width};
use crate::project::LightType;
use crate::stage::Stage;

/// The side a set is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// From above, with the far end of the set (-Z) at the top.
    Top,
    /// From the front (+Z), looking at the far end.
    Front,
    /// From the right (+X).
    Right,
}

impl Side {
    /// Where a place in the world falls on the paper, in metres, with y
    /// running down.
    pub fn flat(self, at: Vec3) -> Vec2 {
        match self {
            Self::Top => Vec2::new(at.x, at.z),
            Self::Front => Vec2::new(at.x, -at.y),
            Self::Right => Vec2::new(-at.z, -at.y),
        }
    }
}

type Color = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    /// A closed shape. `fill` is a colour and how solid it is, 0 to 1.
    Shape {
        corners: Vec<Vec2>,
        fill: Option<(Color, f32)>,
        edge: Option<Color>,
    },
    Line {
        from: Vec2,
        to: Vec2,
        color: Color,
        dashed: bool,
    },
    /// A dot of a size in pixels, whatever the scale.
    Dot {
        at: Vec2,
        radius_px: f32,
        color: Color,
    },
    Words {
        at: Vec2,
        text: String,
        color: Color,
    },
}

/// A camera to draw: where it starts, and where it ends up if it moves.
#[derive(Clone, Debug)]
pub struct PlanCamera {
    pub label: String,
    pub start: CameraView,
    pub end: Option<CameraView>,
    /// Width of the picture over its height.
    pub aspect: f32,
    /// How far out to draw what the camera takes in: to its subject, say.
    pub reach_m: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    marks: Vec<Mark>,
    /// The part of the paper everything fits in: least and greatest.
    min: Vec2,
    max: Vec2,
}

const PAPER: Color = [246, 245, 240];
const GRID: Color = [226, 224, 216];
const INK: Color = [40, 42, 48];
const FLOOR: Color = [214, 210, 198];
const SOLID: Color = [150, 150, 156];
const PERSON: Color = [176, 112, 96];
const LIGHT: Color = [214, 150, 20];
const CAMERA: Color = [36, 96, 190];

/// The outline round a handful of points (their convex hull).
fn hull(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| (*a - *b).length_squared() < 1e-10);
    if points.len() < 3 {
        return points;
    }
    let turn = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut round: Vec<Vec2> = Vec::new();
    for pass in 0..2 {
        let start = round.len();
        let order: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 {
            Box::new(points.iter())
        } else {
            Box::new(points.iter().rev())
        };
        for &point in order {
            while round.len() >= start + 2
                && turn(round[round.len() - 2], round[round.len() - 1], point) <= 1e-9
            {
                round.pop();
            }
            round.push(point);
        }
        round.pop();
    }
    round
}

/// The corners, a way out, of what a camera takes in.
fn sight(view: &CameraView, aspect: f32, reach: f32) -> [Vec3; 4] {
    use corrode_core::scene::Projection;
    let (half_height, half_width) = match view.projection {
        Projection::Perspective { yfov, .. } => {
            let half = (yfov / 2.0).tan() * reach;
            (half, half * aspect)
        }
        Projection::Orthographic { ymag, .. } => (ymag, ymag * aspect),
    };
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        view.position + view.rotation * Vec3::new(x * half_width, y * half_height, -reach)
    })
}

impl Drawing {
    /// Draw a set with its lights and some cameras.
    pub fn of(stage: &Stage, cameras: &[PlanCamera], side: Side) -> Self {
        let mut marks = Vec::new();
        let flat = |at: Vec3| side.flat(at);
        let mut seen: Vec<Vec2> = Vec::new();

        // Biggest first, so that small things are drawn on top.
        let mut objects: Vec<_> = stage.objects.iter().collect();
        objects.sort_by(|a, b| {
            let size = |object: &&crate::stage::StageObject| object.bounds().size().length();
            size(b).total_cmp(&size(a))
        });
        let mut labels = Vec::new();
        for object in objects {
            let corners = hull(object.box_corners().map(flat).to_vec());
            seen.extend(&corners);
            let bounds = object.bounds();
            let size = bounds.size();
            // Flat things underfoot are floor; people are people.
            let (color, solid) = if object.figure_height.is_some() {
                (PERSON, 0.9)
            } else if size.y < 0.05 {
                (FLOOR, 0.6)
            } else {
                (SOLID, 0.55)
            };
            let middle = flat(bounds.center());
            if corners.len() >= 3 {
                marks.push(Mark::Shape {
                    corners,
                    fill: Some((color, solid)),
                    edge: Some(INK),
                });
            } else if let [from, to] = corners[..] {
                marks.push(Mark::Line {
                    from,
                    to,
                    color: INK,
                    dashed: false,
                });
            }
            if object.figure_height.is_some() && side == Side::Top {
                // A tick the way the person faces.
                marks.push(Mark::Line {
                    from: middle,
                    to: middle + flat(object.facing()) * 0.45,
                    color: INK,
                    dashed: false,
                });
            }
            if size.y >= 0.05 {
                labels.push(Mark::Words {
                    at: middle,
                    text: object.id.clone(),
                    color: INK,
                });
            }
        }

        // What has been seen so far is the set itself: lights that are
        // far off, as suns are, are drawn at its edge.
        let (low, high) = seen.iter().fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(low, high), at| (low.min(*at), high.max(*at)),
        );
        let (middle, across) = if seen.is_empty() {
            (Vec2::ZERO, 4.0)
        } else {
            ((low + high) / 2.0, (high - low).max_element().max(1.0))
        };
        for light in &stage.lights {
            let along = flat(light.position + light.direction) - flat(light.position);
            let along = along.normalize_or_zero();
            let at = match light.kind {
                LightType::Sun => middle - along * across * 0.55,
                _ => flat(light.position),
            };
            if let Some((_, outer)) = light.cone {
                // The spread of a spot, a couple of metres out.
                let reach = 2.0;
                let spread = outer.clamp(-1.0, 1.0).acos().tan().min(4.0) * reach;
                let side_a = light.direction.any_orthonormal_vector();
                let side_b = light.direction.cross(side_a);
                let mut rim = vec![flat(light.position)];
                for step in 0..16 {
                    let turn = step as f32 / 16.0 * std::f32::consts::TAU;
                    rim.push(flat(
                        light.position
                            + light.direction * reach
                            + (side_a * turn.cos() + side_b * turn.sin()) * spread,
                    ));
                }
                marks.push(Mark::Shape {
                    corners: hull(rim),
                    fill: Some((LIGHT, 0.18)),
                    edge: None,
                });
            }
            if light.kind != LightType::Point && along != Vec2::ZERO {
                marks.push(Mark::Line {
                    from: at,
                    to: at + along * 0.8,
                    color: LIGHT,
                    dashed: false,
                });
            }
            marks.push(Mark::Dot {
                at,
                radius_px: 5.0,
                color: LIGHT,
            });
            labels.push(Mark::Words {
                at: at + Vec2::new(0.12, -0.12),
                text: light.id.clone(),
                color: LIGHT,
            });
            seen.push(at);
        }

        for camera in cameras {
            let wedge = |view: &CameraView| {
                let mut corners = sight(view, camera.aspect, camera.reach_m.max(0.5))
                    .map(flat)
                    .to_vec();
                corners.push(flat(view.position));
                hull(corners)
            };
            if let Some(end) = &camera.end {
                marks.push(Mark::Shape {
                    corners: wedge(end),
                    fill: None,
                    edge: Some(CAMERA),
                });
                marks.push(Mark::Line {
                    from: flat(camera.start.position),
                    to: flat(end.position),
                    color: CAMERA,
                    dashed: true,
                });
                marks.push(Mark::Dot {
                    at: flat(end.position),
                    radius_px: 3.0,
                    color: CAMERA,
                });
                seen.push(flat(end.position));
            }
            marks.push(Mark::Shape {
                corners: wedge(&camera.start),
                fill: Some((CAMERA, 0.14)),
                edge: Some(CAMERA),
            });
            let at = flat(camera.start.position);
            marks.push(Mark::Dot {
                at,
                radius_px: 6.0,
                color: CAMERA,
            });
            labels.push(Mark::Words {
                at: at + Vec2::new(0.12, 0.12),
                text: camera.label.clone(),
                color: CAMERA,
            });
            seen.push(at);
        }
        marks.extend(labels);

        let (mut min, mut max) = seen.iter().fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(low, high), at| (low.min(*at), high.max(*at)),
        );
        if seen.is_empty() {
            (min, max) = (Vec2::splat(-1.0), Vec2::splat(1.0));
        }
        // A little room all round, and never a paper of no size.
        let room = ((max - min).max_element() * 0.06).max(0.4);
        Self {
            marks,
            min: min - Vec2::splat(room),
            max: max + Vec2::splat(room),
        }
    }

    /// Width and height of the paper in metres.
    pub fn size_m(&self) -> Vec2 {
        self.max - self.min
    }

    /// Lines every metre across the paper, as pairs of ends.
    fn grid(&self) -> Vec<(Vec2, Vec2)> {
        let mut lines = Vec::new();
        // Past a hundred lines the grid is only noise.
        if (self.max - self.min).max_element() > 100.0 {
            return lines;
        }
        let mut x = self.min.x.ceil();
        while x <= self.max.x {
            lines.push((Vec2::new(x, self.min.y), Vec2::new(x, self.max.y)));
            x += 1.0;
        }
        let mut y = self.min.y.ceil();
        while y <= self.max.y {
            lines.push((Vec2::new(self.min.x, y), Vec2::new(self.max.x, y)));
            y += 1.0;
        }
        lines
    }

    /// The drawing as SVG, `width` pixels wide. Each square of the grid
    /// is a metre.
    pub fn to_svg(&self, width: u32) -> String {
        let size = self.size_m();
        let scale = width as f32 / size.x;
        let height = (size.y * scale).ceil();
        let at = |point: Vec2| (point - self.min) * scale;
        let rgb = |[r, g, b]: Color| format!("rgb({r},{g},{b})");
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
             viewBox=\"0 0 {width} {height}\" font-family=\"sans-serif\" font-size=\"13\">\n\
             <rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
            rgb(PAPER)
        );
        for (from, to) in self.grid() {
            let (a, b) = (at(from), at(to));
            svg.push_str(&format!(
                "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\"/>\n",
                a.x,
                a.y,
                b.x,
                b.y,
                rgb(GRID)
            ));
        }
        for mark in &self.marks {
            match mark {
                Mark::Shape {
                    corners,
                    fill,
                    edge,
                } => {
                    let points: Vec<String> = corners
                        .iter()
                        .map(|corner| {
                            let p = at(*corner);
                            format!("{:.1},{:.1}", p.x, p.y)
                        })
                        .collect();
                    let fill = match fill {
                        Some((color, solid)) => {
                            format!("fill=\"{}\" fill-opacity=\"{solid}\"", rgb(*color))
                        }
                        None => "fill=\"none\"".into(),
                    };
                    let edge = edge.map_or(String::new(), |color| {
                        format!(" stroke=\"{}\" stroke-width=\"1.5\"", rgb(color))
                    });
                    svg.push_str(&format!(
                        "<polygon points=\"{}\" {fill}{edge}/>\n",
                        points.join(" ")
                    ));
                }
                Mark::Line {
                    from,
                    to,
                    color,
                    dashed,
                } => {
                    let (a, b) = (at(*from), at(*to));
                    let dash = if *dashed {
                        " stroke-dasharray=\"6 4\""
                    } else {
                        ""
                    };
                    svg.push_str(&format!(
                        "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\" \
                         stroke-width=\"2\"{dash}/>\n",
                        a.x,
                        a.y,
                        b.x,
                        b.y,
                        rgb(*color)
                    ));
                }
                Mark::Dot {
                    at: place,
                    radius_px,
                    color,
                } => {
                    let p = at(*place);
                    svg.push_str(&format!(
                        "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{radius_px}\" fill=\"{}\"/>\n",
                        p.x,
                        p.y,
                        rgb(*color)
                    ));
                }
                Mark::Words {
                    at: place,
                    text,
                    color,
                } => {
                    let p = at(*place);
                    let text = text
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;");
                    svg.push_str(&format!(
                        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{}\">{text}</text>\n",
                        p.x,
                        p.y,
                        rgb(*color)
                    ));
                }
            }
        }
        // A bar a metre long, bottom left.
        svg.push_str(&format!(
            "<line x1=\"12\" y1=\"{0}\" x2=\"{1:.1}\" y2=\"{0}\" stroke=\"{2}\" stroke-width=\"3\"/>\n\
             <text x=\"12\" y=\"{3}\" fill=\"{2}\">1 m</text>\n</svg>\n",
            height - 12.0,
            12.0 + scale,
            rgb(INK),
            height - 18.0,
        ));
        svg
    }

    /// The drawing as a picture that fits within `width` by `height`
    /// pixels, on paper of exactly that size.
    pub fn to_frame(&self, width: u32, height: u32) -> Frame {
        let mut frame = Frame::filled(width.max(1), height.max(1), PAPER);
        let size = self.size_m();
        let scale = (width as f32 / size.x).min(height as f32 / size.y);
        let slack = Vec2::new(width as f32, height as f32) - size * scale;
        let at = |point: Vec2| (point - self.min) * scale + slack / 2.0;
        let letters = (width.min(height) / 420).max(1);

        for (from, to) in self.grid() {
            line(&mut frame, at(from), at(to), GRID, 1.0, false);
        }
        for mark in &self.marks {
            match mark {
                Mark::Shape {
                    corners,
                    fill,
                    edge,
                } => {
                    let corners: Vec<Vec2> = corners.iter().map(|corner| at(*corner)).collect();
                    if let Some((color, solid)) = fill {
                        fill_shape(&mut frame, &corners, *color, *solid);
                    }
                    if let Some(color) = edge {
                        for (index, from) in corners.iter().enumerate() {
                            let to = corners[(index + 1) % corners.len()];
                            line(&mut frame, *from, to, *color, 1.5, false);
                        }
                    }
                }
                Mark::Line {
                    from,
                    to,
                    color,
                    dashed,
                } => line(&mut frame, at(*from), at(*to), *color, 2.0, *dashed),
                Mark::Dot {
                    at: place,
                    radius_px,
                    color,
                } => {
                    let centre = at(*place);
                    let radius = radius_px * letters as f32;
                    let reach = radius.ceil() as i64;
                    for dy in -reach..=reach {
                        for dx in -reach..=reach {
                            if ((dx * dx + dy * dy) as f32) <= radius * radius {
                                blend(
                                    &mut frame,
                                    centre.x as i64 + dx,
                                    centre.y as i64 + dy,
                                    *color,
                                    1.0,
                                );
                            }
                        }
                    }
                }
                Mark::Words {
                    at: place,
                    text,
                    color,
                } => {
                    let p = at(*place);
                    // Kept on the paper.
                    let most = i64::from(width.saturating_sub(text_width(text, letters) + 2));
                    let x = (p.x as i64 + 2).clamp(0, most.max(0));
                    draw_text(&mut frame, x, p.y as i64 + 2, letters, text, *color);
                }
            }
        }
        // A bar a metre long, bottom left.
        let y = height as f32 - 10.0 * letters as f32;
        let x = 6.0 * letters as f32;
        line(
            &mut frame,
            Vec2::new(x, y),
            Vec2::new(x + scale, y),
            INK,
            2.0 * letters as f32,
            false,
        );
        draw_text(
            &mut frame,
            x as i64,
            (y - 10.0 * letters as f32) as i64,
            letters,
            "1 M",
            INK,
        );
        frame
    }
}

fn blend(frame: &mut Frame, x: i64, y: i64, color: Color, solid: f32) {
    if x < 0 || y < 0 || x >= i64::from(frame.width) || y >= i64::from(frame.height) {
        return;
    }
    let index = (y as usize * frame.width as usize + x as usize) * 4;
    for channel in 0..3 {
        let under = f32::from(frame.rgba[index + channel]);
        let over = f32::from(color[channel]);
        frame.rgba[index + channel] = (under + (over - under) * solid).round() as u8;
    }
}

fn line(frame: &mut Frame, from: Vec2, to: Vec2, color: Color, width: f32, dashed: bool) {
    let length = (to - from).length();
    if !length.is_finite() || length > 100_000.0 {
        return;
    }
    let steps = (length * 2.0).ceil().max(1.0) as usize;
    let half = ((width - 1.0) / 2.0).max(0.0).ceil() as i64;
    for step in 0..=steps {
        let along = step as f32 / steps as f32;
        // Six pixels on, four off.
        if dashed && (along * length) % 10.0 > 6.0 {
            continue;
        }
        let at = from.lerp(to, along);
        for dy in -half..=half {
            for dx in -half..=half {
                let (x, y) = (at.x.round() as i64 + dx, at.y.round() as i64 + dy);
                if x >= 0 && y >= 0 && x < i64::from(frame.width) && y < i64::from(frame.height) {
                    let index = (y as usize * frame.width as usize + x as usize) * 4;
                    frame.rgba[index..index + 3].copy_from_slice(&color);
                }
            }
        }
    }
}

/// Fill a shape, row by row.
fn fill_shape(frame: &mut Frame, corners: &[Vec2], color: Color, solid: f32) {
    if corners.len() < 3 {
        return;
    }
    let top = corners
        .iter()
        .map(|c| c.y)
        .fold(f32::MAX, f32::min)
        .floor()
        .max(0.0) as i64;
    let bottom = corners
        .iter()
        .map(|c| c.y)
        .fold(f32::MIN, f32::max)
        .ceil()
        .min(frame.height as f32) as i64;
    for row in top..bottom {
        let y = row as f32 + 0.5;
        let mut crossings: Vec<f32> = Vec::new();
        for (index, a) in corners.iter().enumerate() {
            let b = corners[(index + 1) % corners.len()];
            if (a.y <= y) != (b.y <= y) {
                crossings.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
            }
        }
        crossings.sort_by(f32::total_cmp);
        for pair in crossings.as_chunks::<2>().0 {
            let from = pair[0].round().max(0.0) as i64;
            let to = pair[1].round().min(frame.width as f32) as i64;
            for x in from..to {
                blend(frame, x, row, color, solid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{EXAMPLE, Project};
    use corrode_core::glam::Quat;
    use corrode_core::scene::Projection;

    fn diner() -> Stage {
        let project = Project::from_json(EXAMPLE).unwrap();
        Stage::build(&project.sets["diner"], std::path::Path::new(".")).unwrap()
    }

    fn camera(position: [f32; 3]) -> CameraView {
        CameraView {
            position: Vec3::from(position),
            rotation: Quat::IDENTITY,
            projection: Projection::Perspective {
                yfov: 0.5,
                znear: 0.1,
            },
            lens: None,
        }
    }

    #[test]
    fn the_outline_round_points_leaves_out_those_inside() {
        let square = hull(vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(2.0, 2.0),
            Vec2::new(0.0, 2.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 0.0),
        ]);
        assert_eq!(square.len(), 4);
        assert!(!square.contains(&Vec2::new(1.0, 1.0)));
        // All in a row is a line, not a shape.
        let row = hull(vec![Vec2::ZERO, Vec2::X, Vec2::X * 2.0]);
        assert!(row.len() <= 2, "{row:?}");
    }

    #[test]
    fn each_side_lays_the_world_flat_its_own_way() {
        let at = Vec3::new(1.0, 2.0, -3.0);
        // From above, further away is higher up the paper.
        assert_eq!(Side::Top.flat(at), Vec2::new(1.0, -3.0));
        // From the front and the side, up is up.
        assert_eq!(Side::Front.flat(at), Vec2::new(1.0, -2.0));
        assert_eq!(Side::Right.flat(at), Vec2::new(3.0, -2.0));
    }

    #[test]
    fn a_plan_holds_the_set_its_lights_and_its_cameras() {
        let stage = diner();
        let cameras = [PlanCamera {
            label: "1A".into(),
            start: camera([0.0, 1.5, 4.0]),
            end: Some(camera([1.0, 1.5, 3.0])),
            aspect: 2.39,
            reach_m: 3.5,
        }];
        let drawing = Drawing::of(&stage, &cameras, Side::Top);
        // The floor is 8 by 6 and the camera stands a metre off it.
        let size = drawing.size_m();
        assert!(size.x > 8.0 && size.x < 10.5, "{size}");
        assert!(size.y > 7.0 && size.y < 9.5, "{size}");

        let svg = drawing.to_svg(900);
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        for word in [
            "MARA", "JOE", "counter", "key", "pendant", "window", "1A", "1 m",
        ] {
            assert!(svg.contains(&format!(">{word}</text>")), "no {word}");
        }
        // The floor is not named: it is what everything stands on.
        assert!(!svg.contains(">floor</text>"));
        assert!(
            svg.contains("stroke-dasharray"),
            "the move is a dashed line"
        );
        // Seven objects, a spot's spread and two camera wedges.
        assert_eq!(svg.matches("<polygon").count(), 10);

        // Without cameras there is less to draw, and less room is needed.
        let bare = Drawing::of(&stage, &[], Side::Top);
        assert!(bare.size_m().y < size.y);
        assert!(!bare.to_svg(900).contains("stroke-dasharray"));

        // From the front the set is as high as its walls.
        let front = Drawing::of(&stage, &cameras, Side::Front);
        assert!(
            front.size_m().y > 3.0 && front.size_m().y < 5.5,
            "{}",
            front.size_m()
        );
        // Names with marks in them are made safe.
        let mut odd = diner();
        odd.objects[4].id = "<cup & saucer>".into();
        assert!(
            Drawing::of(&odd, &[], Side::Top)
                .to_svg(600)
                .contains("&lt;cup &amp; saucer&gt;")
        );
    }

    #[test]
    fn a_plan_can_be_drawn_as_a_picture() {
        let stage = diner();
        let cameras = [PlanCamera {
            label: "1A".into(),
            start: camera([0.0, 1.5, 4.0]),
            end: None,
            aspect: 2.39,
            reach_m: 3.5,
        }];
        let drawing = Drawing::of(&stage, &cameras, Side::Top);
        let picture = drawing.to_frame(800, 600);
        assert_eq!((picture.width, picture.height), (800, 600));
        let count = |color: Color| {
            picture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[..3] == color)
                .count()
        };
        // Paper, ink for outlines, blue for the camera,
        // amber for the lights.
        assert!(count(PAPER) > 800 * 600 / 4);
        assert!(count(INK) > 800);
        assert!(count(CAMERA) > 150);
        assert!(count(LIGHT) > 150);
        // The camera is below the set on the paper: nearer the viewer.
        let rows: Vec<u32> = (0..600)
            .filter(|&y| (0..800).any(|x| picture.pixel(x, y)[..3] == CAMERA))
            .collect();
        assert!(*rows.last().unwrap() > 450, "{rows:?}");
        // Nothing to draw is still a sheet of paper.
        let empty = Stage::build(&Default::default(), std::path::Path::new(".")).unwrap();
        let blank = Drawing::of(&empty, &[], Side::Top).to_frame(64, 64);
        assert_eq!(blank.pixel(20, 20)[..3], PAPER);
    }
}
