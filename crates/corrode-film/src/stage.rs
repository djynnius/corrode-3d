//! A set made ready to film: its objects and lights as an engine scene,
//! with what is needed to ask where things are and what is in the way.

use std::path::Path;

use corrode_core::color;
use corrode_core::glam::{EulerRot, Mat4, Quat, Vec3};
use corrode_core::import;
use corrode_core::scene::{
    Bounds, Environment, Light, LightKind, Material, Mesh, Node, Scene, Transform,
};
use corrode_core::shapes;

use crate::figure::{self, PoseName};
use crate::project::{LightSpec, LightType, Object, ObjectType, Set, Shot};

/// An object of the set, placed.
#[derive(Clone, Debug)]
pub struct StageObject {
    pub id: String,
    /// The scene node that places the object.
    pub node: usize,
    /// Stature in metres, for figures.
    pub figure_height: Option<f32>,
    /// How a figure is holding itself now.
    pub posture: Option<Posture>,
    /// For a figure: its mesh and material in the scene, the pose the set
    /// gives it, and the pose and step of its stride that its mesh shows.
    figure: Option<FigureParts>,
    /// Where the set puts the object, before any shot moves it.
    rest_position: Vec3,
    rest_rotation_deg: Vec3,
    scale: f32,
    /// Where it is now.
    pub position: Vec3,
    pub rotation_deg: Vec3,
    /// The object's surface, relative to its node.
    triangles: Vec<[Vec3; 3]>,
    /// The box around the object, relative to its node.
    local_bounds: Bounds,
}

/// How a figure is holding itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posture {
    pub pose: PoseName,
    /// Height of the hip joints above where the figure stands, in metres.
    pub hip_rise: f32,
    /// How far the trunk tips forward, in radians.
    pub lean: f32,
    /// Where the eyes are, in the figure's own space.
    pub eye: Vec3,
    /// Whether the trunk is upright. A lying figure is framed as a thing.
    pub upright: bool,
}

#[derive(Clone, Copy, Debug)]
struct FigureParts {
    mesh: usize,
    material: usize,
    rest: PoseName,
    shown: (PoseName, u32),
}

/// How finely a stride is cut up: a mesh is built for each step of it.
const STRIDE_STEPS: u32 = 48;

/// A light of the set, in the terms needed to work out exposure.
#[derive(Clone, Debug)]
pub struct StageLight {
    pub id: String,
    pub kind: LightType,
    pub position: Vec3,
    /// The way the light shines.
    pub direction: Vec3,
    /// Lux for a sun, candela otherwise.
    pub intensity: f32,
    /// Linear Rec.709.
    pub color: [f32; 3],
    /// Cosines of the half-angles where a spot is at full strength and
    /// where it ends.
    pub cone: Option<(f32, f32)>,
    /// How a measured light falls away from its axis.
    pub profile: Option<corrode_core::ies::Profile>,
}

/// A set ready to film.
pub struct Stage {
    /// How many frames there are to a second, which sets how far things
    /// on a path have gone by a frame. 24 until told otherwise.
    pub frames_per_second: f64,
    pub scene: Scene,
    pub objects: Vec<StageObject>,
    pub lights: Vec<StageLight>,
    /// Things that were assumed or left out while building the set.
    pub warnings: Vec<String>,
}

fn rotation(degrees: Vec3) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        degrees.y.to_radians(),
        degrees.x.to_radians(),
        degrees.z.to_radians(),
    )
}

/// Move a mesh so that what was its centre sits `offset` away.
fn shifted(mut mesh: Mesh, offset: Vec3) -> Mesh {
    for primitive in &mut mesh.primitives {
        for vertex in &mut primitive.vertices {
            vertex.position = (Vec3::from(vertex.position) + offset).to_array();
        }
    }
    mesh
}

fn triangles_of(mesh: &Mesh, matrix: Mat4, into: &mut Vec<[Vec3; 3]>) {
    for primitive in &mesh.primitives {
        let point =
            |index: usize| matrix.transform_point3(Vec3::from(primitive.vertices[index].position));
        if primitive.indices.is_empty() {
            for start in (0..primitive.vertices.len() / 3).map(|triangle| triangle * 3) {
                into.push([point(start), point(start + 1), point(start + 2)]);
            }
        } else {
            for triangle in primitive.indices.as_chunks::<3>().0 {
                into.push(triangle.map(|index| point(index as usize)));
            }
        }
    }
}

fn bounds_of(triangles: &[[Vec3; 3]]) -> Bounds {
    let mut bounds = Bounds {
        min: Vec3::splat(f32::MAX),
        max: Vec3::splat(f32::MIN),
    };
    for point in triangles.iter().flatten() {
        bounds.min = bounds.min.min(*point);
        bounds.max = bounds.max.max(*point);
    }
    if triangles.is_empty() {
        bounds = Bounds {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    }
    bounds
}

/// Where along the way from `from` to `to` a triangle is crossed, as a
/// fraction of the way.
fn crossing(from: Vec3, to: Vec3, triangle: &[Vec3; 3]) -> Option<f32> {
    // Moller and Trumbore's ray and triangle test.
    let direction = to - from;
    let edge1 = triangle[1] - triangle[0];
    let edge2 = triangle[2] - triangle[0];
    let p = direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1e-12 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let offset = from - triangle[0];
    let u = offset.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = offset.cross(edge1);
    let v = direction.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = edge2.dot(q) * inverse;
    (0.0..=1.0).contains(&t).then_some(t)
}

/// Whether the way from `from` to `to` passes through a box.
fn crosses_box(from: Vec3, to: Vec3, bounds: &Bounds) -> bool {
    let direction = to - from;
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        if direction[axis].abs() < 1e-12 {
            if from[axis] < bounds.min[axis] || from[axis] > bounds.max[axis] {
                return false;
            }
        } else {
            let a = (bounds.min[axis] - from[axis]) / direction[axis];
            let b = (bounds.max[axis] - from[axis]) / direction[axis];
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
    }
    enter <= leave
}

impl StageObject {
    /// The matrix placing the object in the world.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale),
            rotation(self.rotation_deg),
            self.position,
        )
    }

    /// The box around the object in the world.
    pub fn bounds(&self) -> Bounds {
        let matrix = self.matrix();
        let mut bounds = Bounds {
            min: Vec3::splat(f32::MAX),
            max: Vec3::splat(f32::MIN),
        };
        for corner in self.local_bounds.corners() {
            let corner = matrix.transform_point3(corner);
            bounds.min = bounds.min.min(corner);
            bounds.max = bounds.max.max(corner);
        }
        bounds
    }

    /// The corners of the box that fits the object as it stands: turned
    /// with the object, so tighter than [`StageObject::bounds`].
    pub fn box_corners(&self) -> [Vec3; 8] {
        let matrix = self.matrix();
        self.local_bounds
            .corners()
            .map(|corner| matrix.transform_point3(corner))
    }

    /// The direction the object faces, level with the floor.
    pub fn facing(&self) -> Vec3 {
        let facing = rotation(self.rotation_deg) * Vec3::Z;
        Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::Z)
    }

    /// About `count` points spread evenly over the object's surface, in
    /// the world. The same points every time.
    pub fn sample_points(&self, count: usize) -> Vec<Vec3> {
        let matrix = self.matrix();
        let area = |triangle: &[Vec3; 3]| {
            (triangle[1] - triangle[0])
                .cross(triangle[2] - triangle[0])
                .length()
                * 0.5
        };
        let total: f32 = self.triangles.iter().map(area).sum();
        if total <= 0.0 {
            return Vec::new();
        }
        // A sequence that fills a square evenly however many are taken.
        let halton = |mut index: u32, base: u32| {
            let (mut value, mut step) = (0.0_f32, 1.0 / base as f32);
            while index > 0 {
                value += step * (index % base) as f32;
                index /= base;
                step /= base as f32;
            }
            value
        };
        let mut points = Vec::with_capacity(count);
        // Walk the surface as one long strip of area, dropping a point each
        // time another share of it has gone by.
        let share = total / count.max(1) as f32;
        let mut covered = 0.0;
        let mut next = share * 0.5;
        for triangle in &self.triangles {
            covered += area(triangle);
            while next < covered {
                let number = points.len() as u32 + 1;
                let (mut u, mut v) = (halton(number, 2), halton(number, 3));
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let point =
                    triangle[0] + (triangle[1] - triangle[0]) * u + (triangle[2] - triangle[0]) * v;
                points.push(matrix.transform_point3(point));
                next += share;
            }
        }
        points
    }

    /// Where along the way from `from` to `to` the object is first met, as
    /// a fraction of the way.
    fn first_crossing(&self, from: Vec3, to: Vec3) -> Option<f32> {
        // Work in the object's own space, where its shape does not change.
        let inverse = self.matrix().inverse();
        let (from, to) = (inverse.transform_point3(from), inverse.transform_point3(to));
        if !crosses_box(from, to, &self.local_bounds) {
            return None;
        }
        self.triangles
            .iter()
            .filter_map(|triangle| crossing(from, to, triangle))
            .min_by(f32::total_cmp)
    }

    /// Whether a point is inside the object. Only closed shapes have an
    /// inside; a floor does not.
    fn contains(&self, point: Vec3) -> bool {
        let local = self.matrix().inverse().transform_point3(point);
        let bounds = &self.local_bounds;
        if local.cmplt(bounds.min).any() || local.cmpgt(bounds.max).any() {
            return false;
        }
        // A point is inside a closed surface if a line from it to far away
        // crosses the surface an odd number of times. The direction is
        // skewed so that it does not run along edges of boxes.
        let far = local + Vec3::new(0.3713, 0.8327, 0.4119) * (bounds.radius() * 4.0 + 1.0);
        let crossings = self
            .triangles
            .iter()
            .filter(|triangle| crossing(local, far, triangle).is_some())
            .count();
        crossings % 2 == 1
    }
}

/// Where a set's model files come from.
#[derive(Clone, Copy)]
enum Models<'a> {
    Folder(&'a Path),
    Read(&'a dyn Fn(&str) -> Result<Vec<u8>, String>),
}

impl Posture {
    fn of(pose: PoseName, figure: &figure::Figure) -> Self {
        Self {
            pose,
            hip_rise: figure.hip_rise,
            lean: figure.lean,
            eye: figure.eye,
            upright: figure.upright,
        }
    }
}

impl Stage {
    /// Build a set. Model files are looked for relative to `folder`.
    pub fn build(set: &Set, folder: &Path) -> Result<Self, String> {
        Self::build_using(set, Models::Folder(folder))
    }

    /// Build a set where there is no folder to read from, as in a browser.
    /// `read` is asked for each model file by the name the set gives it,
    /// and must hand back one with everything in it, such as a `.glb` or
    /// a `.usdz`.
    pub fn build_from(
        set: &Set,
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        Self::build_using(set, Models::Read(read))
    }

    fn build_using(set: &Set, folder: Models<'_>) -> Result<Self, String> {
        let mut stage = Self {
            frames_per_second: 24.0,
            scene: Scene::default(),
            objects: Vec::new(),
            lights: Vec::new(),
            warnings: Vec::new(),
        };
        let defaults = Environment::default();
        stage.scene.environment = Environment {
            sky: set.surroundings.sky.unwrap_or(defaults.sky),
            ground: set.surroundings.ground.unwrap_or(defaults.ground),
            background: set.surroundings.background.unwrap_or(defaults.background),
        };
        for object in &set.objects {
            stage.add_object(object, folder)?;
        }
        for light in &set.lights {
            stage.add_light(light, folder)?;
        }
        if let Some(hdri) = &set.surroundings.hdri {
            let wrong = |problem: String| format!("surroundings.hdri: {problem}");
            let bytes = match folder {
                Models::Folder(folder) => std::fs::read(folder.join(&hdri.file))
                    .map_err(|error| wrong(format!("could not read {}: {error}", hdri.file)))?,
                Models::Read(read) => read(&hdri.file).map_err(wrong)?,
            };
            let mut map = corrode_core::sky::SkyMap::from_hdr(&bytes)
                .map_err(|problem| wrong(format!("{}: {problem}", hdri.file)))?;
            map.turn = hdri.turn_deg.to_radians();
            map.backdrop = hdri
                .backdrop
                .unwrap_or(set.surroundings.background.is_none());
            map.strength = match (hdri.lux, hdri.strength) {
                (Some(lux), _) => {
                    // What level ground gets from the map as it is.
                    let weights = corrode_core::color::acescg_luminance_weights().as_vec3();
                    let level = map.irradiance(Vec3::Y).dot(weights);
                    if level <= 0.0 {
                        return Err(wrong(format!(
                            "{} sends no light down, so it cannot be scaled to {lux} lux",
                            hdri.file
                        )));
                    }
                    lux / level
                }
                (None, strength) => strength.unwrap_or(1.0),
            };
            stage.scene.sky_map = Some(map);
        }
        if let Some(sun) = &set.surroundings.sun {
            stage.add_daylight(sun, &set.surroundings)?;
        } else if set.lights.is_empty() {
            stage.scene.add_default_light_if_unlit();
            stage
                .warnings
                .push("the set has no lights; a default key light was added".into());
        }
        Ok(stage)
    }

    fn add_object(&mut self, object: &Object, folder: Models<'_>) -> Result<(), String> {
        let position = Vec3::from(object.position);
        let rotation_deg = Vec3::from(object.rotation_deg);
        let scale = match object.kind {
            ObjectType::Model => object.scale.unwrap_or(1.0),
            _ => 1.0,
        };
        let node = self.scene.add_node(Node {
            name: Some(object.id.clone()),
            transform: Transform {
                translation: position,
                rotation: rotation(rotation_deg),
                scale: Vec3::splat(scale),
            },
            ..Node::default()
        });

        let size = object.size.as_deref().unwrap_or(&[]);
        let mut figure_height = None;
        let mesh = match object.kind {
            ObjectType::Box => {
                let [width, height, depth] = [size[0], size[1], size[2]];
                shifted(shapes::cuboid(width, height, depth), Vec3::Y * height * 0.5)
            }
            ObjectType::Sphere => {
                let radius = object.radius.unwrap_or(0.5);
                shifted(shapes::sphere(radius, 32), Vec3::Y * radius)
            }
            ObjectType::Floor => shapes::plane(size[0], size[1]),
            ObjectType::Wall => {
                let height = object.height.unwrap_or(2.5);
                shifted(
                    shapes::cuboid(
                        object.length.unwrap_or(1.0),
                        height,
                        object.thickness.unwrap_or(0.1),
                    ),
                    Vec3::Y * height * 0.5,
                )
            }
            ObjectType::Figure => {
                let height = object.height.unwrap_or(figure::DEFAULT_HEIGHT);
                figure_height = Some(height);
                // Built standing; `pose` below gives it its pose.
                figure::mesh(height)
            }
            ObjectType::Model => {
                let triangles = self.add_model(object, node, folder)?;
                self.push_object(object, node, None, scale, triangles);
                return Ok(());
            }
        };

        let default_color = match object.kind {
            ObjectType::Figure => [0.42, 0.42, 0.45],
            ObjectType::Floor => [0.35, 0.35, 0.35],
            _ => [0.6, 0.6, 0.6],
        };
        let [r, g, b] = object.color.unwrap_or(default_color);
        let material = self.scene.add_material(Material {
            name: Some(object.id.clone()),
            base_color: [r, g, b, 1.0],
            roughness: object.roughness.unwrap_or(0.7).clamp(0.0, 1.0),
            emissive: object.glow.unwrap_or([0.0; 3]),
            ..Material::default()
        });
        let mesh = mesh.with_material(material);
        let mut triangles = Vec::new();
        triangles_of(&mesh, Mat4::IDENTITY, &mut triangles);
        let child = self.scene.add_mesh(mesh, Transform::IDENTITY);
        self.scene.nodes[child].parent = Some(node);
        self.push_object(object, node, figure_height, scale, triangles);
        if let Some(height) = figure_height {
            let added = self.objects.last_mut().expect("just pushed");
            let standing = figure::posed(height, PoseName::Standing, 0.0);
            added.posture = Some(Posture::of(PoseName::Standing, &standing));
            added.figure = Some(FigureParts {
                mesh: self.scene.nodes[child]
                    .mesh
                    .expect("the child holds the mesh"),
                material,
                rest: object.pose.unwrap_or_default(),
                shown: (PoseName::Standing, 0),
            });
            let index = self.objects.len() - 1;
            self.show_pose(index, object.pose.unwrap_or_default(), 0);
        }
        Ok(())
    }

    fn push_object(
        &mut self,
        object: &Object,
        node: usize,
        figure_height: Option<f32>,
        scale: f32,
        triangles: Vec<[Vec3; 3]>,
    ) {
        let position = Vec3::from(object.position);
        let rotation_deg = Vec3::from(object.rotation_deg);
        self.objects.push(StageObject {
            id: object.id.clone(),
            node,
            figure_height,
            posture: None,
            figure: None,
            rest_position: position,
            rest_rotation_deg: rotation_deg,
            scale,
            position,
            rotation_deg,
            local_bounds: bounds_of(&triangles),
            triangles,
        });
    }

    /// Bring a model file into the scene under `root`, and return its
    /// surface relative to `root`.
    fn add_model(
        &mut self,
        object: &Object,
        root: usize,
        folder: Models<'_>,
    ) -> Result<Vec<[Vec3; 3]>, String> {
        let file = object.file.as_deref().unwrap_or_default();
        let imported = match folder {
            Models::Folder(folder) => import::load(folder.join(file)),
            Models::Read(read) => {
                let bytes =
                    read(file).map_err(|error| format!("object \"{}\": {error}", object.id))?;
                import::load_slice(&bytes)
            }
        }
        .map_err(|error| format!("object \"{}\": {error}", object.id))?;
        for warning in imported.warnings {
            self.warnings.push(format!("{file}: {warning}"));
        }
        let model = imported.scene;

        let mut triangles = Vec::new();
        for (node, matrix) in model.nodes.iter().zip(model.world_matrices()) {
            if let Some(mesh) = node.mesh {
                triangles_of(&model.meshes[mesh], matrix, &mut triangles);
            }
        }

        let scene = &mut self.scene;
        let (nodes, meshes, materials, textures, images) = (
            scene.nodes.len(),
            scene.meshes.len(),
            scene.materials.len(),
            scene.textures.len(),
            scene.images.len(),
        );
        scene.images.extend(model.images);
        scene
            .textures
            .extend(model.textures.into_iter().map(|mut texture| {
                texture.image += images;
                texture
            }));
        scene
            .materials
            .extend(model.materials.into_iter().map(|mut material| {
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
        scene
            .meshes
            .extend(model.meshes.into_iter().map(|mut mesh| {
                for primitive in &mut mesh.primitives {
                    primitive.material = primitive.material.map(|index| index + materials);
                }
                mesh
            }));
        // The model's own cameras and lights are left behind: the set and
        // its shots supply those.
        scene.nodes.extend(model.nodes.into_iter().map(|node| Node {
            parent: Some(node.parent.map_or(root, |parent| parent + nodes)),
            mesh: node.mesh.map(|mesh| mesh + meshes),
            camera: None,
            light: None,
            ..node
        }));
        Ok(triangles)
    }

    /// Add the sun where it is, and a sky to go with it unless the set
    /// gives its own.
    fn add_daylight(
        &mut self,
        sun: &crate::project::SunSpec,
        surroundings: &crate::project::Surroundings,
    ) -> Result<(), String> {
        let at = sun
            .position()
            .map_err(|problem| format!("surroundings.sun: {problem}"))?;
        let daylight = corrode_core::sun::clear_sky(at.elevation_deg);
        let to_sun = at.direction(sun.north_deg);
        if daylight.sun_lux > 0.0 {
            self.add_plain_light(&LightSpec {
                id: "sun".into(),
                kind: Some(LightType::Sun),
                fixture: None,
                dim: None,
                position: (to_sun * 100.0).to_array(),
                aim: [0.0; 3],
                lux: Some(daylight.sun_lux as f32),
                candela: None,
                lumens: None,
                kelvin: None,
                color: Some(daylight.sun_color),
                cone_deg: None,
                ies: None,
            })?;
        } else {
            self.warnings.push(format!(
                "the sun is {:.1} degrees below the horizon then, so only the sky lights the set",
                -at.elevation_deg
            ));
        }
        // Level ground is lit by the sun and the sky, and sends a fifth
        // of it back up. The sky is as bright as gives the ground the
        // light it should have from it.
        let on_ground =
            daylight.sun_lux * at.elevation_deg.to_radians().sin().max(0.0) + daylight.sky_lux;
        let pi = std::f64::consts::PI;
        let ground = (0.2 * on_ground / pi) as f32;
        let sky = ((6.0 * daylight.sky_lux / pi) as f32 - ground).max(0.0) / 5.0;
        let environment = &mut self.scene.environment;
        if surroundings.ground.is_none() {
            environment.ground = [ground; 3];
        }
        if surroundings.sky.is_none() {
            environment.sky = daylight.sky_color.map(|channel| channel * sky);
        }
        if surroundings.background.is_none() {
            environment.background = environment.sky;
        }
        Ok(())
    }

    /// Add a light, reading its IES file if it has one.
    fn add_light(&mut self, spec: &LightSpec, folder: Models<'_>) -> Result<(), String> {
        let spec = &spec
            .filled()
            .map_err(|problem| format!("light \"{}\": {problem}", spec.id))?;
        let Some(file) = spec.ies.as_deref() else {
            return self.add_plain_light(spec);
        };
        let wrong = |problem: String| format!("light \"{}\": {file}: {problem}", spec.id);
        let bytes = match folder {
            Models::Folder(folder) => std::fs::read(folder.join(file))
                .map_err(|error| wrong(format!("cannot be read: {error}")))?,
            Models::Read(read) => read(file).map_err(wrong)?,
        };
        let lamp = corrode_core::ies::Photometry::parse(&String::from_utf8_lossy(&bytes))
            .map_err(wrong)?;
        let (peak, profile) = lamp.profile().map_err(wrong)?;
        let candela = match (spec.candela, spec.lumens) {
            (Some(candela), _) => f64::from(candela),
            (None, Some(lumens)) => peak * f64::from(lumens) / lamp.lumens().max(1e-9),
            (None, None) => peak,
        };
        let position = Vec3::from(spec.position);
        let direction = (Vec3::from(spec.aim) - position).normalize_or(Vec3::NEG_Y);
        // Straight down has no side to call up.
        let up = if direction.cross(Vec3::Y).length() < 1e-3 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let candela = candela * f64::from(spec.dim.unwrap_or(1.0));
        let color = match (spec.color, spec.kelvin) {
            (Some(color), _) => color,
            (None, Some(kelvin)) => color::rec709_from_kelvin(f64::from(kelvin)),
            (None, None) => [1.0; 3],
        };
        let node = self.scene.add_light(
            Light {
                name: Some(spec.id.clone()),
                color,
                intensity: candela as f32,
                kind: LightKind::Point { range: None },
                profile: Some(profile),
            },
            Transform::looking_at(position, position + direction, up),
        );
        self.scene.nodes[node].name = Some(spec.id.clone());
        self.lights.push(StageLight {
            id: spec.id.clone(),
            kind: spec.kind(),
            position,
            direction,
            intensity: candela as f32,
            color,
            cone: None,
            profile: Some(profile),
        });
        let mut different: Vec<&corrode_core::ies::Profile> = Vec::new();
        for light in &self.lights {
            if let Some(profile) = &light.profile
                && !different.contains(&profile)
            {
                different.push(profile);
            }
        }
        if different.len() > corrode_core::render::MAX_PROFILES {
            return Err(format!(
                "light \"{}\": a set can have lights from {} different IES files, and this is \
                 one more",
                spec.id,
                corrode_core::render::MAX_PROFILES
            ));
        }
        Ok(())
    }

    fn add_plain_light(&mut self, spec: &LightSpec) -> Result<(), String> {
        let position = Vec3::from(spec.position);
        let direction = (Vec3::from(spec.aim) - position).normalize_or(Vec3::NEG_Y);
        let color = match (spec.color, spec.kelvin) {
            (Some(color), _) => color,
            (None, Some(kelvin)) => color::rec709_from_kelvin(f64::from(kelvin)),
            (None, None) => [1.0; 3],
        };
        let half_cone = (spec.cone_deg.unwrap_or(45.0) * 0.5).to_radians();
        // A spot fades out over the outer fifth of its cone.
        let inner_cone = half_cone * 0.8;
        let dim = spec.dim.unwrap_or(1.0);
        let (kind, intensity, cone) = match spec.kind() {
            LightType::Sun => (LightKind::Directional, spec.lux.unwrap_or(0.0), None),
            LightType::Point => {
                let candela = spec
                    .candela
                    .or(spec
                        .lumens
                        .map(|lumens| lumens / (4.0 * std::f32::consts::PI)))
                    .unwrap_or(0.0);
                (LightKind::Point { range: None }, candela, None)
            }
            LightType::Spot => {
                // Lumens are taken to be spread evenly over the cone.
                let solid_angle = 2.0 * std::f32::consts::PI * (1.0 - half_cone.cos());
                let candela = spec
                    .candela
                    .or(spec.lumens.map(|lumens| lumens / solid_angle))
                    .unwrap_or(0.0);
                (
                    LightKind::Spot {
                        range: None,
                        inner_cone,
                        outer_cone: half_cone,
                    },
                    candela,
                    Some((inner_cone.cos(), half_cone.cos())),
                )
            }
        };
        let node = self.scene.add_light(
            Light {
                profile: None,
                name: Some(spec.id.clone()),
                color,
                intensity: intensity * dim,
                kind,
            },
            Transform::looking_at(position, position + direction, Vec3::Y),
        );
        self.scene.nodes[node].name = Some(spec.id.clone());
        self.lights.push(StageLight {
            id: spec.id.clone(),
            kind: spec.kind(),
            position,
            direction,
            intensity: intensity * dim,
            color,
            cone,
            profile: None,
        });
        Ok(())
    }

    /// Give a figure the mesh of a pose, at a step of its stride.
    fn show_pose(&mut self, index: usize, pose: PoseName, step: u32) {
        let object = &mut self.objects[index];
        let (Some(parts), Some(height)) = (&mut object.figure, object.figure_height) else {
            return;
        };
        if parts.shown == (pose, step) {
            return;
        }
        parts.shown = (pose, step);
        let posed = figure::posed(height, pose, step as f32 / STRIDE_STEPS as f32);
        object.posture = Some(Posture::of(pose, &posed));
        let mesh = posed.mesh.with_material(parts.material);
        let mut triangles = Vec::new();
        triangles_of(&mesh, Mat4::IDENTITY, &mut triangles);
        object.local_bounds = bounds_of(&triangles);
        object.triangles = triangles;
        self.scene.meshes[parts.mesh] = mesh;
    }

    /// Put every object where the shot has it at a frame of the shot,
    /// and every figure in its pose.
    pub fn pose(&mut self, shot: &Shot, frame: f64) {
        let seconds = frame / self.frames_per_second;
        for index in 0..self.objects.len() {
            let object = &mut self.objects[index];
            object.position = object.rest_position;
            object.rotation_deg = object.rest_rotation_deg;
            let mut pose = object.figure.map(|parts| parts.rest);
            // How far a figure on a path has come, if it is on its way.
            let mut travelled = None;
            for action in shot
                .action
                .iter()
                .filter(|action| action.object == object.id)
            {
                if let Some(position) = &action.position {
                    object.position = Vec3::from(position.at(frame));
                }
                if let Some(path) = &action.path {
                    let point = path.at(seconds);
                    object.position = Vec3::from(point.position);
                    object.rotation_deg = Vec3::new(0.0, point.heading_deg, 0.0);
                    if point.moving && action.pose.is_none() && pose.is_some() {
                        // Faster than a brisk walk is a run.
                        pose = Some(if path.speed > 2.5 {
                            PoseName::Running
                        } else {
                            PoseName::Walking
                        });
                    }
                    travelled = Some(point.travelled);
                }
                if let Some(rotation_deg) = &action.rotation_deg {
                    object.rotation_deg = Vec3::from(rotation_deg.at(frame));
                }
                if action.pose.is_some() && pose.is_some() {
                    pose = action.pose;
                }
            }
            let transform = &mut self.scene.nodes[object.node].transform;
            transform.translation = object.position;
            transform.rotation = rotation(object.rotation_deg);

            if let (Some(pose), Some(height)) = (pose, object.figure_height) {
                // Along a path the legs keep step with the ground: two
                // steps to a stride. Elsewhere a stride is held half way.
                let step = match (pose.step(), travelled) {
                    (Some(length), Some(travelled)) => {
                        let strides = travelled / (2.0 * length * height);
                        (strides.fract() * STRIDE_STEPS as f32) as u32 % STRIDE_STEPS
                    }
                    (Some(_), None) => STRIDE_STEPS / 4,
                    (None, _) => 0,
                };
                self.show_pose(index, pose, step);
            }
        }
    }

    /// Where a shot has an object at a frame, without moving anything on
    /// the stage.
    pub fn place_of(&self, index: usize, shot: &Shot, frame: f64) -> Vec3 {
        let object = &self.objects[index];
        let mut place = object.rest_position;
        for action in shot
            .action
            .iter()
            .filter(|action| action.object == object.id)
        {
            if let Some(position) = &action.position {
                place = Vec3::from(position.at(frame));
            }
            if let Some(path) = &action.path {
                place = Vec3::from(path.at(frame / self.frames_per_second).position);
            }
        }
        place
    }

    /// The index of an object by name.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.objects.iter().position(|object| object.id == id)
    }

    /// The first object met on the way from `from` to `to`, leaving out
    /// those in `ignore`, and how far along the way it is as a fraction.
    pub fn first_between(&self, from: Vec3, to: Vec3, ignore: &[usize]) -> Option<(usize, f32)> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(index, _)| !ignore.contains(index))
            .filter_map(|(index, object)| Some((index, object.first_crossing(from, to)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The object a point is inside, if any, leaving out those in `ignore`.
    pub fn containing(&self, point: Vec3, ignore: &[usize]) -> Option<usize> {
        self.objects
            .iter()
            .enumerate()
            .position(|(index, object)| !ignore.contains(&index) && object.contains(point))
    }
}

/// Whether a shot moves anything on the set.
pub fn moves_objects(shot: &Shot) -> bool {
    shot.action.iter().any(|action| {
        action.path.is_some()
            || action.position.as_ref().is_some_and(|value| value.moves())
            || action
                .rotation_deg
                .as_ref()
                .is_some_and(|value| value.moves())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;

    fn stage(objects: &str, lights: &str) -> Stage {
        let text = format!(
            r#"{{"corrode": 1, "name": "t", "sets": {{"s": {{"objects": {objects}, "lights": {lights}}}}}}}"#
        );
        let project = Project::from_json(&text).unwrap();
        Stage::build(&project.sets["s"], Path::new(".")).unwrap()
    }

    #[test]
    fn objects_rest_on_their_position() {
        let stage = stage(
            r#"[{"id": "crate", "type": "box", "size": [1, 2, 3], "position": [5, 0.5, -1]},
                {"id": "ball", "type": "sphere", "radius": 0.25},
                {"id": "MARA", "type": "figure", "height": 1.6, "position": [0, 0, 2]}]"#,
            "[]",
        );
        let bounds = stage.objects[0].bounds();
        assert!((bounds.min - Vec3::new(4.5, 0.5, -2.5)).length() < 1e-5);
        assert!((bounds.max - Vec3::new(5.5, 2.5, 0.5)).length() < 1e-5);
        let ball = stage.objects[1].bounds();
        assert!(ball.min.y.abs() < 1e-5 && (ball.max.y - 0.5).abs() < 1e-5);
        let figure = stage.objects[2].bounds();
        assert!((figure.max.y - 1.6).abs() < 1e-4);
        assert_eq!(stage.objects[2].figure_height, Some(1.6));
        // No lights were given, so one was added and said so.
        assert_eq!(stage.warnings.len(), 1);
    }

    /// A set with a walker and a crate, and a shot with these actions.
    fn acted(walker: &str, action: &str) -> Result<(Stage, Project), String> {
        let text = format!(
            r#"{{"corrode": 1, "name": "t", "frame_rate": "25",
            "sets": {{"s": {{"objects": [
                {{"id": "floor", "type": "floor", "size": [40, 40]}},
                {{"id": "MARA", "type": "figure", "height": 1.7 {walker}}},
                {{"id": "crate", "type": "box", "size": [1, 1, 1], "position": [9, 0, 9]}}]}}}},
            "sequences": [{{"name": "a", "scenes": [{{"name": "1", "set": "s", "shots": [
                {{"id": "1", "seconds": 10,
                  "camera": {{"position": [0, 1.5, 12], "look_at": [0, 1, 0]}},
                  "action": [{action}]}}]}}]}}]}}"#
        );
        let project = Project::from_json(&text).map_err(|problems| problems.join("; "))?;
        let mut stage = Stage::build(&project.sets["s"], Path::new("."))?;
        stage.frames_per_second = project.frame_rate().as_f64();
        Ok((stage, project))
    }

    #[test]
    fn a_fixture_fills_in_what_a_light_leaves_out() {
        let set = |lights: &str| -> Result<Stage, String> {
            let set: Set = serde_json::from_str(&format!(
                r#"{{"objects": [{{"id": "floor", "type": "floor", "size": [4, 4]}}],
                    "lights": [{lights}]}}"#
            ))
            .unwrap();
            Stage::build(&set, Path::new("."))
        };
        let Ok(stage) = set(
            r#"{"id": "key", "fixture": "fresnel-1k", "position": [0, 3, 0]},
               {"id": "spotted", "fixture": "fresnel-1k", "position": [0, 3, 0], "cone_deg": 20},
               {"id": "half", "fixture": "fresnel-1k", "position": [0, 3, 0], "dim": 0.5},
               {"id": "gelled", "fixture": "fresnel-1k", "position": [0, 3, 0], "kelvin": 5600},
               {"id": "bare", "fixture": "bulb-60", "position": [1, 2, 0]},
               {"id": "measured", "fixture": "fresnel-1k", "position": [0, 3, 0], "candela": 500}"#,
        ) else {
            panic!("the set should build")
        };
        let light = |id: &str| stage.lights.iter().find(|light| light.id == id).unwrap();
        // 7500 lumens over a 50 degree cone.
        let flood = 7500.0 / (2.0 * std::f32::consts::PI * (1.0 - 25f32.to_radians().cos()));
        let key = light("key");
        assert_eq!(key.kind, LightType::Spot);
        assert!((key.intensity - flood).abs() < 1.0, "{}", key.intensity);
        assert!(key.color[0] > key.color[2] * 2.0, "tungsten is warm");
        // Spotted in, the same light in a narrower beam is stronger.
        assert!(light("spotted").intensity > flood * 5.0);
        assert!((light("half").intensity - flood * 0.5).abs() < 1.0);
        assert!(light("gelled").color[2] > key.color[2] * 2.0);
        assert_eq!(light("bare").kind, LightType::Point);
        assert!((light("bare").intensity - 800.0 / (4.0 * std::f32::consts::PI)).abs() < 0.1);
        assert_eq!(light("measured").intensity, 500.0);
    }

    #[test]
    fn a_panorama_lights_a_set_and_can_be_scaled_to_lux() {
        // Bright above, dark below, written beside the project.
        let folder = std::env::temp_dir().join(format!("corrode-hdri-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let pixels: Vec<[f32; 3]> = (0..64 * 32)
            .map(|index| if index / 64 < 16 { [2.0; 3] } else { [0.0; 3] })
            .collect();
        std::fs::write(
            folder.join("sky.hdr"),
            corrode_core::sky::write_hdr(64, 32, &pixels),
        )
        .unwrap();
        let set = |hdri: &str, more: &str| -> Set {
            serde_json::from_str(&format!(
                r#"{{"surroundings": {{"hdri": {hdri} {more}}}, "objects": [
                    {{"id": "floor", "type": "floor", "size": [4, 4]}}]}}"#
            ))
            .unwrap()
        };
        let stage =
            Stage::build(&set(r#"{"file": "sky.hdr", "turn_deg": 90}"#, ""), &folder).unwrap();
        let map = stage.scene.sky_map.as_ref().unwrap();
        assert_eq!((map.width, map.height), (64, 32));
        assert!((map.turn - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(map.backdrop && map.strength == 1.0);
        // Level ground gets 2 pi from it as it is; asked for 10 000 lux,
        // it is scaled to give that.
        let level = map.irradiance(Vec3::Y).y;
        assert!((level - 2.0 * std::f32::consts::PI).abs() < 0.2, "{level}");
        let scaled =
            Stage::build(&set(r#"{"file": "sky.hdr", "lux": 10000}"#, ""), &folder).unwrap();
        let map = scaled.scene.sky_map.as_ref().unwrap();
        let weights = corrode_core::color::acescg_luminance_weights().as_vec3();
        assert!((map.irradiance(Vec3::Y).dot(weights) - 10_000.0).abs() < 1.0);
        // A background colour keeps the map out of sight unless asked.
        let hidden = Stage::build(
            &set(r#"{"file": "sky.hdr"}"#, r#", "background": [0, 0, 0]"#),
            &folder,
        )
        .unwrap();
        assert!(!hidden.scene.sky_map.as_ref().unwrap().backdrop);
        let shown = Stage::build(
            &set(
                r#"{"file": "sky.hdr", "backdrop": true}"#,
                r#", "background": [0, 0, 0]"#,
            ),
            &folder,
        )
        .unwrap();
        assert!(shown.scene.sky_map.as_ref().unwrap().backdrop);

        // What is wrong with a file is said, with its name.
        let missing = Stage::build(&set(r#"{"file": "gone.hdr"}"#, ""), &folder)
            .err()
            .unwrap();
        assert!(
            missing.contains("surroundings.hdri: could not read gone.hdr"),
            "{missing}"
        );
        std::fs::write(folder.join("bad.hdr"), b"P6 not this").unwrap();
        let bad = Stage::build(&set(r#"{"file": "bad.hdr"}"#, ""), &folder)
            .err()
            .unwrap();
        assert!(
            bad.contains("bad.hdr: this is not a Radiance .hdr picture"),
            "{bad}"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_figure_walks_a_path_in_step_and_stops_standing() {
        // Four metres along X, then four along Z, at a walk.
        let (mut stage, project) = acted(
            "",
            r#"{"object": "MARA", "path": {"points": [[0, 0, 0], [4, 0, 0], [4, 0, 4]],
                "speed": 1.6, "start_s": 1, "ease_s": 0.5}}"#,
        )
        .unwrap();
        let shot = project.shots()[0].shot;
        let at = |stage: &mut Stage, seconds: f64| {
            stage.pose(shot, seconds * 25.0);
            let mara = &stage.objects[1];
            (
                mara.position,
                mara.rotation_deg.y,
                mara.posture.unwrap().pose,
            )
        };
        // Waiting to set off: standing at the start, turned the way it
        // will go.
        let (position, heading, pose) = at(&mut stage, 0.5);
        assert_eq!(position, Vec3::ZERO);
        assert!(
            (heading - 90.0).abs() < 1e-3 && pose == PoseName::Standing,
            "{heading}"
        );
        // Up to speed after half a second, having covered 0.4 m; then
        // 1.6 m every second.
        let (position, _, pose) = at(&mut stage, 1.5);
        assert!((position.x - 0.4).abs() < 1e-4, "{position}");
        assert_eq!(pose, PoseName::Walking);
        let (position, heading, _) = at(&mut stage, 2.5);
        assert!(
            (position - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4,
            "{position}"
        );
        assert!((heading - 90.0).abs() < 1e-3);
        // Round the corner it faces the new way, having turned through it.
        let (position, heading, _) = at(&mut stage, 3.75);
        assert!(
            (position - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-3,
            "{position}"
        );
        assert!((heading - 45.0).abs() < 1.0, "{heading}");
        let (position, heading, _) = at(&mut stage, 4.5);
        assert!(
            (position - Vec3::new(4.0, 0.0, 1.2)).length() < 1e-3,
            "{position}"
        );
        assert!(heading.abs() < 1e-3);
        // Eight metres at 1.6 m/s, and half a second for getting going
        // and stopping: arrived, and standing, at 6.5 s.
        let (position, _, pose) = at(&mut stage, 6.4);
        assert!(position.z < 4.0 && pose == PoseName::Walking);
        let (position, heading, pose) = at(&mut stage, 6.6);
        assert_eq!(position, Vec3::new(4.0, 0.0, 4.0));
        assert!(heading.abs() < 1e-3 && pose == PoseName::Standing);

        // The legs keep step with the ground: a stride of 1.394 m for
        // someone 1.7 m tall, so the same legs every 1.394 m and the
        // other legs half way between.
        let legs = |stage: &mut Stage, travelled: f64| {
            // Cruising: travelled = 1.6 (t - 1.25).
            stage.pose(shot, (travelled / 1.6 + 1.25) * 25.0);
            let mara = &stage.objects[1];
            let bounds = mara.local_bounds;
            (bounds.min.z, bounds.max.z, mara.triangles.len())
        };
        let (a, b) = (legs(&mut stage, 1.0), legs(&mut stage, 1.0 + 1.394));
        assert!(
            (a.0 - b.0).abs() < 0.03 && (a.1 - b.1).abs() < 0.03,
            "{a:?} {b:?}"
        );
        let passing = legs(&mut stage, 1.394);
        let spread = legs(&mut stage, 1.394 * 1.25);
        assert!(
            spread.1 - spread.0 > passing.1 - passing.0 + 0.3,
            "{passing:?} {spread:?}"
        );
        assert_eq!(a.2, passing.2);
        // The scene's mesh is the one being checked against.
        let mesh = stage.objects[1].figure.unwrap().mesh;
        let mut seen = Vec::new();
        triangles_of(&stage.scene.meshes[mesh], Mat4::IDENTITY, &mut seen);
        assert_eq!(seen, stage.objects[1].triangles);
        assert!(moves_objects(shot));
    }

    #[test]
    fn poses_come_from_the_set_or_the_shot_and_things_can_travel_too() {
        // Sitting on the set; the shot has her run, and a crate slide.
        let (mut stage, project) = acted(
            r#", "pose": "sitting""#,
            r#"{"object": "crate", "path": {"points": [[9, 0, 9], [9, 0, 5]], "speed": 2, "ease_s": 0}}"#,
        )
        .unwrap();
        let shot = project.shots()[0].shot;
        let sitting = stage.objects[1].posture.unwrap();
        assert_eq!(sitting.pose, PoseName::Sitting);
        assert!((stage.objects[1].bounds().max.y - 1.29).abs() < 0.03);
        stage.pose(shot, 25.0);
        assert_eq!(stage.objects[1].posture.unwrap(), sitting);
        // The crate has gone two metres and faces the way it goes.
        assert!((stage.objects[2].position - Vec3::new(9.0, 0.0, 7.0)).length() < 1e-4);
        assert!((stage.objects[2].rotation_deg.y.abs() - 180.0).abs() < 1e-3);
        assert!(stage.objects[2].posture.is_none());

        // A pose in the shot wins over the set's, and over the walk a
        // path would give; faster than 2.5 m/s is a run.
        let fast = r#"{"object": "MARA", "path": {"points": [[0, 0, 0], [0, 0, 30]], "speed": 4}}"#;
        let (mut stage, project) = acted(r#", "pose": "sitting""#, fast).unwrap();
        stage.pose(project.shots()[0].shot, 50.0);
        assert_eq!(stage.objects[1].posture.unwrap().pose, PoseName::Running);
        let crawl = r#"{"object": "MARA", "pose": "crouching",
            "path": {"points": [[0, 0, 0], [0, 0, 30]], "speed": 0.5}}"#;
        let (mut stage, project) = acted("", crawl).unwrap();
        stage.pose(project.shots()[0].shot, 50.0);
        assert_eq!(stage.objects[1].posture.unwrap().pose, PoseName::Crouching);
        // Lying, she is found where she lies.
        let (mut stage, project) = acted("", r#"{"object": "MARA", "pose": "lying"}"#).unwrap();
        stage.pose(project.shots()[0].shot, 0.0);
        let bounds = stage.objects[1].bounds();
        assert!(
            bounds.max.y < 0.3 && bounds.max.z - bounds.min.z > 1.6,
            "{bounds:?}"
        );
        assert!(stage.containing(Vec3::new(0.0, 0.1, -0.4), &[]).is_some());
        assert!(stage.containing(Vec3::new(0.0, 1.0, 0.0), &[]).is_none());

        for (walker, action, expected) in [
            (
                "",
                r#"{"object": "crate", "pose": "sitting"}"#,
                "\"crate\" is not a figure",
            ),
            (
                "",
                r#"{"object": "MARA", "path": {"points": [[0, 0, 0]], "speed": 1}}"#,
                "action[0].path: needs two or more \"points\"",
            ),
            (
                "",
                r#"{"object": "MARA", "path": {"points": [[0, 0, 0], [1, 0, 0]], "speed": 0}}"#,
                "\"speed\" must be greater than 0",
            ),
            (
                "",
                r#"{"object": "MARA", "position": [1, 0, 0],
                    "path": {"points": [[0, 0, 0], [1, 0, 0]], "speed": 1}}"#,
                "give \"path\" or \"position\", not both",
            ),
            (
                "",
                r#"{"object": "MARA", "pose": "flying"}"#,
                "unknown variant `flying`",
            ),
        ] {
            let problem = acted(walker, action).map(|_| ()).unwrap_err();
            assert!(
                problem.contains(expected),
                "wanted {expected:?} in {problem:?}"
            );
        }
    }

    #[test]
    fn turning_about_y_turns_facing_towards_x() {
        let stage = stage(
            r#"[{"id": "A", "type": "figure"},
                {"id": "B", "type": "figure", "rotation_deg": [0, 90, 0]}]"#,
            "[]",
        );
        assert!((stage.objects[0].facing() - Vec3::Z).length() < 1e-5);
        assert!((stage.objects[1].facing() - Vec3::X).length() < 1e-5);
    }

    #[test]
    fn finds_what_is_in_the_way() {
        let stage = stage(
            r#"[{"id": "floor", "type": "floor", "size": [20, 20]},
                {"id": "wall", "type": "wall", "length": 4, "height": 3, "position": [0, 0, 5]},
                {"id": "post", "type": "box", "size": [0.2, 3, 0.2], "position": [0, 0, 2]}]"#,
            "[]",
        );
        let eye = Vec3::new(0.0, 1.5, 0.0);
        // Straight ahead: the post comes first, 1.9 m along a 10 m line.
        let (index, along) = stage
            .first_between(eye, Vec3::new(0.0, 1.5, 10.0), &[])
            .unwrap();
        assert_eq!(stage.objects[index].id, "post");
        assert!((along - 0.19).abs() < 1e-4, "{along}");
        // Leaving the post out, the wall, whose near face is at 4.95 m.
        let (index, along) = stage
            .first_between(eye, Vec3::new(0.0, 1.5, 10.0), &[2])
            .unwrap();
        assert_eq!(stage.objects[index].id, "wall");
        assert!((along - 0.495).abs() < 1e-4);
        // Past the end of the wall there is nothing.
        assert!(
            stage
                .first_between(eye, Vec3::new(8.0, 1.5, 10.0), &[])
                .is_none()
        );
        // Downwards, the floor.
        let (index, _) = stage
            .first_between(eye, Vec3::new(1.0, -1.0, 0.0), &[])
            .unwrap();
        assert_eq!(stage.objects[index].id, "floor");
    }

    #[test]
    fn knows_inside_from_outside() {
        let stage = stage(
            r#"[{"id": "floor", "type": "floor", "size": [20, 20]},
                {"id": "wall", "type": "wall", "length": 4, "height": 3, "thickness": 0.5, "position": [0, 0, 5], "rotation_deg": [0, 30, 0]}]"#,
            "[]",
        );
        let inside = stage.containing(Vec3::new(0.0, 1.0, 5.0), &[]);
        assert_eq!(
            inside.map(|index| stage.objects[index].id.as_str()),
            Some("wall")
        );
        assert_eq!(stage.containing(Vec3::new(0.0, 1.0, 5.0), &[1]), None);
        assert_eq!(stage.containing(Vec3::new(0.0, 1.0, 4.0), &[]), None);
        assert_eq!(stage.containing(Vec3::new(0.0, 3.5, 5.0), &[]), None);
        // A floor has no inside, even just under it.
        assert_eq!(stage.containing(Vec3::new(3.0, -0.01, 0.0), &[]), None);
    }

    #[test]
    fn lights_take_lumens_and_kelvin() {
        let stage = stage(
            "[]",
            r#"[{"id": "bulb", "type": "point", "position": [0, 2, 0], "lumens": 800, "kelvin": 2700},
                {"id": "sun", "type": "sun", "position": [0, 10, 0], "aim": [0, 0, 0], "lux": 100000},
                {"id": "spot", "type": "spot", "position": [0, 3, 0], "aim": [0, 0, 0], "lumens": 1000, "cone_deg": 60}]"#,
        );
        // 800 lumens spread over the whole sphere.
        assert!((stage.lights[0].intensity - 63.66).abs() < 0.01);
        assert!(stage.lights[0].color[0] > stage.lights[0].color[2] * 3.0);
        assert!((stage.lights[1].direction - Vec3::NEG_Y).length() < 1e-6);
        // 1000 lumens over a 60 degree cone: 2 pi (1 - cos 30) steradians.
        assert!(
            (stage.lights[2].intensity - 1187.9).abs() < 0.5,
            "{}",
            stage.lights[2].intensity
        );
        assert_eq!(stage.scene.lights.len(), 3);
        assert!(stage.warnings.is_empty());
    }

    #[test]
    fn a_shot_can_move_objects() {
        let text = r#"{"corrode": 1, "name": "t",
            "sets": {"s": {"objects": [{"id": "MARA", "type": "figure"}]}},
            "sequences": [{"name": "a", "scenes": [{"name": "1", "set": "s", "shots": [
                {"id": "1A", "subject": "MARA", "size": "full",
                 "action": [{"object": "MARA", "position": {"keys": [
                    {"frame": 0, "value": [0, 0, 0]}, {"frame": 48, "value": [4, 0, 0]}]}}]}]}]}]}"#;
        let project = Project::from_json(text).unwrap();
        let shot = project.shot("1A").unwrap().shot;
        let mut stage = Stage::build(&project.sets["s"], Path::new(".")).unwrap();
        assert!(moves_objects(shot));
        stage.pose(shot, 12.0);
        assert_eq!(stage.objects[0].position, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(
            stage.scene.nodes[stage.objects[0].node]
                .transform
                .translation
                .x,
            1.0
        );
    }
}
