//! The scene: what is where, what it is made of, and what lights and films it.

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Quat, Vec3, Vec4};

use crate::camera::ThinLens;

/// One corner of a triangle.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Linear red, green, blue and alpha, multiplied into the base colour.
    pub color: [f32; 4],
}

impl Vertex {
    pub const fn new(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
        Self {
            position,
            normal,
            uv,
            color: [1.0; 4],
        }
    }
}

/// A set of triangles drawn with one material.
#[derive(Clone, Debug, Default)]
pub struct Primitive {
    pub vertices: Vec<Vertex>,
    /// Three indices into `vertices` for each triangle, counter-clockwise
    /// when seen from the front.
    pub indices: Vec<u32>,
    /// Index into [`Scene::materials`], or `None` for the default material.
    pub material: Option<usize>,
}

/// A shape, made of one or more primitives.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
}

/// A picture used by textures: 8 bits per channel, rows from the top.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

/// What a texture shows outside the 0 to 1 range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wrap {
    #[default]
    Repeat,
    MirroredRepeat,
    ClampToEdge,
}

/// An image together with how it is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Texture {
    /// Index into [`Scene::images`].
    pub image: usize,
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    /// Blend between texels when magnified, rather than showing them as
    /// squares.
    pub smooth: bool,
}

/// How a material's alpha is used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AlphaMode {
    /// Alpha is ignored.
    #[default]
    Opaque,
    /// Parts with alpha below the cutoff are not drawn at all.
    Mask { cutoff: f32 },
    /// Alpha blends the surface over what is behind it.
    Blend,
}

/// A metallic-roughness surface, as in glTF.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: Option<String>,
    /// Linear red, green, blue and alpha.
    pub base_color: [f32; 4],
    pub base_color_texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
    /// Roughness in green, metallic in blue.
    pub metallic_roughness_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub normal_scale: f32,
    /// Occlusion in red.
    pub occlusion_texture: Option<usize>,
    pub occlusion_strength: f32,
    /// Emitted light, linear red, green and blue.
    pub emissive: [f32; 3],
    pub emissive_texture: Option<usize>,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
}

impl Default for Material {
    /// A plain matte grey, used for proxies and for shapes with no material.
    fn default() -> Self {
        Self {
            name: None,
            base_color: [0.8, 0.8, 0.8, 1.0],
            base_color_texture: None,
            metallic: 0.0,
            roughness: 0.5,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_texture: None,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
        }
    }
}

impl Material {
    /// Every texture this material uses.
    pub fn textures(&self) -> impl Iterator<Item = usize> {
        [
            self.base_color_texture,
            self.metallic_roughness_texture,
            self.normal_texture,
            self.occlusion_texture,
            self.emissive_texture,
        ]
        .into_iter()
        .flatten()
    }
}

/// The shape of a light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    /// Parallel rays from far away, like the sun.
    Directional,
    /// Shines equally in every direction from a point.
    Point {
        /// Distance in metres beyond which the light has no effect.
        range: Option<f32>,
    },
    /// A cone of light from a point.
    Spot {
        range: Option<f32>,
        /// Half-angle in radians inside which the light is at full strength.
        inner_cone: f32,
        /// Half-angle in radians beyond which there is no light.
        outer_cone: f32,
    },
}

/// A light. It shines along the negative Z axis of the node it is attached to.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub name: Option<String>,
    /// Linear red, green and blue.
    pub color: [f32; 3],
    /// Lux for a directional light, candela for point and spot lights.
    pub intensity: f32,
    pub kind: LightKind,
    /// For a point or spot light: how its strength falls away from its
    /// axis, as measured by its maker. `intensity` is then the strongest
    /// it is in any direction, and a spot's cone is not used.
    pub profile: Option<crate::ies::Profile>,
}

/// How a camera maps the scene onto the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Perspective {
        /// Vertical field of view in radians.
        yfov: f32,
        /// Distance in metres to the nearest thing the camera can see.
        znear: f32,
    },
    Orthographic {
        /// Half the height of the view in metres.
        ymag: f32,
        znear: f32,
        zfar: f32,
    },
}

/// A camera. It looks along the negative Z axis of the node it is attached
/// to, with positive Y up.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub name: Option<String>,
    pub projection: Projection,
}

/// Position, orientation and size relative to a parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    /// A transform at `eye` whose negative Z axis points at `target`.
    pub fn looking_at(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        Self {
            translation: eye,
            rotation: rotation_looking_along(target - eye, up),
            scale: Vec3::ONE,
        }
    }

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// The rotation that turns negative Z to point along `direction`, keeping
/// positive Y as close to `up` as it can.
pub fn rotation_looking_along(direction: Vec3, up: Vec3) -> Quat {
    let forward = direction.normalize_or(Vec3::NEG_Z);
    // Looking straight along `up` leaves no sideways direction, so pick one.
    let mut right = forward.cross(up);
    if right.length_squared() < 1e-10 {
        right = forward.cross(if forward.x.abs() < 0.9 {
            Vec3::X
        } else {
            Vec3::Z
        });
    }
    let right = right.normalize();
    let upward = right.cross(forward);
    Quat::from_mat3(&Mat3::from_cols(right, upward, -forward)).normalize()
}

/// A place in the scene, which may carry a mesh, a camera or a light.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: Option<String>,
    /// Index of the node this one is positioned relative to.
    pub parent: Option<usize>,
    pub transform: Transform,
    pub mesh: Option<usize>,
    pub camera: Option<usize>,
    pub light: Option<usize>,
}

/// Soft light from all around, standing in for a sky until image-based
/// lighting arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// Light arriving from straight above, linear red, green and blue.
    pub sky: [f32; 3],
    /// Light arriving from straight below.
    pub ground: [f32; 3],
    /// Colour shown where there is nothing in the scene.
    pub background: [f32; 3],
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sky: [0.36, 0.40, 0.46],
            ground: [0.12, 0.11, 0.10],
            background: [0.18, 0.18, 0.19],
        }
    }
}

impl Environment {
    /// No surrounding light and a black background.
    pub const BLACK: Self = Self {
        sky: [0.0; 3],
        ground: [0.0; 3],
        background: [0.0; 3],
    };
}

/// A box aligned with the axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Radius of the smallest sphere around the centre that holds the box.
    pub fn radius(&self) -> f32 {
        (self.max - self.min).length() * 0.5
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// The eight corners of the box.
    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|corner| {
            Vec3::new(
                if corner & 1 == 0 {
                    self.min.x
                } else {
                    self.max.x
                },
                if corner & 2 == 0 {
                    self.min.y
                } else {
                    self.max.y
                },
                if corner & 4 == 0 {
                    self.min.z
                } else {
                    self.max.z
                },
            )
        })
    }

    fn include(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }
}

/// Counts of what a scene holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneStats {
    pub nodes: usize,
    pub meshes: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub materials: usize,
    pub textures: usize,
    pub images: usize,
    pub cameras: usize,
    pub lights: usize,
}

/// A camera resolved to a place in the world, ready to render from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub position: Vec3,
    pub rotation: Quat,
    pub projection: Projection,
    /// The lens opening and focus, for depth of field. `None` is a pinhole:
    /// everything is sharp.
    pub lens: Option<ThinLens>,
}

impl View {
    /// Matrix taking world positions into the camera's space.
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation, self.position).inverse()
    }

    /// Matrix taking camera space to clip space, for a picture `aspect`
    /// times as wide as it is high.
    ///
    /// Perspective views use reversed depth with no far limit, which keeps
    /// depth precise from a few centimetres out to kilometres.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        match self.projection {
            Projection::Perspective { yfov, znear } => {
                // Depth is 1 at the near plane and falls to 0 at infinity.
                let focal = 1.0 / (yfov * 0.5).tan();
                Mat4::from_cols(
                    Vec4::new(focal / aspect, 0.0, 0.0, 0.0),
                    Vec4::new(0.0, focal, 0.0, 0.0),
                    Vec4::new(0.0, 0.0, 0.0, -1.0),
                    Vec4::new(0.0, 0.0, znear, 0.0),
                )
            }
            Projection::Orthographic { ymag, znear, zfar } => {
                // Depth is 1 at the near plane and 0 at the far plane.
                let depth = zfar - znear;
                Mat4::from_cols(
                    Vec4::new(1.0 / (ymag * aspect), 0.0, 0.0, 0.0),
                    Vec4::new(0.0, 1.0 / ymag, 0.0, 0.0),
                    Vec4::new(0.0, 0.0, 1.0 / depth, 0.0),
                    Vec4::new(0.0, 0.0, zfar / depth, 1.0),
                )
            }
        }
    }
}

/// Everything to be rendered.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub images: Vec<Image>,
    pub cameras: Vec<Camera>,
    pub lights: Vec<Light>,
    pub environment: Environment,
    /// A panorama of the surroundings to light the scene by, in place of
    /// the environment's sky and ground.
    pub sky_map: Option<crate::sky::SkyMap>,
}

impl Scene {
    /// Add a node and return its index.
    pub fn add_node(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// Add a mesh and a node that places it. Returns the node's index.
    pub fn add_mesh(&mut self, mesh: Mesh, transform: Transform) -> usize {
        self.meshes.push(mesh);
        self.add_node(Node {
            mesh: Some(self.meshes.len() - 1),
            transform,
            ..Node::default()
        })
    }

    /// Add a material and return its index.
    pub fn add_material(&mut self, material: Material) -> usize {
        self.materials.push(material);
        self.materials.len() - 1
    }

    /// Add a light and a node that places it. Returns the node's index.
    pub fn add_light(&mut self, light: Light, transform: Transform) -> usize {
        self.lights.push(light);
        self.add_node(Node {
            light: Some(self.lights.len() - 1),
            transform,
            ..Node::default()
        })
    }

    /// Add a camera and a node that places it. Returns the node's index.
    pub fn add_camera(&mut self, camera: Camera, transform: Transform) -> usize {
        self.cameras.push(camera);
        self.add_node(Node {
            camera: Some(self.cameras.len() - 1),
            transform,
            ..Node::default()
        })
    }

    /// Bring everything in another scene into this one, its cameras and
    /// lights included, under `parent` if there is one. Its surroundings
    /// are left behind. Returns the index its first node has here; the rest
    /// follow in order.
    pub fn append(&mut self, other: Scene, parent: Option<usize>) -> usize {
        let nodes = self.nodes.len();
        let (meshes, cameras, lights) = (self.meshes.len(), self.cameras.len(), self.lights.len());
        let (materials, textures, images) =
            (self.materials.len(), self.textures.len(), self.images.len());
        self.images.extend(other.images);
        self.textures
            .extend(other.textures.into_iter().map(|texture| Texture {
                image: texture.image + images,
                ..texture
            }));
        self.materials
            .extend(other.materials.into_iter().map(|mut material| {
                for texture in [
                    &mut material.base_color_texture,
                    &mut material.metallic_roughness_texture,
                    &mut material.normal_texture,
                    &mut material.occlusion_texture,
                    &mut material.emissive_texture,
                ] {
                    *texture = texture.map(|index| index + textures);
                }
                material
            }));
        self.meshes.extend(other.meshes.into_iter().map(|mut mesh| {
            for primitive in &mut mesh.primitives {
                primitive.material = primitive.material.map(|index| index + materials);
            }
            mesh
        }));
        self.cameras.extend(other.cameras);
        self.lights.extend(other.lights);
        self.nodes.extend(other.nodes.into_iter().map(|node| Node {
            parent: node.parent.map(|index| index + nodes).or(parent),
            mesh: node.mesh.map(|index| index + meshes),
            camera: node.camera.map(|index| index + cameras),
            light: node.light.map(|index| index + lights),
            ..node
        }));
        nodes
    }

    /// The matrix placing each node in the world, in node order.
    pub fn world_matrices(&self) -> Vec<Mat4> {
        let mut world: Vec<Option<Mat4>> = vec![None; self.nodes.len()];
        for index in 0..self.nodes.len() {
            self.resolve(index, &mut world, 0);
        }
        world
            .into_iter()
            .map(|matrix| matrix.unwrap_or(Mat4::IDENTITY))
            .collect()
    }

    fn resolve(&self, index: usize, world: &mut [Option<Mat4>], depth: usize) -> Mat4 {
        if let Some(matrix) = world[index] {
            return matrix;
        }
        let node = &self.nodes[index];
        let local = node.transform.matrix();
        // A parent that is missing, or a chain longer than the node count
        // (which can only be a loop), is treated as no parent.
        let matrix = match node.parent {
            Some(parent) if parent < self.nodes.len() && depth < self.nodes.len() => {
                self.resolve(parent, world, depth + 1) * local
            }
            _ => local,
        };
        world[index] = Some(matrix);
        matrix
    }

    /// The box around every mesh in the scene, or `None` if there are none.
    pub fn bounds(&self) -> Option<Bounds> {
        let world = self.world_matrices();
        let mut bounds: Option<Bounds> = None;
        for (node, matrix) in self.nodes.iter().zip(&world) {
            let Some(mesh) = node.mesh.and_then(|index| self.meshes.get(index)) else {
                continue;
            };
            for primitive in &mesh.primitives {
                for vertex in &primitive.vertices {
                    let point = matrix.transform_point3(Vec3::from(vertex.position));
                    match &mut bounds {
                        Some(bounds) => bounds.include(point),
                        None => {
                            bounds = Some(Bounds {
                                min: point,
                                max: point,
                            });
                        }
                    }
                }
            }
        }
        bounds
    }

    pub fn stats(&self) -> SceneStats {
        let mut stats = SceneStats {
            nodes: self.nodes.len(),
            meshes: self.meshes.len(),
            materials: self.materials.len(),
            textures: self.textures.len(),
            images: self.images.len(),
            cameras: self.cameras.len(),
            lights: self.lights.len(),
            ..SceneStats::default()
        };
        // Count what is actually placed, so a mesh used twice counts twice.
        for node in &self.nodes {
            if let Some(mesh) = node.mesh.and_then(|index| self.meshes.get(index)) {
                for primitive in &mesh.primitives {
                    stats.triangles += primitive.indices.len() / 3;
                    stats.vertices += primitive.vertices.len();
                }
            }
        }
        stats
    }

    /// Indices of the nodes that carry a camera, in node order.
    pub fn camera_nodes(&self) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&index| {
                self.nodes[index]
                    .camera
                    .is_some_and(|camera| camera < self.cameras.len())
            })
            .collect()
    }

    /// The view through the camera on a node, or `None` if the node has no
    /// camera.
    pub fn view_from(&self, node: usize) -> Option<View> {
        let camera = self.cameras.get(self.nodes.get(node)?.camera?)?;
        let matrix = self.world_matrices()[node];
        let (_, rotation, position) = matrix.to_scale_rotation_translation();
        Some(View {
            position,
            rotation,
            projection: camera.projection,
            lens: None,
        })
    }

    /// A view that fits the whole scene in a picture `aspect` times as wide
    /// as it is high, seen from the front, a little to the right and above.
    ///
    /// Returns `None` if the scene has no meshes.
    pub fn framing_view(&self, aspect: f32) -> Option<View> {
        // A 50 mm lens on a full-frame camera.
        self.framing_view_with(aspect, 0.471)
    }

    /// Like [`Scene::framing_view`], with a vertical field of view in
    /// radians of your choosing: a longer lens stands further back.
    pub fn framing_view_with(&self, aspect: f32, yfov: f32) -> Option<View> {
        let bounds = self.bounds()?;
        let center = bounds.center();
        let radius = bounds.radius().max(1e-4);

        // The way from the middle of the scene to the camera.
        let direction = Vec3::new(0.45, 0.35, 1.0).normalize();
        let rotation = rotation_looking_along(-direction, Vec3::Y);
        let (right, up) = (rotation * Vec3::X, rotation * Vec3::Y);
        let tan_y = (yfov * 0.5).tan();
        let tan_x = tan_y * aspect;

        // Back the camera away until every corner of the scene's box is
        // inside the picture, both across and up and down.
        let mut distance = 0.0_f32;
        let mut nearest = f32::NEG_INFINITY;
        for corner in bounds.corners() {
            let offset = corner - center;
            let toward = offset.dot(direction);
            distance = distance
                .max(toward + offset.dot(right).abs() / tan_x)
                .max(toward + offset.dot(up).abs() / tan_y);
            nearest = nearest.max(toward);
        }
        // Leave a little room around the edges.
        let distance = (distance * 1.08).max(radius * 1e-3);

        Some(View {
            position: center + direction * distance,
            rotation,
            projection: Projection::Perspective {
                yfov,
                znear: ((distance - nearest) * 0.5).max(radius * 1e-3),
            },
            lens: None,
        })
    }

    /// Add a key light if the scene has none, so that it is not rendered in
    /// near darkness. Returns true if a light was added.
    pub fn add_default_light_if_unlit(&mut self) -> bool {
        let lit = self
            .nodes
            .iter()
            .any(|node| node.light.is_some_and(|light| light < self.lights.len()));
        if lit {
            return false;
        }
        self.add_light(
            Light {
                profile: None,
                name: Some("default key light".into()),
                color: [1.0, 0.98, 0.95],
                intensity: 3.0,
                kind: LightKind::Directional,
            },
            Transform::looking_at(Vec3::new(-0.5, 1.0, 0.6), Vec3::ZERO, Vec3::Y),
        );
        true
    }

    /// A small built-in scene: a sphere and a cube on a floor, lit and with a
    /// camera. Used by the viewer when it is given nothing to show, and by
    /// tests.
    pub fn demo() -> Self {
        use crate::shapes;

        let mut scene = Self::default();
        let floor = scene.add_material(Material {
            name: Some("floor".into()),
            base_color: [0.55, 0.55, 0.55, 1.0],
            roughness: 0.8,
            ..Material::default()
        });
        let red = scene.add_material(Material {
            name: Some("red".into()),
            base_color: [0.8, 0.08, 0.05, 1.0],
            roughness: 0.35,
            ..Material::default()
        });
        let gold = scene.add_material(Material {
            name: Some("gold".into()),
            base_color: [1.0, 0.77, 0.34, 1.0],
            metallic: 1.0,
            roughness: 0.3,
            ..Material::default()
        });

        scene.add_mesh(
            shapes::plane(8.0, 8.0).with_material(floor),
            Transform::IDENTITY,
        );
        scene.add_mesh(
            shapes::sphere(0.5, 48).with_material(red),
            Transform::from_translation(Vec3::new(-0.7, 0.5, 0.0)),
        );
        scene.add_mesh(
            shapes::cuboid(0.8, 0.8, 0.8).with_material(gold),
            Transform {
                translation: Vec3::new(0.7, 0.4, 0.2),
                rotation: Quat::from_rotation_y(0.5),
                scale: Vec3::ONE,
            },
        );
        scene.add_light(
            Light {
                profile: None,
                name: Some("key".into()),
                color: [1.0, 0.96, 0.9],
                intensity: 3.0,
                kind: LightKind::Directional,
            },
            Transform::looking_at(Vec3::new(-2.0, 4.0, 2.5), Vec3::ZERO, Vec3::Y),
        );
        scene.add_camera(
            Camera {
                name: Some("main".into()),
                projection: Projection::Perspective {
                    yfov: 0.471,
                    znear: 0.1,
                },
            },
            Transform::looking_at(Vec3::new(0.0, 1.3, 4.2), Vec3::new(0.0, 0.4, 0.0), Vec3::Y),
        );
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn children_follow_their_parents() {
        let mut scene = Scene::default();
        let parent = scene.add_node(Node {
            transform: Transform {
                translation: Vec3::new(10.0, 0.0, 0.0),
                rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                scale: Vec3::splat(2.0),
            },
            ..Node::default()
        });
        let child = scene.add_node(Node {
            parent: Some(parent),
            transform: Transform::from_translation(Vec3::new(0.0, 0.0, -1.0)),
            ..Node::default()
        });
        let world = scene.world_matrices();
        // One metre forward of the parent, doubled by its scale and turned a
        // quarter turn to the left, lands two metres along negative X.
        assert!(close(
            world[child].transform_point3(Vec3::ZERO),
            Vec3::new(8.0, 0.0, 0.0)
        ));
    }

    #[test]
    fn a_child_listed_before_its_parent_still_resolves() {
        let mut scene = Scene::default();
        scene.add_node(Node {
            parent: Some(1),
            transform: Transform::from_translation(Vec3::X),
            ..Node::default()
        });
        scene.add_node(Node {
            transform: Transform::from_translation(Vec3::Y),
            ..Node::default()
        });
        let world = scene.world_matrices();
        assert!(close(
            world[0].transform_point3(Vec3::ZERO),
            Vec3::new(1.0, 1.0, 0.0)
        ));
    }

    #[test]
    fn a_loop_of_parents_does_not_hang() {
        let mut scene = Scene::default();
        scene.add_node(Node {
            parent: Some(1),
            ..Node::default()
        });
        scene.add_node(Node {
            parent: Some(0),
            ..Node::default()
        });
        assert_eq!(scene.world_matrices().len(), 2);
    }

    #[test]
    fn bounds_cover_placed_meshes() {
        let mut scene = Scene::default();
        assert_eq!(scene.bounds(), None);
        scene.add_mesh(
            shapes::cuboid(2.0, 2.0, 2.0),
            Transform::from_translation(Vec3::new(5.0, 0.0, 0.0)),
        );
        let bounds = scene.bounds().unwrap();
        assert!(close(bounds.min, Vec3::new(4.0, -1.0, -1.0)));
        assert!(close(bounds.max, Vec3::new(6.0, 1.0, 1.0)));
    }

    #[test]
    fn framing_view_sees_the_whole_scene() {
        let mut scene = Scene::default();
        scene.add_mesh(shapes::cuboid(4.0, 1.0, 1.0), Transform::IDENTITY);
        for aspect in [0.5, 1.0, 16.0 / 9.0, 2.39] {
            let view = scene.framing_view(aspect).unwrap();
            let matrix = view.projection_matrix(aspect) * view.view_matrix();
            let mut widest = 0.0_f32;
            for corner in scene.bounds().unwrap().corners() {
                let clip = matrix * corner.extend(1.0);
                let ndc = clip.truncate() / clip.w;
                assert!(clip.w > 0.0, "corner is behind the camera");
                assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{aspect}: {ndc}");
                assert!((0.0..=1.0).contains(&ndc.z), "{aspect}: depth {}", ndc.z);
                widest = widest.max(ndc.x.abs()).max(ndc.y.abs());
            }
            // The scene should fill the picture, not sit small in the middle.
            assert!(widest > 0.85, "{aspect}: only reaches {widest}");
        }
    }

    #[test]
    fn looking_at_points_negative_z_at_the_target() {
        for (eye, target) in [
            (Vec3::new(3.0, 2.0, 5.0), Vec3::new(-1.0, 0.5, 0.0)),
            (Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO),
            (Vec3::ZERO, Vec3::new(0.0, 4.0, 0.0)),
        ] {
            let transform = Transform::looking_at(eye, target, Vec3::Y);
            let forward = transform.rotation * Vec3::NEG_Z;
            assert!(close(forward, (target - eye).normalize()), "{forward}");
            // The camera should not be rolled: its right side stays level.
            assert!((transform.rotation * Vec3::X).y.abs() < 1e-5);
        }
    }

    #[test]
    fn depth_runs_from_one_at_the_near_plane_to_zero_far_away() {
        let perspective = View {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            projection: Projection::Perspective {
                yfov: 1.0,
                znear: 0.5,
            },
            lens: None,
        };
        let depth = |view: &View, z: f32| {
            let clip = view.projection_matrix(1.5) * Vec4::new(0.0, 0.0, z, 1.0);
            clip.z / clip.w
        };
        assert!((depth(&perspective, -0.5) - 1.0).abs() < 1e-6);
        assert!(depth(&perspective, -1.0e7) < 1e-6);

        let orthographic = View {
            projection: Projection::Orthographic {
                ymag: 2.0,
                znear: 1.0,
                zfar: 11.0,
            },
            ..perspective
        };
        assert!((depth(&orthographic, -1.0) - 1.0).abs() < 1e-6);
        assert!(depth(&orthographic, -11.0).abs() < 1e-6);
        // Three units right and two up reach the corner of a 3:2 picture.
        let corner = orthographic.projection_matrix(1.5) * Vec4::new(3.0, 2.0, -5.0, 1.0);
        assert!((corner.x - 1.0).abs() < 1e-6 && (corner.y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn default_light_is_added_only_when_needed() {
        let mut scene = Scene::default();
        assert!(scene.add_default_light_if_unlit());
        assert!(!scene.add_default_light_if_unlit());
        assert_eq!(scene.lights.len(), 1);
    }

    #[test]
    fn view_from_a_camera_node() {
        let scene = Scene::demo();
        let nodes = scene.camera_nodes();
        assert_eq!(nodes.len(), 1);
        let view = scene.view_from(nodes[0]).unwrap();
        assert!(close(view.position, Vec3::new(0.0, 1.3, 4.2)));
        assert!(scene.view_from(0).is_none());
    }

    #[test]
    fn stats_count_placed_geometry() {
        let stats = Scene::demo().stats();
        assert_eq!(stats.meshes, 3);
        assert_eq!(stats.materials, 3);
        assert_eq!(stats.lights, 1);
        assert_eq!(stats.cameras, 1);
        assert!(stats.triangles > 12);
    }
}
