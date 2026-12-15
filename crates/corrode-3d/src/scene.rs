use std::sync::atomic::{AtomicU64, Ordering};

use corrode_core::glam::{EulerRot, Mat4, Quat, Vec3};
use corrode_core::import;
use corrode_core::scene::{
    Environment, Light, LightKind, Material, Mesh, Node as RawNode, Primitive, Scene as RawScene,
    Transform, Vertex, rotation_looking_along,
};
use corrode_core::shapes;
use corrode_core::sky::SkyMap;

use crate::{Camera, Error, fail};

/// A thing in a [`Scene`]: a shape, a light, a model or a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node(pub usize);

/// What the renderer last saw of a scene, so that it sends again only what
/// has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub scene: u64,
    /// Goes up when anything but the place of things changes.
    pub shapes: u64,
    /// Goes up when anything moves.
    pub places: u64,
}

impl Stamp {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            scene: NEXT.fetch_add(1, Ordering::Relaxed),
            shapes: 0,
            places: 0,
        }
    }
}

/// Everything there is to look at.
#[derive(Debug)]
pub struct Scene {
    raw: RawScene,
    stamp: Stamp,
    warnings: Vec<String>,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    /// An empty scene, softly lit from all around.
    pub fn new() -> Self {
        Self::from_raw(RawScene::default())
    }

    /// Two shapes on a floor, with a light and a camera.
    pub fn demo() -> Self {
        Self::from_raw(RawScene::demo())
    }

    /// Wrap one of the engine's own scenes.
    pub fn from_raw(raw: RawScene) -> Self {
        Self {
            raw,
            stamp: Stamp::new(),
            warnings: Vec::new(),
        }
    }

    /// Read a glTF or USD file, along with any files it refers to.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, Error> {
        let imported = import::load(path).map_err(fail)?;
        let mut scene = Self::from_raw(imported.scene);
        scene.warnings = imported.warnings;
        Ok(scene)
    }

    /// Read a glTF or USD file from memory. It must hold all it needs, as
    /// `.glb` and `.usdz` files do.
    pub fn read(bytes: &[u8]) -> Result<Self, Error> {
        let imported = import::load_slice(bytes).map_err(fail)?;
        let mut scene = Self::from_raw(imported.scene);
        scene.warnings = imported.warnings;
        Ok(scene)
    }

    /// The engine's own scene beneath this one.
    pub fn raw(&self) -> &RawScene {
        &self.raw
    }

    /// The engine's own scene, to change in ways not offered here. The
    /// whole scene is sent to the graphics device again afterwards.
    pub fn raw_mut(&mut self) -> &mut RawScene {
        self.stamp.shapes += 1;
        &mut self.raw
    }

    pub(crate) fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// What was left out or assumed in reading files.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    fn check(&self, node: Node) -> Result<(), Error> {
        if node.0 < self.raw.nodes.len() {
            return Ok(());
        }
        Err(Error(format!(
            "there is nothing numbered {} in the scene",
            node.0
        )))
    }

    /// Add a material, to give to shapes by the number returned.
    pub fn add_material(&mut self, material: Material) -> usize {
        self.raw_mut().add_material(material)
    }

    /// Change a material. Every shape that has it changes.
    pub fn set_material(&mut self, index: usize, material: Material) -> Result<(), Error> {
        let slot = self.raw_mut().materials.get_mut(index);
        *slot.ok_or_else(|| Error(format!("there is no material {index}")))? = material;
        Ok(())
    }

    fn add_shape(&mut self, mut mesh: Mesh, material: Option<usize>) -> Node {
        for part in &mut mesh.primitives {
            part.material = material;
        }
        Node(self.raw_mut().add_mesh(mesh, Transform::IDENTITY))
    }

    /// Add a box around its middle, by its sizes along X, Y and Z.
    pub fn add_box(
        &mut self,
        width: f32,
        height: f32,
        depth: f32,
        material: Option<usize>,
    ) -> Node {
        self.add_shape(shapes::cuboid(width, height, depth), material)
    }

    pub fn add_sphere(&mut self, radius: f32, material: Option<usize>) -> Node {
        self.add_shape(shapes::sphere(radius, 64), material)
    }

    /// Add a flat floor, facing up.
    pub fn add_plane(&mut self, width: f32, depth: f32, material: Option<usize>) -> Node {
        self.add_shape(shapes::plane(width, depth), material)
    }

    /// Add a shape of your own: three numbers to a point, and three points
    /// to a triangle, anticlockwise from the front. `normals` (three
    /// numbers to a point) are worked out if empty, giving smooth shading,
    /// and `uvs` (two to a point, from the top left) may be empty too.
    pub fn add_mesh(
        &mut self,
        positions: &[f32],
        indices: &[u32],
        normals: &[f32],
        uvs: &[f32],
        material: Option<usize>,
    ) -> Result<Node, Error> {
        let points = positions.as_chunks::<3>().0;
        let is_sound = positions.len().is_multiple_of(3)
            && indices.len().is_multiple_of(3)
            && indices.iter().all(|&index| (index as usize) < points.len())
            && (normals.is_empty() || normals.len() == positions.len())
            && (uvs.is_empty() || uvs.len() == points.len() * 2);
        if !is_sound {
            return Err(Error(
                "a mesh needs 3 numbers to a point, 3 indices to a triangle that name points it has, \
                 and as many normals (3 each) and uvs (2 each) as points, or none"
                    .into(),
            ));
        }
        let mut facing = vec![Vec3::ZERO; points.len()];
        if normals.is_empty() {
            for triangle in indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|index| Vec3::from(points[index as usize]));
                let normal = (b - a).cross(c - a);
                for &index in triangle {
                    facing[index as usize] += normal;
                }
            }
        } else {
            for (facing, &normal) in facing.iter_mut().zip(normals.as_chunks::<3>().0) {
                *facing = normal.into();
            }
        }
        let uvs = uvs.as_chunks::<2>().0;
        let vertices = points
            .iter()
            .zip(facing)
            .enumerate()
            .map(|(index, (&point, facing))| {
                let uv = uvs.get(index).copied().unwrap_or_default();
                Vertex::new(point, facing.normalize_or(Vec3::Y).into(), uv)
            });
        let mesh = Mesh {
            name: None,
            primitives: vec![Primitive {
                vertices: vertices.collect(),
                indices: indices.to_vec(),
                material,
            }],
        };
        Ok(self.add_shape(mesh, material))
    }

    /// Add everything in a glTF or USD file held in memory, under one node.
    pub fn add_model(&mut self, bytes: &[u8]) -> Result<Node, Error> {
        let imported = import::load_slice(bytes).map_err(fail)?;
        let root = self.add_group();
        self.raw_mut().append(imported.scene, Some(root.0));
        self.warnings.extend(imported.warnings);
        Ok(root)
    }

    /// Add another thing with the same shape as one there is. It shares its
    /// shape with the first, so hundreds cost little.
    pub fn add_copy(&mut self, node: Node) -> Result<Node, Error> {
        self.check(node)?;
        let raw = self.raw_mut();
        let copy = RawNode {
            camera: None,
            light: None,
            ..raw.nodes[node.0].clone()
        };
        Ok(Node(raw.add_node(copy)))
    }

    /// Add an empty node, for others to be put under and moved with.
    pub fn add_group(&mut self) -> Node {
        Node(self.raw_mut().add_node(RawNode::default()))
    }

    fn add_light(&mut self, color: [f32; 3], intensity: f32, kind: LightKind) -> Node {
        let light = Light {
            name: None,
            color,
            intensity,
            kind,
            profile: None,
        };
        Node(self.raw_mut().add_light(light, Transform::IDENTITY))
    }

    /// Add light that comes from one way everywhere, in lux. Turn it with
    /// [`Scene::set_rotation`] or [`Scene::look_at`]. The brightest one
    /// casts shadows in the preview.
    pub fn add_sun(&mut self, color: [f32; 3], lux: f32) -> Node {
        self.add_light(color, lux, LightKind::Directional)
    }

    /// Add a light that shines every way from a point, in candela.
    pub fn add_lamp(&mut self, color: [f32; 3], candela: f32) -> Node {
        self.add_light(color, candela, LightKind::Point { range: None })
    }

    /// Add a light that shines in a cone `cone_deg` degrees across, in
    /// candela along its middle.
    pub fn add_spot(&mut self, color: [f32; 3], candela: f32, cone_deg: f32) -> Node {
        let half = (cone_deg.clamp(0.1, 178.0) / 2.0).to_radians();
        let kind = LightKind::Spot {
            range: None,
            inner_cone: half * 0.8,
            outer_cone: half,
        };
        self.add_light(color, candela, kind)
    }

    /// Change the colour and strength of a light.
    pub fn set_light(&mut self, node: Node, color: [f32; 3], intensity: f32) -> Result<(), Error> {
        self.check(node)?;
        let light = self.raw.nodes[node.0].light;
        let light = light.and_then(|light| self.raw.lights.get_mut(light));
        let light = light.ok_or_else(|| Error(format!("thing {} is not a light", node.0)))?;
        (light.color, light.intensity) = (color, intensity);
        // Lights are sent along with the places of things.
        self.stamp.places += 1;
        Ok(())
    }

    /// Set the soft light from above and below, and the colour behind
    /// everything.
    pub fn set_surroundings(&mut self, sky: [f32; 3], ground: [f32; 3], background: [f32; 3]) {
        self.raw.environment = Environment {
            sky,
            ground,
            background,
        };
        self.stamp.places += 1;
    }

    /// Light the scene by a Radiance `.hdr` panorama, turned by so many
    /// degrees and made so many times as bright.
    pub fn set_panorama(&mut self, hdr: &[u8], turn_deg: f32, strength: f32) -> Result<(), Error> {
        let mut map = SkyMap::from_hdr(hdr).map_err(fail)?;
        (map.turn, map.strength) = (turn_deg.to_radians(), strength);
        self.raw_mut().sky_map = Some(map);
        Ok(())
    }

    fn change(&mut self, node: Node, change: impl FnOnce(&mut Transform)) -> Result<(), Error> {
        self.check(node)?;
        change(&mut self.raw.nodes[node.0].transform);
        self.stamp.places += 1;
        Ok(())
    }

    /// Put a thing somewhere, relative to what it is under.
    pub fn set_position(&mut self, node: Node, position: [f32; 3]) -> Result<(), Error> {
        self.change(node, |place| place.translation = position.into())
    }

    /// Turn a thing, by degrees about X, Y and Z. The turn about Y is made
    /// last, so it always turns the thing where it stands.
    pub fn set_rotation(&mut self, node: Node, degrees: [f32; 3]) -> Result<(), Error> {
        let [x, y, z] = degrees.map(f32::to_radians);
        self.change(node, |place| {
            place.rotation = Quat::from_euler(EulerRot::YXZ, y, x, z);
        })
    }

    pub fn set_scale(&mut self, node: Node, scale: [f32; 3]) -> Result<(), Error> {
        self.change(node, |place| place.scale = scale.into())
    }

    /// Turn a thing so that its front, or the way it shines, is towards a
    /// place in the world.
    pub fn look_at(&mut self, node: Node, target: [f32; 3]) -> Result<(), Error> {
        self.check(node)?;
        let world = self.raw.world_matrices();
        let above = match self.raw.nodes[node.0].parent {
            Some(parent) if parent < world.len() => world[parent],
            _ => Mat4::IDENTITY,
        };
        let position = world[node.0].w_axis.truncate();
        let (_, turn, _) = above.to_scale_rotation_translation();
        let rotation = rotation_looking_along(Vec3::from(target) - position, Vec3::Y);
        self.change(node, |place| place.rotation = turn.inverse() * rotation)
    }

    /// Put a thing under another, to move with it, or under nothing.
    pub fn set_parent(&mut self, node: Node, parent: Option<Node>) -> Result<(), Error> {
        self.check(node)?;
        let mut above = parent;
        while let Some(next) = above {
            self.check(next)?;
            if next == node {
                return Err(Error("a thing cannot be put under itself".into()));
            }
            above = self.raw.nodes[next.0].parent.map(Node);
        }
        self.raw.nodes[node.0].parent = parent.map(|parent| parent.0);
        self.stamp.places += 1;
        Ok(())
    }

    pub fn set_name(&mut self, node: Node, name: &str) -> Result<(), Error> {
        self.check(node)?;
        self.raw.nodes[node.0].name = Some(name.to_owned());
        Ok(())
    }

    /// The first thing with a name, which things read from files have.
    pub fn find(&self, name: &str) -> Option<Node> {
        let mut nodes = self.raw.nodes.iter();
        nodes
            .position(|node| node.name.as_deref() == Some(name))
            .map(Node)
    }

    /// The names of the cameras that came with files, in order.
    pub fn cameras(&self) -> Vec<String> {
        let nodes = self.raw.camera_nodes().into_iter();
        nodes
            .map(|node| {
                let node = &self.raw.nodes[node];
                let camera = node.camera.and_then(|camera| self.raw.cameras.get(camera));
                let name = camera.and_then(|camera| camera.name.clone());
                name.or_else(|| node.name.clone()).unwrap_or_default()
            })
            .collect()
    }

    /// One of the cameras that came with files, by its place in
    /// [`Scene::cameras`].
    pub fn camera(&self, index: usize) -> Option<Camera> {
        let node = *self.raw.camera_nodes().get(index)?;
        self.raw.view_from(node).map(Camera::from_view)
    }

    /// A camera that takes in the whole scene, in a picture `aspect` times
    /// as wide as it is high. `None` if there is nothing to see.
    pub fn framing_camera(&self, aspect: f32) -> Option<Camera> {
        self.raw.framing_view(aspect).map(Camera::from_view)
    }

    /// The smallest and largest corner of the box around everything.
    pub fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        let bounds = self.raw.bounds()?;
        Some([bounds.min.into(), bounds.max.into()])
    }
}
