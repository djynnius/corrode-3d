//! Meshes and simple shapes.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use super::layer::{Prim, Property, Value};
use crate::scene::{Primitive, Vertex};

/// How values are handed out over a mesh.
#[derive(Clone, Copy, PartialEq)]
enum Spread {
    /// One for the whole mesh.
    Constant,
    /// One for each face.
    Face,
    /// One for each point.
    Point,
    /// One for each corner of each face.
    Corner,
}

/// Values over a mesh, `N` numbers each.
struct Spreadout<const N: usize> {
    values: Vec<[f64; N]>,
    indices: Option<Vec<i64>>,
    spread: Spread,
}

impl<const N: usize> Spreadout<N> {
    /// Which value a corner has.
    fn index(&self, face: usize, corner: usize, point: usize) -> usize {
        let index = match self.spread {
            Spread::Constant => 0,
            Spread::Face => face,
            Spread::Point => point,
            Spread::Corner => corner,
        };
        match &self.indices {
            Some(indices) => indices[index] as usize,
            None => index,
        }
    }
}

/// The value a property has at the scene's first moment.
pub fn now(property: &Property) -> Option<&Value> {
    let first = property.samples.first().map(|(_, value)| value);
    first
        .or(property.value.as_ref())
        .filter(|value| **value != Value::None)
}

pub fn get<'p>(prim: &'p Prim, name: &str) -> Option<&'p Value> {
    now(prim.properties.get(name)?)
}

pub fn number(prim: &Prim, name: &str) -> Option<f64> {
    get(prim, name)?.number()
}

pub fn word<'p>(prim: &'p Prim, name: &str) -> Option<&'p str> {
    get(prim, name)?.text()
}

fn spread_out<const N: usize>(
    prim: &Prim,
    name: &str,
    default: Spread,
    sizes: [usize; 3],
) -> Option<Spreadout<N>> {
    let property = prim.properties.get(name)?;
    let numbers = now(property)?.numbers()?;
    let values: Vec<[f64; N]> = numbers.as_chunks::<N>().0.to_vec();
    let spread = match property.metadata.get("interpolation").and_then(Value::text) {
        Some("constant") => Spread::Constant,
        Some("uniform") => Spread::Face,
        Some("vertex" | "varying") => Spread::Point,
        Some("faceVarying") => Spread::Corner,
        _ => default,
    };
    let indices = get(prim, &format!("{name}:indices")).and_then(Value::ints);
    let [faces, corners, points] = sizes;
    let needed = match spread {
        Spread::Constant => 1,
        Spread::Face => faces,
        Spread::Point => points,
        Spread::Corner => corners,
    };
    let sound = match &indices {
        Some(indices) => {
            let fits =
                |&index: &i64| usize::try_from(index).is_ok_and(|index| index < values.len());
            indices.len() >= needed && indices.iter().all(fits)
        }
        None => values.len() >= needed,
    };
    sound.then_some(Spreadout {
        values,
        indices,
        spread,
    })
}

pub struct Built {
    /// Triangles by group of faces, in the order the groups were given.
    /// Faces in no group are in a last one.
    pub groups: Vec<Primitive>,
    pub warnings: Vec<&'static str>,
    /// Whether the mesh carries colours of its own.
    pub has_colors: bool,
}

/// Build a `Mesh` prim, with its faces split into groups. Each group may
/// name the texture coordinates it wants.
pub fn build(
    prim: &Prim,
    groups: &[(Vec<i64>, Option<String>)],
    rest_uv: Option<&str>,
) -> Option<Built> {
    let points: Vec<DVec3> = get(prim, "points")?
        .numbers()?
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&point| DVec3::from(point))
        .collect();
    let counts = get(prim, "faceVertexCounts")?.ints()?;
    let corners = get(prim, "faceVertexIndices")?.ints()?;
    let mut warnings = Vec::new();

    // Where each face's corners begin. A face that names missing points
    // spoils itself only.
    let mut faces: Vec<std::ops::Range<usize>> = Vec::with_capacity(counts.len());
    let mut start = 0_usize;
    for &count in &counts {
        let end = start.checked_add(usize::try_from(count).ok()?)?;
        if end > corners.len() {
            warnings.push("a mesh with fewer corners than its faces need was cut short");
            break;
        }
        faces.push(start..end);
        start = end;
    }
    let sizes = [faces.len(), start, points.len()];
    let point_of = |corner: usize| {
        let point = usize::try_from(corners[corner]).ok();
        point.filter(|&point| point < points.len())
    };

    let is_left_handed = word(prim, "orientation") == Some("leftHanded");
    let is_subdivided = word(prim, "subdivisionScheme") != Some("none");
    if is_subdivided {
        warnings.push("subdivision surfaces are shown as their cage, with smoothed shading");
    }

    // The way a face looks, twice its area long.
    let facing = |face: &std::ops::Range<usize>| -> DVec3 {
        let mut sum = DVec3::ZERO;
        let Some(first) = point_of(face.start).map(|point| points[point]) else {
            return sum;
        };
        for corner in face.start + 1..face.end.saturating_sub(1) {
            if let (Some(a), Some(b)) = (point_of(corner), point_of(corner + 1)) {
                sum += (points[a] - first).cross(points[b] - first);
            }
        }
        if is_left_handed { -sum } else { sum }
    };
    let normals = spread_out::<3>(prim, "primvars:normals", Spread::Point, sizes)
        .or_else(|| spread_out::<3>(prim, "normals", Spread::Point, sizes))
        .unwrap_or_else(|| {
            let mut values;
            let spread = if is_subdivided {
                values = vec![[0.0; 3]; points.len()];
                for face in &faces {
                    let normal = facing(face);
                    for point in face.clone().filter_map(point_of) {
                        values[point] = (DVec3::from(values[point]) + normal).to_array();
                    }
                }
                Spread::Point
            } else {
                values = faces.iter().map(|face| facing(face).to_array()).collect();
                Spread::Face
            };
            Spreadout {
                values,
                indices: None,
                spread,
            }
        });
    let colors = spread_out::<3>(prim, "primvars:displayColor", Spread::Constant, sizes);

    let holes = get(prim, "holeIndices")
        .and_then(Value::ints)
        .unwrap_or_default();
    let mut group_of = vec![groups.len(); faces.len()];
    for hole in holes {
        if let Some(group) = usize::try_from(hole)
            .ok()
            .and_then(|face| group_of.get_mut(face))
        {
            *group = usize::MAX;
        }
    }
    for (index, (members, _)) in groups.iter().enumerate() {
        for &face in members {
            let group = usize::try_from(face)
                .ok()
                .and_then(|face| group_of.get_mut(face));
            if let Some(group) = group.filter(|group| **group == groups.len()) {
                *group = index;
            }
        }
    }

    // The coordinates each group asks for, or `st`, or the first there are.
    let uv_named = |name: Option<&str>| {
        let fallback = prim
            .properties
            .keys()
            .filter(|key| key.starts_with("primvars:") && !key.ends_with(":indices"))
            .filter(|key| {
                ["primvars:st", "primvars:UVMap", "primvars:map1"].contains(&key.as_str())
            });
        let wanted = name.map(|name| format!("primvars:{name}"));
        wanted
            .iter()
            .chain(fallback)
            .find_map(|name| spread_out::<2>(prim, name, Spread::Constant, sizes))
    };

    let mut built = Vec::with_capacity(groups.len() + 1);
    for group in 0..=groups.len() {
        let uvs = uv_named(groups.get(group).map_or(rest_uv, |(_, uv)| uv.as_deref()));
        let mut primitive = Primitive::default();
        let mut made: HashMap<[usize; 4], u32> = HashMap::new();
        for (face_index, face) in faces.iter().enumerate() {
            if group_of[face_index] != group || face.len() < 3 {
                continue;
            }
            let Some(outline) = face.clone().map(point_of).collect::<Option<Vec<usize>>>() else {
                continue;
            };
            let ring: Vec<u32> = face
                .clone()
                .zip(&outline)
                .map(|(corner, &point)| {
                    let normal = normals.index(face_index, corner, point);
                    let uv = uvs.as_ref().map(|uvs| uvs.index(face_index, corner, point));
                    let color = colors
                        .as_ref()
                        .map(|colors| colors.index(face_index, corner, point));
                    let key = [point, normal, uv.unwrap_or(0), color.unwrap_or(0)];
                    *made.entry(key).or_insert_with(|| {
                        let normal = DVec3::from(normals.values[normal]).normalize_or(DVec3::Y);
                        // Pictures start at the bottom in USD and at the top
                        // here.
                        let uv = uvs.as_ref().zip(uv).map_or([0.0; 2], |(uvs, index)| {
                            let [u, v] = uvs.values[index];
                            [u as f32, (1.0 - v) as f32]
                        });
                        let mut vertex = Vertex::new(
                            points[point].as_vec3().into(),
                            normal.as_vec3().into(),
                            uv,
                        );
                        if let Some((colors, index)) = colors.as_ref().zip(color) {
                            let [r, g, b] = colors.values[index].map(|value| value as f32);
                            vertex.color = [r, g, b, 1.0];
                        }
                        primitive.vertices.push(vertex);
                        primitive.vertices.len() as u32 - 1
                    })
                })
                .collect();
            let outline: Vec<DVec3> = outline.into_iter().map(|point| points[point]).collect();
            for [a, b, c] in triangles(&outline) {
                let (b, c) = if is_left_handed { (c, b) } else { (b, c) };
                primitive.indices.extend([ring[a], ring[b], ring[c]]);
            }
        }
        built.push(primitive);
    }
    Some(Built {
        groups: built,
        warnings,
        has_colors: colors.is_some(),
    })
}

/// Cut a flat outline into triangles, dents and all.
fn triangles(outline: &[DVec3]) -> Vec<[usize; 3]> {
    let count = outline.len();
    let fan = || (1..count - 1).map(|i| [0, i, i + 1]).collect::<Vec<_>>();
    if count == 3 {
        return fan();
    }
    // Look at it square on.
    let normal: DVec3 = (1..count - 1)
        .map(|i| (outline[i] - outline[0]).cross(outline[i + 1] - outline[0]))
        .sum();
    let Some(normal) = normal.try_normalize() else {
        return fan();
    };
    let across = normal.any_orthonormal_vector();
    let up = normal.cross(across);
    let flat: Vec<DVec2> = outline
        .iter()
        .map(|&point| {
            let offset = point - outline[0];
            DVec2::new(offset.dot(across), offset.dot(up))
        })
        .collect();
    let turn = |a: usize, b: usize, c: usize| (flat[b] - flat[a]).perp_dot(flat[c] - flat[a]);
    if (0..count).all(|i| turn(i, (i + 1) % count, (i + 2) % count) >= 0.0) {
        return fan();
    }
    // Cut off one corner at a time, each time one with nothing inside it.
    let mut left: Vec<usize> = (0..count).collect();
    let mut cut = Vec::with_capacity(count - 2);
    while left.len() > 3 {
        let size = left.len();
        let ear = (0..size).find(|&i| {
            let [a, b, c] = [left[(i + size - 1) % size], left[i], left[(i + 1) % size]];
            turn(a, b, c) > 0.0
                && left
                    .iter()
                    .filter(|point| ![a, b, c].contains(point))
                    .all(|&point| {
                        turn(a, b, point) < 0.0
                            || turn(b, c, point) < 0.0
                            || turn(c, a, point) < 0.0
                    })
        });
        // An outline that crosses itself has no right answer.
        let ear = ear.unwrap_or(1);
        cut.push([
            left[(ear + size - 1) % size],
            left[ear],
            left[(ear + 1) % size],
        ]);
        left.remove(ear);
    }
    cut.push([left[0], left[1], left[2]]);
    cut
}

/// The triangles of `Cube`, `Sphere` and the other shapes USD gives by
/// their measurements.
pub fn shape(prim: &Prim) -> Option<Primitive> {
    let size = |name: &str, default: f64| number(prim, name).unwrap_or(default);
    let radius = |default| size("radius", default);
    let round = |profile: &[[f64; 4]]| Some(turned(profile, word(prim, "axis").unwrap_or("Z")));
    match prim.kind.as_str() {
        "Cube" => {
            let side = size("size", 2.0) as f32;
            crate::shapes::cuboid(side, side, side).primitives.pop()
        }
        "Plane" => {
            let (width, length) = (size("width", 2.0), size("length", 2.0));
            let mut flat = crate::shapes::plane(width as f32, length as f32)
                .primitives
                .pop()?;
            // Ours faces up Y with its length along Z.
            let to = word(prim, "axis").unwrap_or("Z").to_owned();
            turn_to(&mut flat, &to);
            Some(flat)
        }
        "Sphere" => crate::shapes::sphere(radius(1.0) as f32, 64)
            .primitives
            .pop(),
        "Cylinder" => {
            let (r, h) = (radius(1.0), size("height", 2.0) / 2.0);
            round(&[
                [0.0, h, 0.0, 1.0],
                [r, h, 0.0, 1.0],
                [r, h, 1.0, 0.0],
                [r, -h, 1.0, 0.0],
                [r, -h, 0.0, -1.0],
                [0.0, -h, 0.0, -1.0],
            ])
        }
        "Cone" => {
            let (r, h) = (radius(1.0), size("height", 2.0) / 2.0);
            let (out, up) = DVec2::new(2.0 * h, r).normalize_or(DVec2::X).into();
            round(&[
                [0.0, h, out, up],
                [r, -h, out, up],
                [r, -h, 0.0, -1.0],
                [0.0, -h, 0.0, -1.0],
            ])
        }
        "Capsule" => {
            let (r, h) = (radius(0.5), size("height", 1.0) / 2.0);
            let half = |from: f64, middle: f64| {
                (0..=16).map(move |step| {
                    let (out, up) = (from + f64::from(step) / 16.0 * PI / 2.0).sin_cos();
                    [r * out, middle + r * up, out, up]
                })
            };
            round(&half(0.0, h).chain(half(PI / 2.0, -h)).collect::<Vec<_>>())
        }
        _ => None,
    }
}

/// Turn a profile round an axis. Each of its points is a distance from the
/// axis, a height along it, and which way the surface faces there. It runs
/// from the top down.
fn turned(profile: &[[f64; 4]], axis: &str) -> Primitive {
    const AROUND: u32 = 64;
    let mut shape = Primitive::default();
    for (row, &[radius, height, out, up]) in profile.iter().enumerate() {
        let v = row as f32 / (profile.len() - 1) as f32;
        for step in 0..=AROUND {
            let u = f64::from(step) / f64::from(AROUND);
            let (sin, cos) = (u * TAU).sin_cos();
            shape.vertices.push(Vertex::new(
                [radius * sin, height, radius * cos].map(|value| value as f32),
                [out * sin, up, out * cos].map(|value| value as f32),
                [u as f32, v],
            ));
        }
    }
    for row in 0..profile.len() - 1 {
        // Two points in one place are an edge, not a band.
        if profile[row][..2] == profile[row + 1][..2] {
            continue;
        }
        for step in 0..AROUND {
            let a = row as u32 * (AROUND + 1) + step;
            let b = a + AROUND + 1;
            if profile[row][0] > 0.0 {
                shape.indices.extend([a, b, a + 1]);
            }
            if profile[row + 1][0] > 0.0 {
                shape.indices.extend([a + 1, b, b + 1]);
            }
        }
    }
    turn_to(&mut shape, axis);
    shape
}

/// Turn a shape built up the Y axis to stand along another.
fn turn_to(shape: &mut Primitive, axis: &str) {
    let turn = |[x, y, z]: [f32; 3]| match axis {
        "X" => [y, z, x],
        "Y" => [x, y, z],
        _ => [z, x, y],
    };
    for vertex in &mut shape.vertices {
        vertex.position = turn(vertex.position);
        vertex.normal = turn(vertex.normal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_a_dented_outline_without_covering_the_dent() {
        // An arrowhead: four corners, the last pushed in past the middle.
        let outline = [[0.0, 0.0], [2.0, 3.0], [0.0, 1.0], [-2.0, 3.0]]
            .map(|[x, y]: [f64; 2]| DVec3::new(x, y, 5.0));
        for start in 0..4 {
            let mut outline = outline;
            outline.rotate_left(start);
            let area: f64 = triangles(&outline)
                .iter()
                .map(|&[a, b, c]| {
                    let cross = (outline[b] - outline[a]).cross(outline[c] - outline[a]);
                    assert!(
                        cross.z > 0.0,
                        "from {start}: a triangle the wrong way round"
                    );
                    cross.length() / 2.0
                })
                .sum();
            assert!((area - 2.0).abs() < 1e-12, "from {start}: {area}");
        }
    }

    #[test]
    fn shapes_are_closed_and_face_out() {
        for (kind, axis, volume) in [
            ("Cylinder", "Z", TAU),
            ("Cylinder", "X", TAU),
            ("Cone", "Y", TAU / 3.0),
            ("Capsule", "Z", PI / 4.0 + PI / 6.0),
            ("Cube", "Z", 8.0),
            ("Sphere", "Z", 4.0 / 3.0 * PI),
        ] {
            let mut prim = Prim {
                kind: kind.into(),
                ..Prim::default()
            };
            prim.properties.entry("axis".into()).or_default().value =
                Some(Value::Text(axis.into()));
            let shape = shape(&prim).unwrap();
            let at =
                |index: u32| DVec3::from(shape.vertices[index as usize].position.map(f64::from));
            let mut sum = 0.0;
            for &[a, b, c] in shape.indices.as_chunks::<3>().0 {
                let (pa, pb, pc) = (at(a), at(b), at(c));
                let cross = (pb - pa).cross(pc - pa);
                let normal = DVec3::from(shape.vertices[a as usize].normal.map(f64::from));
                assert!(cross.dot(normal) >= 0.0, "{kind}: a face looks in");
                sum += pa.dot(cross) / 6.0;
            }
            assert!(
                (sum - volume).abs() < volume * 0.01,
                "{kind}: {sum} for {volume}"
            );
        }
    }
}
