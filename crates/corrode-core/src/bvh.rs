//! A tree of boxes around a scene's triangles, so that a ray can find what
//! it hits without testing every triangle.
//!
//! The tree is laid out for walking without a stack, which shaders lack:
//! nodes are stored parent first, then everything under the left child,
//! then everything under the right. Each node says where to go if the ray
//! misses its box; on a hit, the next node in the list is the right one.

use glam::Vec3;

/// The most triangles a leaf holds.
pub const LEAF_SIZE: usize = 4;
const BINS: usize = 12;

/// One box of the tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub min: Vec3,
    pub max: Vec3,
    /// The node to go to when a ray misses this one. Equal to the number
    /// of nodes when there is nowhere left to go.
    pub miss: u32,
    /// For a leaf: the first of its triangles in [`Bvh::order`], and how
    /// many it holds.
    pub leaf: Option<(u32, u32)>,
}

/// A tree over a list of triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bvh {
    pub nodes: Vec<Node>,
    /// Indices into the list of triangles the tree was built from, in the
    /// order leaves refer to them.
    pub order: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    fn add(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    fn join(&mut self, other: &Self) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Half the surface area, which is what the cost of a split depends on.
    fn area(&self) -> f32 {
        let size = (self.max - self.min).max(Vec3::ZERO);
        size.x * size.y + size.y * size.z + size.z * size.x
    }
}

struct Builder<'a> {
    bounds: Vec<Bounds>,
    centers: Vec<Vec3>,
    order: &'a mut [u32],
    nodes: Vec<Node>,
}

impl Builder<'_> {
    /// Build the part of the tree over `order[first..first + count]`.
    fn build(&mut self, first: usize, count: usize) {
        let mut all = Bounds::EMPTY;
        let mut centers = Bounds::EMPTY;
        for &triangle in &self.order[first..first + count] {
            all.join(&self.bounds[triangle as usize]);
            centers.add(self.centers[triangle as usize]);
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            min: all.min,
            max: all.max,
            miss: 0,
            leaf: Some((first as u32, count as u32)),
        });
        if count <= LEAF_SIZE {
            return;
        }

        // Split across the direction the triangles are most spread in,
        // at whichever of a few evenly spaced places gives the two halves
        // the least surface for the triangles they hold.
        let extent = centers.max - centers.min;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        let mut middle = first + count / 2;
        if extent[axis] > 0.0 {
            let scale = BINS as f32 / extent[axis];
            let bin_of = |center: Vec3| {
                (((center[axis] - centers.min[axis]) * scale) as usize).min(BINS - 1)
            };
            let mut bins = [(Bounds::EMPTY, 0_usize); BINS];
            for &triangle in &self.order[first..first + count] {
                let bin = &mut bins[bin_of(self.centers[triangle as usize])];
                bin.0.join(&self.bounds[triangle as usize]);
                bin.1 += 1;
            }
            // Cost of the right-hand side for each place to split.
            let mut right_cost = [0.0_f32; BINS];
            let (mut running, mut held) = (Bounds::EMPTY, 0);
            for bin in (1..BINS).rev() {
                running.join(&bins[bin].0);
                held += bins[bin].1;
                right_cost[bin] = running.area() * held as f32;
            }
            let (mut running, mut held) = (Bounds::EMPTY, 0);
            let mut best = (f32::INFINITY, 0);
            for bin in 1..BINS {
                running.join(&bins[bin - 1].0);
                held += bins[bin - 1].1;
                let cost = running.area() * held as f32 + right_cost[bin];
                if held > 0 && held < count && cost < best.0 {
                    best = (cost, bin);
                }
            }
            if best.0.is_finite() {
                // Move the triangles of the left-hand bins to the front.
                let slice = &mut self.order[first..first + count];
                let mut left = 0;
                for index in 0..slice.len() {
                    if bin_of(self.centers[slice[index] as usize]) < best.1 {
                        slice.swap(left, index);
                        left += 1;
                    }
                }
                middle = first + left;
            } else {
                self.sort_along(first, count, axis);
            }
        }
        // Triangles all in one place cannot be told apart, so they are
        // simply dealt into two halves.

        self.nodes[node].leaf = None;
        self.build(first, middle - first);
        self.build(middle, first + count - middle);
    }

    fn sort_along(&mut self, first: usize, count: usize, axis: usize) {
        let centers = &self.centers;
        self.order[first..first + count]
            .sort_by(|a, b| centers[*a as usize][axis].total_cmp(&centers[*b as usize][axis]));
    }
}

impl Bvh {
    /// Build a tree over triangles given by their corners.
    pub fn build(triangles: &[[Vec3; 3]]) -> Self {
        if triangles.is_empty() {
            return Self::default();
        }
        let bounds: Vec<Bounds> = triangles
            .iter()
            .map(|corners| {
                let mut bounds = Bounds::EMPTY;
                for corner in corners {
                    bounds.add(*corner);
                }
                bounds
            })
            .collect();
        let centers = bounds
            .iter()
            .map(|bounds| (bounds.min + bounds.max) * 0.5)
            .collect();
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        let mut builder = Builder {
            bounds,
            centers,
            order: &mut order,
            nodes: Vec::new(),
        };
        builder.build(0, triangles.len());
        let mut nodes = builder.nodes;

        // Work out where a ray goes after missing each node: for a left
        // child, its sibling; for a right child, wherever its parent goes.
        let end = nodes.len() as u32;
        let mut pending = vec![(0_usize, end)];
        while let Some((node, miss)) = pending.pop() {
            nodes[node].miss = miss;
            if nodes[node].leaf.is_none() {
                // The right child follows everything under the left one,
                // which ends where the left child's own miss link will
                // point. Find it by walking the left subtree's size.
                let right = subtree_end(&nodes, node + 1);
                pending.push((node + 1, right as u32));
                pending.push((right, miss));
            }
        }
        Self { nodes, order }
    }

    /// The nearest triangle a ray meets within `reach`, as its place in
    /// [`Bvh::order`] and the distance, walking the tree the way the
    /// shader does. `triangles` is the list the tree was built from.
    pub fn first_hit(
        &self,
        triangles: &[[Vec3; 3]],
        origin: Vec3,
        direction: Vec3,
        reach: f32,
    ) -> Option<(u32, f32)> {
        let inverse = direction.recip();
        let mut best: Option<(u32, f32)> = None;
        let mut reach = reach;
        let mut node = 0;
        while node < self.nodes.len() {
            let current = &self.nodes[node];
            let near = (current.min - origin) * inverse;
            let far = (current.max - origin) * inverse;
            let enter = near.min(far).max_element().max(0.0);
            let leave = near.max(far).min_element().min(reach);
            if enter <= leave {
                if let Some((first, count)) = current.leaf {
                    for place in first..first + count {
                        let corners = &triangles[self.order[place as usize] as usize];
                        if let Some(distance) = hit_triangle(origin, direction, corners)
                            && distance < reach
                        {
                            reach = distance;
                            best = Some((place, distance));
                        }
                    }
                }
                node += 1;
            } else {
                node = current.miss as usize;
            }
        }
        best
    }
}

/// The index just past the last node under `node`, counting itself.
fn subtree_end(nodes: &[Node], node: usize) -> usize {
    // Each inner node has exactly two children, so a subtree ends when
    // one more leaf than inner node has been passed.
    let mut open = 1;
    let mut at = node;
    while open > 0 {
        if nodes[at].leaf.is_none() {
            open += 1;
        } else {
            open -= 1;
        }
        at += 1;
    }
    at
}

/// How far along a ray it meets a triangle, if it does.
pub fn hit_triangle(origin: Vec3, direction: Vec3, corners: &[Vec3; 3]) -> Option<f32> {
    let edge1 = corners[1] - corners[0];
    let edge2 = corners[2] - corners[0];
    let p = direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1e-20 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let offset = origin - corners[0];
    let u = offset.dot(p) * inverse;
    let q = offset.cross(edge1);
    let v = direction.dot(q) * inverse;
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = edge2.dot(q) * inverse;
    (distance > 0.0).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers from 0 to 1 that are the same on every run.
    struct Random(u32);

    impl Random {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let word = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
            ((word >> 22) ^ word) as f32 / u32::MAX as f32
        }

        fn point(&mut self, scale: f32) -> Vec3 {
            (Vec3::new(self.next(), self.next(), self.next()) - 0.5) * scale
        }
    }

    fn soup(count: usize, seed: u32) -> Vec<[Vec3; 3]> {
        let mut random = Random(seed);
        (0..count)
            .map(|_| {
                let corner = random.point(20.0);
                [
                    corner,
                    corner + random.point(2.0),
                    corner + random.point(2.0),
                ]
            })
            .collect()
    }

    fn check(bvh: &Bvh, triangles: &[[Vec3; 3]]) {
        // Every triangle is in exactly one leaf.
        let mut seen = vec![0; triangles.len()];
        for node in &bvh.nodes {
            if let Some((first, count)) = node.leaf {
                assert!(count as usize <= LEAF_SIZE && count > 0);
                for place in first..first + count {
                    let triangle = bvh.order[place as usize] as usize;
                    seen[triangle] += 1;
                    for corner in triangles[triangle] {
                        assert!(corner.cmpge(node.min).all() && corner.cmple(node.max).all());
                    }
                }
            }
        }
        assert!(seen.iter().all(|count| *count == 1));
        // Miss links only ever go forwards, so a walk always ends.
        for (index, node) in bvh.nodes.iter().enumerate() {
            assert!(node.miss as usize > index && node.miss as usize <= bvh.nodes.len());
        }
        // A tree of n leaves has n - 1 inner nodes.
        let leaves = bvh.nodes.iter().filter(|node| node.leaf.is_some()).count();
        assert_eq!(bvh.nodes.len(), leaves * 2 - 1);
    }

    #[test]
    fn holds_every_triangle_once() {
        for count in [1, 2, 4, 5, 9, 100, 3000] {
            let triangles = soup(count, count as u32);
            let bvh = Bvh::build(&triangles);
            check(&bvh, &triangles);
        }
        assert!(Bvh::build(&[]).nodes.is_empty());
    }

    #[test]
    fn copes_with_triangles_all_in_one_place() {
        let one = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let triangles = vec![one; 37];
        let bvh = Bvh::build(&triangles);
        check(&bvh, &triangles);
        // And with many in a row along one axis, at the same height.
        let row: Vec<[Vec3; 3]> = (0..50)
            .map(|index| {
                let shift = Vec3::X * index as f32;
                [shift, shift + Vec3::X, shift + Vec3::Z]
            })
            .collect();
        check(&Bvh::build(&row), &row);
    }

    #[test]
    fn finds_the_same_hits_as_testing_every_triangle() {
        let triangles = soup(2000, 7);
        let bvh = Bvh::build(&triangles);
        let mut random = Random(99);
        let mut hits = 0;
        for _ in 0..2000 {
            let origin = random.point(30.0);
            let direction = random.point(2.0).normalize();
            let expected = triangles
                .iter()
                .filter_map(|corners| hit_triangle(origin, direction, corners))
                .min_by(f32::total_cmp);
            let found = bvh.first_hit(&triangles, origin, direction, f32::INFINITY);
            match (expected, found) {
                (Some(expected), Some((place, distance))) => {
                    hits += 1;
                    assert_eq!(expected, distance);
                    let corners = &triangles[bvh.order[place as usize] as usize];
                    assert_eq!(hit_triangle(origin, direction, corners), Some(distance));
                }
                (None, None) => {}
                other => panic!("{other:?}"),
            }
        }
        assert!(hits > 200, "{hits}");
    }

    #[test]
    fn nothing_beyond_reach_is_hit() {
        let triangles = vec![[
            Vec3::new(-1.0, -1.0, 5.0),
            Vec3::new(1.0, -1.0, 5.0),
            Vec3::new(0.0, 1.0, 5.0),
        ]];
        let bvh = Bvh::build(&triangles);
        assert_eq!(
            bvh.first_hit(&triangles, Vec3::ZERO, Vec3::Z, 10.0),
            Some((0, 5.0))
        );
        assert_eq!(bvh.first_hit(&triangles, Vec3::ZERO, Vec3::Z, 4.0), None);
        assert_eq!(
            bvh.first_hit(&triangles, Vec3::ZERO, Vec3::NEG_Z, 10.0),
            None
        );
        // A ray along an axis, where dividing by its direction gives
        // infinities.
        assert_eq!(
            bvh.first_hit(&triangles, Vec3::new(0.0, 0.0, -3.0), Vec3::Z, 100.0),
            Some((0, 8.0))
        );
    }
}
