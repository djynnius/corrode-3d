//! Working out where a camera stood from marks on a picture.
//!
//! Given a few places in a picture and where each is in the world (floor
//! corners, a door frame, the top and foot of something of known height),
//! this finds the position, direction and focal length of the camera that
//! saw them there. Corrode does not find the marks: whoever reads the
//! picture supplies them.

use corrode_core::glam::{DMat3, DQuat, DVec2, DVec3};

/// A place in the picture and the place in the world it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Pixels from the picture's top left corner.
    pub image: DVec2,
    /// Metres.
    pub world: DVec3,
}

/// A straight edge in the picture and the edge in the world it shows. The
/// ends need not be the same ends: only that both lie along the same line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub image: [DVec2; 2],
    pub world: [DVec3; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// Size of the picture in pixels.
    pub width: f64,
    pub height: f64,
    pub points: Vec<Point>,
    pub lines: Vec<Line>,
    /// The picture's width over the distance from lens to film, if the
    /// lens is known: the film's width divided by the focal length.
    pub known_width_over_focal: Option<f64>,
}

/// A camera, as the solver sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: DVec3,
    pub rotation: DQuat,
    /// Focal length in pixels of the picture.
    pub focal_px: f64,
}

impl Pose {
    pub fn forward(&self) -> DVec3 {
        self.rotation * DVec3::NEG_Z
    }

    /// Where a place in the world falls in a picture of a size, and how
    /// far in front of the camera it is.
    pub fn project(&self, world: DVec3, width: f64, height: f64) -> (DVec2, f64) {
        let local = self.rotation.inverse() * (world - self.position);
        let depth = -local.z;
        let safe = depth.max(1e-9);
        (
            DVec2::new(
                width / 2.0 + self.focal_px * local.x / safe,
                height / 2.0 - self.focal_px * local.y / safe,
            ),
            depth,
        )
    }

    /// The camera's roll: how far its horizon is tipped, in degrees,
    /// counted the way a shot's `dutch_deg` is.
    pub fn roll_deg(&self) -> f64 {
        let level = looking_along(self.forward());
        let right = (level.inverse() * self.rotation) * DVec3::X;
        -right.y.atan2(right.x).to_degrees()
    }

    /// Degrees the camera looks up (positive) or down.
    pub fn tilt_deg(&self) -> f64 {
        self.forward().y.clamp(-1.0, 1.0).asin().to_degrees()
    }
}

/// A camera looking along a direction with its horizon level.
pub fn looking_along(forward: DVec3) -> DQuat {
    let back = -forward.normalize_or(DVec3::NEG_Z);
    let mut right = DVec3::Y.cross(back);
    if right.length_squared() < 1e-12 {
        // Straight up or down: any heading is level.
        right = DVec3::X;
    }
    let right = right.normalize();
    let up = back.cross(right);
    DQuat::from_mat3(&DMat3::from_cols(right, up, back)).normalize()
}

/// What the solver found.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub pose: Pose,
    /// How far, in pixels, each mark is from where the camera puts it:
    /// points first, then lines.
    pub errors_px: Vec<f64>,
    pub rms_px: f64,
    pub worst_px: f64,
    /// How far the camera's position would move, in metres, if the marks
    /// were each a pixel off. Large means the marks do not pin it down.
    pub position_slack_m: f64,
    pub warnings: Vec<String>,
}

const BEHIND: f64 = 1e4;

/// The distance of every mark from where a camera puts it, two numbers a
/// mark.
fn residuals(marks: &Marks, pose: &Pose, out: &mut Vec<f64>) {
    out.clear();
    for point in &marks.points {
        let (at, depth) = pose.project(point.world, marks.width, marks.height);
        if depth <= 1e-6 {
            // Behind the camera: far wrong, and worse the further behind.
            out.extend([BEHIND * (1.0 - depth), BEHIND]);
        } else {
            out.extend([at.x - point.image.x, at.y - point.image.y]);
        }
    }
    for line in &marks.lines {
        let along = (line.image[1] - line.image[0]).normalize_or_zero();
        let across = DVec2::new(-along.y, along.x);
        for end in line.world {
            let (at, depth) = pose.project(end, marks.width, marks.height);
            if depth <= 1e-6 {
                out.push(BEHIND * (1.0 - depth));
            } else {
                out.push((at - line.image[0]).dot(across));
            }
        }
    }
}

fn cost(residuals: &[f64]) -> f64 {
    residuals.iter().map(|r| r * r).sum()
}

/// A pose nudged by a step: three of position, three of turning, and one
/// of focal length (as a ratio).
fn stepped(pose: &Pose, step: &[f64; 7], scale: f64, free_focal: bool) -> Pose {
    let turn = DVec3::new(step[3], step[4], step[5]);
    Pose {
        position: pose.position + DVec3::new(step[0], step[1], step[2]) * scale,
        rotation: (pose.rotation * DQuat::from_scaled_axis(turn)).normalize(),
        focal_px: if free_focal {
            pose.focal_px * step[6].clamp(-2.0, 2.0).exp()
        } else {
            pose.focal_px
        },
    }
}

/// Solve `a x = b` for a small system. `None` if it has no one answer.
fn solve(mut a: [[f64; 7]; 7], mut b: [f64; 7], size: usize) -> Option<[f64; 7]> {
    for column in 0..size {
        let pivot =
            (column..size).max_by(|&i, &j| a[i][column].abs().total_cmp(&a[j][column].abs()))?;
        if a[pivot][column].abs() < 1e-300 {
            return None;
        }
        a.swap(column, pivot);
        b.swap(column, pivot);
        for row in column + 1..size {
            let factor = a[row][column] / a[column][column];
            for k in column..size {
                a[row][k] -= factor * a[column][k];
            }
            b[row] -= factor * b[column];
        }
    }
    let mut x = [0.0; 7];
    for row in (0..size).rev() {
        let mut sum = b[row];
        for k in row + 1..size {
            sum -= a[row][k] * x[k];
        }
        x[row] = sum / a[row][row];
    }
    x.iter().all(|value| value.is_finite()).then_some(x)
}

struct Fit {
    pose: Pose,
    cost: f64,
    /// JᵀJ at the pose.
    normal: [[f64; 7]; 7],
}

/// Improve a pose until it stops getting better (Levenberg-Marquardt).
fn refine(marks: &Marks, start: Pose, scale: f64, rounds: usize) -> Fit {
    let free_focal = marks.known_width_over_focal.is_none();
    let size = if free_focal { 7 } else { 6 };
    let mut pose = start;
    let mut now = Vec::new();
    let mut tried = Vec::new();
    residuals(marks, &pose, &mut now);
    let mut best = cost(&now);
    let mut damping = 1e-3;
    let mut normal = [[0.0; 7]; 7];

    for _ in 0..rounds {
        // How each number changes with each step, by trying small ones.
        let mut jacobian = vec![[0.0; 7]; now.len()];
        for parameter in 0..size {
            let mut step = [0.0; 7];
            const SMALL: f64 = 1e-6;
            step[parameter] = SMALL;
            residuals(marks, &stepped(&pose, &step, scale, free_focal), &mut tried);
            let ahead = tried.clone();
            step[parameter] = -SMALL;
            residuals(marks, &stepped(&pose, &step, scale, free_focal), &mut tried);
            for (row, (ahead, behind)) in jacobian.iter_mut().zip(ahead.iter().zip(&tried)) {
                row[parameter] = (ahead - behind) / (2.0 * SMALL);
            }
        }
        let mut gradient = [0.0; 7];
        normal = [[0.0; 7]; 7];
        for (row, residual) in jacobian.iter().zip(&now) {
            for i in 0..size {
                gradient[i] -= row[i] * residual;
                for j in 0..size {
                    normal[i][j] += row[i] * row[j];
                }
            }
        }

        let mut improved = false;
        for _ in 0..12 {
            let mut damped = normal;
            for (i, row) in damped.iter_mut().enumerate().take(size) {
                row[i] += damping * (normal[i][i] + 1e-9);
            }
            let Some(step) = solve(damped, gradient, size) else {
                damping *= 10.0;
                continue;
            };
            let candidate = stepped(&pose, &step, scale, free_focal);
            residuals(marks, &candidate, &mut tried);
            let candidate_cost = cost(&tried);
            if candidate_cost < best {
                let gain = best - candidate_cost;
                pose = candidate;
                std::mem::swap(&mut now, &mut tried);
                let done = gain < 1e-14 * best.max(1e-30);
                best = candidate_cost;
                damping = (damping / 5.0).max(1e-12);
                improved = !done;
                break;
            }
            damping *= 10.0;
        }
        if !improved {
            break;
        }
    }
    Fit {
        pose,
        cost: best,
        normal,
    }
}

/// Find the camera that saw the marks where they are.
pub fn solve_camera(marks: &Marks) -> Result<Match, String> {
    if !(marks.width > 0.0 && marks.height > 0.0) {
        return Err("the picture's size must be given".into());
    }
    let free_focal = marks.known_width_over_focal.is_none();
    // Each point pins two numbers and each line two; there are six to
    // find for where the camera is and how it is turned, and one for the
    // lens.
    let pinned = 2 * (marks.points.len() + marks.lines.len());
    let needed = if free_focal { 7 } else { 6 };
    if pinned < needed {
        let lens = if free_focal { " or give the lens" } else { "" };
        return Err(format!(
            "these marks are too few to place a camera: points {} and lines {} pin {pinned} \
             numbers and {needed} are needed. Mark at least {} points{lens}.",
            marks.points.len(),
            marks.lines.len(),
            needed.div_ceil(2),
        ));
    }
    for line in &marks.lines {
        if (line.image[1] - line.image[0]).length() < 1.0
            || (line.world[1] - line.world[0]).length() < 1e-6
        {
            return Err("a line needs two different ends, in the picture and in the world".into());
        }
    }
    let places: Vec<DVec3> = marks
        .points
        .iter()
        .map(|point| point.world)
        .chain(marks.lines.iter().flat_map(|line| line.world))
        .collect();
    let middle = places.iter().sum::<DVec3>() / places.len() as f64;
    let reach = places
        .iter()
        .map(|place| (*place - middle).length())
        .fold(0.0, f64::max);
    if reach < 1e-6 {
        return Err("the marks are all at one place in the world".into());
    }

    // Try from all around, near and far, wide and long, and keep the
    // camera that fits best.
    let focals: Vec<f64> = match marks.known_width_over_focal {
        Some(width_over_focal) => vec![marks.width / width_over_focal],
        None => [0.6, 1.2, 2.6].iter().map(|f| f * marks.width).collect(),
    };
    let mut starts = Vec::new();
    const DIRECTIONS: usize = 30;
    for index in 0..DIRECTIONS {
        // Evenly over a sphere.
        let y = 1.0 - 2.0 * (index as f64 + 0.5) / DIRECTIONS as f64;
        let around = index as f64 * 2.399_963_229_728_653;
        let ring = (1.0 - y * y).sqrt();
        let away = DVec3::new(ring * around.cos(), y, ring * around.sin());
        for distance in [1.5, 3.5, 9.0] {
            for &focal_px in &focals {
                starts.push(Pose {
                    position: middle + away * reach * distance,
                    rotation: looking_along(-away),
                    focal_px,
                });
            }
        }
    }
    let mut fits: Vec<Fit> = starts
        .into_iter()
        .map(|start| refine(marks, start, reach, 25))
        .collect();
    fits.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let mut finished: Vec<Fit> = fits
        .into_iter()
        .take(8)
        .map(|fit| refine(marks, fit.pose, reach, 300))
        .collect();
    finished.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let best = &finished[0];
    let pose = best.pose;

    let mut all = Vec::new();
    residuals(marks, &pose, &mut all);
    let mut errors_px: Vec<f64> = all[..2 * marks.points.len()]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[x, y]| x.hypot(*y))
        .collect();
    errors_px.extend(
        all[2 * marks.points.len()..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[a, b]| a.abs().max(b.abs())),
    );
    let rms_px = (best.cost / all.len() as f64).sqrt();
    let worst_px = errors_px.iter().copied().fold(0.0, f64::max);
    if all.iter().any(|value| value.abs() >= BEHIND) {
        return Err("no camera sees all of these marks in front of it; check them".into());
    }

    // How firmly the marks hold the camera: with every mark a pixel off,
    // how far could it move?
    let size = if free_focal { 7 } else { 6 };
    let mut slack: f64 = 0.0;
    let mut loose = false;
    for axis in 0..3 {
        let mut unit = [0.0; 7];
        unit[axis] = 1.0;
        match solve(best.normal, unit, size) {
            Some(column) if column[axis] >= 0.0 => slack += column[axis],
            _ => loose = true,
        }
    }
    let position_slack_m = if loose {
        f64::INFINITY
    } else {
        slack.sqrt() * reach
    };

    let mut warnings = Vec::new();
    let distance = (pose.position - middle).length();
    let diagonal = marks.width.hypot(marks.height);
    if rms_px > diagonal * 0.01 {
        warnings.push(format!(
            "the marks do not agree on one camera: they are {rms_px:.1} pixels off on average. \
             The worst is mark {}; check it and the others",
            errors_px
                .iter()
                .position(|error| *error == worst_px)
                .unwrap_or(0)
                + 1
        ));
    }
    if pinned == needed {
        warnings.push(
            "these are only just enough marks to place a camera, so nothing checks them: \
             one more would show up a mistake"
                .into(),
        );
    }
    if position_slack_m > distance * 0.02 {
        warnings.push(format!(
            "the marks hold the camera loosely: a pixel's error in them moves it about {}. \
             Marks spread wider over the picture, and at different depths and heights, \
             hold it better{}",
            if position_slack_m.is_finite() {
                format!("{position_slack_m:.2} m")
            } else {
                "any distance".into()
            },
            if free_focal {
                "; so does giving the lens"
            } else {
                ""
            }
        ));
    }
    // Another camera somewhere else that fits nearly as well.
    let rival = finished[1..].iter().find(|other| {
        (other.pose.position - pose.position).length() > distance * 0.05
            && other.cost.sqrt() < (best.cost.sqrt() * 1.5).max(diagonal * 0.002)
    });
    if let Some(rival) = rival {
        let at = rival.pose.position;
        warnings.push(format!(
            "another camera, at ({:.2}, {:.2}, {:.2}), fits these marks nearly as well; \
             more marks would tell them apart",
            at.x, at.y, at.z
        ));
    }

    Ok(Match {
        pose,
        errors_px,
        rms_px,
        worst_px,
        position_slack_m,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (1920.0, 1080.0);

    fn camera(position: [f64; 3], look_at: [f64; 3], roll_deg: f64, focal_px: f64) -> Pose {
        let position = DVec3::from(position);
        Pose {
            position,
            rotation: looking_along(DVec3::from(look_at) - position)
                * DQuat::from_rotation_z(-roll_deg.to_radians()),
            focal_px,
        }
    }

    /// A room: floor corners, a door frame and the top of a table.
    fn room() -> Vec<DVec3> {
        [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 0.0, -5.0],
            [0.0, 0.0, -5.0],
            [1.0, 2.1, -5.0],
            [1.9, 2.1, -5.0],
            [2.5, 0.75, -2.0],
            [3.3, 0.75, -2.6],
        ]
        .map(DVec3::from)
        .to_vec()
    }

    fn seen(pose: &Pose, places: &[DVec3]) -> Vec<Point> {
        places
            .iter()
            .map(|&world| {
                let (image, depth) = pose.project(world, SIZE.0, SIZE.1);
                assert!(depth > 0.0);
                Point { image, world }
            })
            .collect()
    }

    fn marks(points: Vec<Point>) -> Marks {
        Marks {
            width: SIZE.0,
            height: SIZE.1,
            points,
            ..Marks::default()
        }
    }

    fn close(found: &Pose, truth: &Pose, metres: f64, degrees: f64, focal: f64) {
        assert!(
            (found.position - truth.position).length() < metres,
            "{:?} not {:?}",
            found.position,
            truth.position
        );
        let apart = found.forward().angle_between(truth.forward()).to_degrees();
        assert!(apart < degrees, "looks {apart} degrees off");
        assert!((found.roll_deg() - truth.roll_deg()).abs() < degrees);
        assert!(
            (found.focal_px / truth.focal_px - 1.0).abs() < focal,
            "{} not {}",
            found.focal_px,
            truth.focal_px
        );
    }

    #[test]
    fn finds_a_camera_from_exact_marks() {
        for truth in [
            camera([2.0, 1.6, 3.0], [2.0, 1.0, -3.0], 0.0, 1500.0),
            camera([-1.5, 2.4, 2.0], [2.5, 0.5, -3.0], 0.0, 900.0),
            camera([6.0, 0.4, 1.0], [2.0, 1.2, -3.5], 7.0, 2600.0),
            camera([2.2, 6.0, -1.0], [2.0, 0.0, -2.6], -12.0, 1200.0),
        ] {
            let found = solve_camera(&marks(seen(&truth, &room()))).unwrap();
            assert!(found.rms_px < 1e-3, "{}", found.rms_px);
            close(&found.pose, &truth, 1e-3, 0.01, 1e-4);
            assert_eq!(found.warnings, Vec::<String>::new());
            assert_eq!(found.errors_px.len(), 8);
            assert!(found.position_slack_m < 0.05);
        }
    }

    #[test]
    fn roll_and_tilt_read_the_way_a_shot_gives_them() {
        let level = camera([0.0, 1.5, 4.0], [0.0, 1.5, 0.0], 0.0, 1000.0);
        assert!(level.roll_deg().abs() < 1e-9 && level.tilt_deg().abs() < 1e-9);
        let tipped = camera([0.0, 1.5, 4.0], [0.0, 0.0, 0.0], 10.0, 1000.0);
        assert!((tipped.roll_deg() - 10.0).abs() < 1e-9);
        assert!((tipped.tilt_deg() + 20.556).abs() < 0.01);
        // What is ahead is in the middle; what is up is higher in the
        // picture; what is to the right is to the right.
        let (middle, depth) = level.project(DVec3::new(0.0, 1.5, 0.0), SIZE.0, SIZE.1);
        assert!((middle - DVec2::new(960.0, 540.0)).length() < 1e-9);
        assert!((depth - 4.0).abs() < 1e-12);
        let (up, _) = level.project(DVec3::new(1.0, 2.5, 0.0), SIZE.0, SIZE.1);
        assert!(up.x > 960.0 && up.y < 540.0);
        // A quarter of the way to the edge at 4 m is 1 m for this lens.
        assert!((up.x - 960.0 - 250.0).abs() < 1e-9);
    }

    #[test]
    fn marks_a_few_pixels_off_still_give_much_the_same_camera() {
        let truth = camera([-1.5, 2.4, 2.0], [2.5, 0.5, -3.0], 0.0, 1100.0);
        let mut points = seen(&truth, &room());
        // Each mark out by up to two pixels, the same way every run.
        for (index, point) in points.iter_mut().enumerate() {
            let turn = index as f64 * 2.4;
            point.image += DVec2::new(turn.cos(), turn.sin()) * 2.0;
        }
        let found = solve_camera(&marks(points)).unwrap();
        assert!(found.rms_px > 0.3 && found.rms_px < 3.0, "{}", found.rms_px);
        close(&found.pose, &truth, 0.15, 1.0, 0.04);
        assert_eq!(found.warnings, Vec::<String>::new());
    }

    #[test]
    fn a_wrong_mark_is_pointed_out() {
        let truth = camera([2.0, 1.6, 3.0], [2.0, 1.0, -3.0], 0.0, 1500.0);
        let mut points = seen(&truth, &room());
        points[4].image += DVec2::new(260.0, -180.0);
        let found = solve_camera(&marks(points)).unwrap();
        assert!(found.rms_px > 15.0);
        let warning = &found.warnings[0];
        assert!(warning.contains("do not agree on one camera"), "{warning}");
        assert!(warning.contains("mark 5"), "{warning}");
    }

    #[test]
    fn a_known_lens_needs_fewer_marks_and_lines_count_too() {
        let truth = camera([1.0, 1.7, 2.5], [2.2, 0.8, -3.0], 0.0, 1400.0);
        let places = room();
        // Three points alone cannot give the lens as well.
        let error = solve_camera(&marks(seen(&truth, &places[..3]))).unwrap_err();
        assert!(
            error.contains("Mark at least 4 points or give the lens"),
            "{error}"
        );

        // With the lens known they can place the camera, though with
        // nothing to spare.
        let mut three = marks(seen(&truth, &[places[0], places[2], places[4]]));
        three.known_width_over_focal = Some(SIZE.0 / 1400.0);
        let found = solve_camera(&three).unwrap();
        assert!(found.rms_px < 1e-3);
        assert!(
            found
                .warnings
                .iter()
                .any(|w| w.contains("only just enough"))
        );

        // Edges do as well as corners: the floor's far edge, a door jamb
        // and the table's edge, marked anywhere along them.
        let edge = |a: DVec3, b: DVec3, from: f64, to: f64| {
            let (start, _) = truth.project(a.lerp(b, from), SIZE.0, SIZE.1);
            let (end, _) = truth.project(a.lerp(b, to), SIZE.0, SIZE.1);
            Line {
                image: [start, end],
                world: [a, b],
            }
        };
        let with_lines = Marks {
            points: seen(&truth, &[places[0], places[1], places[6]]),
            lines: vec![
                edge(places[2], places[3], 0.2, 0.7),
                edge(places[4], DVec3::new(1.0, 0.0, -5.0), 0.1, 0.9),
                edge(places[6], places[7], -0.5, 1.4),
            ],
            ..marks(Vec::new())
        };
        let found = solve_camera(&with_lines).unwrap();
        assert!(found.rms_px < 1e-3, "{}", found.rms_px);
        close(&found.pose, &truth, 1e-3, 0.01, 1e-4);
        assert_eq!(found.errors_px.len(), 6);
    }

    #[test]
    fn marks_that_cannot_pin_a_camera_say_so() {
        let truth = camera([2.0, 1.6, 0.0], [2.0, 1.0, -5.0], 0.0, 1500.0);
        // Only the far wall, seen square on and from a way back: how far
        // back and how long the lens cannot be told apart.
        let wall = [
            [1.0, 2.1, -5.0],
            [1.9, 2.1, -5.0],
            [1.0, 0.0, -5.0],
            [1.9, 0.0, -5.0],
            [3.0, 1.0, -5.0],
        ]
        .map(DVec3::from);
        let found = solve_camera(&marks(seen(&truth, &wall))).unwrap();
        assert!(found.rms_px < 0.5);
        assert!(
            found.warnings.iter().any(|w| w.contains("loosely")),
            "{:?}",
            found.warnings
        );
        // Told the lens, the same marks hold it firmly.
        let mut known = marks(seen(&truth, &wall));
        known.known_width_over_focal = Some(SIZE.0 / 1500.0);
        let found = solve_camera(&known).unwrap();
        close(&found.pose, &truth, 0.02, 0.1, 1e-9);
        assert!(!found.warnings.iter().any(|w| w.contains("loosely")));

        let mut none = marks(Vec::new());
        assert!(solve_camera(&none).unwrap_err().contains("too few"));
        none.points = vec![
            Point {
                image: DVec2::new(5.0, 5.0),
                world: DVec3::ONE,
            };
            5
        ];
        assert!(
            solve_camera(&none)
                .unwrap_err()
                .contains("all at one place")
        );
        none.width = 0.0;
        assert!(solve_camera(&none).unwrap_err().contains("size"));
    }
}
