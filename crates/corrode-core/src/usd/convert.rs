//! From a USD scene put together to one of ours.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot, Quat};

use super::compose::{Composer, Open};
use super::layer::{Prim, Specifier, Value};
use super::material::{Made, Materials, bound};
use super::mesh::{self, get, number, word};
use crate::gltf_import::Imported;
use crate::scene::{
    Camera, Light, LightKind, Material, Mesh, Node, Primitive, Projection, Scene, Transform,
};
use crate::sky::SkyMap;

/// More nodes than could be shown. Stops runaway instancing.
const MAX_NODES: usize = 2_000_000;

pub fn read(name: &str, bytes: &[u8], open: &mut Open) -> Result<Imported, String> {
    let mut composer = Composer::new(open);
    let root = composer.scene(name, bytes)?;
    // USD's own default is the centimetre.
    let meters = root.metadata.get("metersPerUnit").and_then(Value::number);
    let meters = meters.filter(|meters| *meters > 0.0).unwrap_or(0.01);
    let z_up = root.metadata.get("upAxis").and_then(Value::text) == Some("Z");

    let mut converter = Converter {
        root: &root,
        meters,
        scene: Scene::default(),
        composer,
        materials: Materials::default(),
        meshes: HashMap::new(),
        plain: HashMap::new(),
        has_dome: false,
    };
    let turn = if z_up {
        DQuat::from_rotation_x(-FRAC_PI_2)
    } else {
        DQuat::IDENTITY
    };
    let base = DMat4::from_scale_rotation_translation(DVec3::splat(meters), turn, DVec3::ZERO);
    let parent = (base != DMat4::IDENTITY).then(|| {
        converter.scene.add_node(Node {
            name: Some("USD units and axes".into()),
            transform: decomposed(base).0,
            ..Node::default()
        })
    });
    let under = Under {
        node: parent,
        base,
        world: base,
        material: None,
    };
    converter.children(&root, "", &under)?;

    let Converter {
        scene, composer, ..
    } = converter;
    Ok(Imported {
        scene,
        warnings: composer.warnings.into_iter().collect(),
    })
}

/// What a prim has from those above it.
#[derive(Clone)]
struct Under {
    node: Option<usize>,
    /// From USD's units and axes to ours.
    base: DMat4,
    world: DMat4,
    material: Option<(String, bool)>,
}

struct Converter<'s, 'o> {
    root: &'s Prim,
    meters: f64,
    scene: Scene,
    composer: Composer<'o>,
    materials: Materials,
    /// Meshes by where their values are held, so copies are shared.
    meshes: HashMap<String, Option<usize>>,
    /// Materials for things that have none, by side and own colours.
    plain: HashMap<(bool, bool), usize>,
    has_dome: bool,
}

/// A matrix as a place, a turn and a size, and whether that says it all.
fn decomposed(matrix: DMat4) -> (Transform, bool) {
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    if !(scale.is_finite() && rotation.is_finite() && translation.is_finite()) {
        // Something flattened to nothing along one way: keep its size.
        let sizes = [0, 1, 2].map(|axis| matrix.col(axis).truncate().length());
        let transform = Transform {
            translation: matrix.w_axis.truncate().as_vec3(),
            rotation: Quat::IDENTITY,
            scale: DVec3::from(sizes).as_vec3(),
        };
        return (transform, false);
    }
    let again = DMat4::from_scale_rotation_translation(scale, rotation, translation);
    let size = scale.abs().max_element().max(1e-12);
    let exact = (0..3).all(|axis| {
        let gap = again.col(axis).truncate() - matrix.col(axis).truncate();
        gap.length() < size * 1e-4
    });
    let transform = Transform {
        translation: translation.as_vec3(),
        rotation: rotation.as_quat(),
        scale: scale.as_vec3(),
    };
    (transform, exact)
}

/// Where a prim is within its parent, and whether it ignores its parent.
fn placement(prim: &Prim) -> (DMat4, bool) {
    let mut matrix = DMat4::IDENTITY;
    let mut is_free = false;
    let order = get(prim, "xformOpOrder")
        .and_then(Value::texts)
        .unwrap_or_default();
    for name in order {
        if &**name == "!resetXformStack!" {
            (matrix, is_free) = (DMat4::IDENTITY, true);
            continue;
        }
        let (name, is_inverse) = match name.strip_prefix("!invert!") {
            Some(name) => (name, true),
            None => (&**name, false),
        };
        let Some(value) = get(prim, name) else {
            continue;
        };
        let what = name.split(':').nth(1).unwrap_or_default();
        let step = operation(what, value).unwrap_or(DMat4::IDENTITY);
        matrix *= if is_inverse { step.inverse() } else { step };
    }
    (matrix, is_free)
}

fn operation(what: &str, value: &Value) -> Option<DMat4> {
    let turn = |axis: DVec3| Some(DMat4::from_axis_angle(axis, value.number()?.to_radians()));
    Some(match what {
        "translate" => DMat4::from_translation(value.vector::<3>()?.into()),
        "translateX" => DMat4::from_translation(DVec3::X * value.number()?),
        "translateY" => DMat4::from_translation(DVec3::Y * value.number()?),
        "translateZ" => DMat4::from_translation(DVec3::Z * value.number()?),
        "scale" => DMat4::from_scale(value.vector::<3>()?.into()),
        "scaleX" => DMat4::from_scale(DVec3::new(value.number()?, 1.0, 1.0)),
        "scaleY" => DMat4::from_scale(DVec3::new(1.0, value.number()?, 1.0)),
        "scaleZ" => DMat4::from_scale(DVec3::new(1.0, 1.0, value.number()?)),
        "rotateX" => turn(DVec3::X)?,
        "rotateY" => turn(DVec3::Y)?,
        "rotateZ" => turn(DVec3::Z)?,
        "orient" => {
            let [w, x, y, z] = value.vector::<4>()?;
            DMat4::from_quat(DQuat::from_xyzw(x, y, z, w).normalize())
        }
        // Written a row at a time for points on the left, which is the same
        // as a column at a time for points on the right.
        "transform" => DMat4::from_cols_array(&value.vector::<16>()?),
        _ => {
            let [x, y, z] = value.vector::<3>()?.map(f64::to_radians);
            // The first axis named turns first.
            match what {
                "rotateXYZ" => DMat4::from_euler(EulerRot::ZYX, z, y, x),
                "rotateXZY" => DMat4::from_euler(EulerRot::YZX, y, z, x),
                "rotateYXZ" => DMat4::from_euler(EulerRot::ZXY, z, x, y),
                "rotateYZX" => DMat4::from_euler(EulerRot::XZY, x, z, y),
                "rotateZXY" => DMat4::from_euler(EulerRot::YXZ, y, x, z),
                "rotateZYX" => DMat4::from_euler(EulerRot::XYZ, x, y, z),
                _ => return None,
            }
        }
    })
}

impl Converter<'_, '_> {
    fn warn(&mut self, warning: impl Into<String>) {
        self.composer.warnings.insert(warning.into());
    }

    fn children(&mut self, prim: &Prim, path: &str, under: &Under) -> Result<(), String> {
        let mut children: Vec<(&String, &Prim)> = prim.children.iter().collect();
        children.sort_by_key(|(_, child)| child.place);
        for (name, child) in children {
            self.prim(name, child, &format!("{path}/{name}"), under)?;
        }
        Ok(())
    }

    fn prim(&mut self, name: &str, prim: &Prim, path: &str, under: &Under) -> Result<(), String> {
        let is_left_out = prim.specifier != Specifier::Def
            || word(prim, "visibility") == Some("invisible")
            || matches!(word(prim, "purpose"), Some("guide" | "proxy"))
            || matches!(
                prim.kind.as_str(),
                "Material" | "Shader" | "NodeGraph" | "GeomSubset"
            );
        if is_left_out {
            return Ok(());
        }
        if self.scene.nodes.len() >= MAX_NODES {
            return Err("the scene holds too many things".into());
        }
        if prim
            .properties
            .values()
            .any(|property| property.samples.len() > 1)
        {
            self.warn("animation was ignored; the scene is shown at its first moment");
        }

        let (mut local, is_free) = placement(prim);
        if is_free {
            local = under.world.inverse() * under.base * local;
        }
        let world = under.world * local;
        let (transform, is_exact) = decomposed(local);
        if !is_exact {
            self.warn(format!(
                "{path} is slanted, which is not supported; it is shown straightened"
            ));
        }
        let material = match &under.material {
            Some((_, true)) => under.material.clone(),
            _ => bound(prim).or_else(|| under.material.clone()),
        };
        let node = self.scene.add_node(Node {
            name: Some(name.to_owned()),
            parent: under.node,
            transform,
            ..Node::default()
        });
        let below = Under {
            node: Some(node),
            base: under.base,
            world,
            material,
        };

        match prim.kind.as_str() {
            "Mesh" | "Cube" | "Sphere" | "Cylinder" | "Cone" | "Capsule" | "Plane" => {
                self.scene.nodes[node].mesh = self.mesh(name, prim, below.material.as_ref());
            }
            "Camera" => {
                self.scene.cameras.push(self.camera(name, prim, world));
                self.scene.nodes[node].camera = Some(self.scene.cameras.len() - 1);
            }
            "DomeLight" | "DomeLight_1" => self.dome(prim, world),
            kind if kind.ends_with("Light") => match self.light(name, prim, world) {
                Some(light) => {
                    self.scene.lights.push(light);
                    self.scene.nodes[node].light = Some(self.scene.lights.len() - 1);
                }
                None => self.warn(format!(
                    "lights of the kind {kind} are not supported and were skipped"
                )),
            },
            "PointInstancer" => return self.instances(prim, &below),
            "Skeleton" => {
                self.warn("skeletons are not supported; meshes on them are shown unposed");
            }
            "BasisCurves" | "NurbsCurves" | "HermiteCurves" | "NurbsPatch" | "Points"
            | "Volume" | "TetMesh" | "ParticleField" => {
                self.warn(format!(
                    "things of the kind {} are not supported and were skipped",
                    prim.kind
                ));
            }
            _ => {}
        }
        self.children(prim, path, &below)
    }

    /// One copy of a pattern at each of a list of places.
    fn instances(&mut self, prim: &Prim, below: &Under) -> Result<(), String> {
        let patterns = prim
            .properties
            .get("prototypes")
            .map(|p| p.targets.items())
            .unwrap_or_default();
        let numbers = |name: &str| get(prim, name).and_then(Value::numbers).unwrap_or_default();
        let which = get(prim, "protoIndices")
            .and_then(Value::ints)
            .unwrap_or_default();
        let (positions, scales) = (numbers("positions"), numbers("scales"));
        let mut turns = numbers("orientationsf");
        if turns.is_empty() {
            turns = numbers("orientations");
        }
        let (positions, scales) = (positions.as_chunks::<3>().0, scales.as_chunks::<3>().0);
        let turns = turns.as_chunks::<4>().0;
        let ids = get(prim, "ids").and_then(Value::ints);
        let hidden = get(prim, "invisibleIds")
            .and_then(Value::ints)
            .unwrap_or_default();
        for (index, (&pattern, &position)) in which.iter().zip(positions).enumerate() {
            let id = ids
                .as_ref()
                .and_then(|ids| ids.get(index).copied())
                .unwrap_or(index as i64);
            if hidden.contains(&id) {
                continue;
            }
            let Some(path) = usize::try_from(pattern)
                .ok()
                .and_then(|pattern| patterns.get(pattern))
            else {
                continue;
            };
            let Some(pattern) = self.root.at(path) else {
                self.warn(format!("{path}, which is to be copied about, is missing"));
                continue;
            };
            let [w, x, y, z] = turns.get(index).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
            let local = DMat4::from_scale_rotation_translation(
                scales.get(index).copied().unwrap_or([1.0; 3]).into(),
                DQuat::from_xyzw(x, y, z, w).normalize(),
                position.into(),
            );
            let node = self.scene.add_node(Node {
                name: Some(format!("copy {index}")),
                parent: below.node,
                transform: decomposed(local).0,
                ..Node::default()
            });
            let under = Under {
                node: Some(node),
                world: below.world * local,
                ..below.clone()
            };
            let name = path.rsplit('/').next().unwrap_or(path);
            // Patterns are often kept as ones that are not shown themselves.
            if pattern.specifier == Specifier::Def {
                self.prim(name, pattern, path, &under)?;
            } else {
                let mut shown = pattern.clone();
                shown.specifier = Specifier::Def;
                self.prim(name, &shown, path, &under)?;
            }
        }
        Ok(())
    }

    fn mesh(
        &mut self,
        name: &str,
        prim: &Prim,
        material: Option<&(String, bool)>,
    ) -> Option<usize> {
        let double_sided = get(prim, "doubleSided")
            .and_then(Value::truth)
            .unwrap_or(false);
        // Groups of faces with materials of their own.
        let mut groups: Vec<(Vec<i64>, Made)> = Vec::new();
        let overruled = material.is_some_and(|(_, is_strong)| *is_strong);
        let mut parts: Vec<&Prim> = prim
            .children
            .values()
            .filter(|part| part.kind == "GeomSubset")
            .collect();
        parts.sort_by_key(|part| part.place);
        for part in parts.into_iter().filter(|_| !overruled) {
            let is_faces = matches!(word(part, "elementType"), None | Some("face"));
            let Some((path, _)) = bound(part).filter(|_| is_faces) else {
                continue;
            };
            let members = get(part, "indices")
                .and_then(Value::ints)
                .unwrap_or_default();
            let made = self.material(&path, double_sided);
            groups.push((members, made));
        }
        let rest =
            material.map_or_else(Made::default, |(path, _)| self.material(path, double_sided));

        // The same numbers under the same materials make the same mesh.
        let mut key = format!("{} {double_sided} {:?}", prim.kind, rest.index);
        for (name, property) in &prim.properties {
            let at = match mesh::now(property) {
                _ if name.starts_with("xformOp") || name.starts_with("userProperties") => continue,
                Some(Value::Floats(values)) => Arc::as_ptr(values).cast::<u8>() as usize,
                Some(Value::Ints(values)) => Arc::as_ptr(values).cast::<u8>() as usize,
                Some(value) => {
                    key.push_str(&format!(" {name}={value:?}"));
                    continue;
                }
                None => continue,
            };
            key.push_str(&format!(" {name}@{at:x}"));
        }
        let is_mesh = prim.kind == "Mesh";
        for (members, made) in &groups {
            key.push_str(&format!(" {}:{:?}", members.len(), made.index));
        }
        if let Some(&mesh) = self.meshes.get(&key) {
            return mesh;
        }

        let (mut primitives, has_colors) = if is_mesh {
            let asked: Vec<(Vec<i64>, Option<String>)> = groups
                .iter()
                .map(|(members, made)| (members.clone(), made.uv.clone()))
                .collect();
            let Some(built) = mesh::build(prim, &asked, rest.uv.as_deref()) else {
                self.warn(format!("the mesh {name} has no faces and was skipped"));
                return None;
            };
            for warning in built.warnings {
                self.warn(warning);
            }
            (built.groups, built.has_colors)
        } else {
            let mut shape = mesh::shape(prim)?;
            let color = get(prim, "primvars:displayColor").and_then(Value::vector::<3>);
            if let Some([r, g, b]) = color.map(|color| color.map(|value| value as f32)) {
                for vertex in &mut shape.vertices {
                    vertex.color = [r, g, b, 1.0];
                }
            }
            (vec![shape], color.is_some())
        };
        let materials: Vec<Option<usize>> = groups
            .iter()
            .map(|(_, made)| made.index)
            .chain([rest.index])
            .collect();
        for (primitive, &material) in primitives.iter_mut().zip(&materials) {
            match material {
                // A material says what colour a thing is, in place of the
                // colours it carries for want of one.
                Some(_) => {
                    for vertex in &mut primitive.vertices {
                        vertex.color = [1.0; 4];
                    }
                    primitive.material = material;
                }
                None => primitive.material = Some(self.plain(double_sided, has_colors)),
            }
        }
        primitives.retain(|primitive: &Primitive| !primitive.indices.is_empty());
        let index = (!primitives.is_empty()).then(|| {
            self.scene.meshes.push(Mesh {
                name: Some(name.to_owned()),
                primitives,
            });
            self.scene.meshes.len() - 1
        });
        self.meshes.insert(key, index);
        index
    }

    fn material(&mut self, path: &str, double_sided: bool) -> Made {
        self.materials.at(
            self.root,
            path,
            double_sided,
            &mut self.scene,
            &mut self.composer,
        )
    }

    /// The material of things that are given none.
    fn plain(&mut self, double_sided: bool, has_colors: bool) -> usize {
        *self
            .plain
            .entry((double_sided, has_colors))
            .or_insert_with(|| {
                let default = Material::default();
                self.scene.add_material(Material {
                    base_color: if has_colors {
                        [1.0; 4]
                    } else {
                        default.base_color
                    },
                    double_sided,
                    ..default
                })
            })
    }

    fn camera(&self, name: &str, prim: &Prim, world: DMat4) -> Camera {
        let size = |name: &str, default: f64| number(prim, name).unwrap_or(default);
        let gauge = size("verticalAperture", 15.2908);
        let near = get(prim, "clippingRange").and_then(Value::vector::<2>);
        let [near, far] = near.unwrap_or([1.0, 1_000_000.0]);
        let scale = world.z_axis.truncate().length();
        let projection = if word(prim, "projection") == Some("orthographic") {
            Projection::Orthographic {
                // The opening is in tenths of the scene's unit.
                ymag: (gauge / 20.0 * scale) as f32,
                znear: (near * scale) as f32,
                zfar: (far * scale) as f32,
            }
        } else {
            Projection::Perspective {
                yfov: (2.0 * (gauge / (2.0 * size("focalLength", 50.0))).atan()) as f32,
                znear: (near * scale).max(1e-4) as f32,
            }
        };
        Camera {
            name: Some(name.to_owned()),
            projection,
        }
    }

    /// The colour of a light, and how bright its surface is.
    fn glow(&self, prim: &Prim, default: f64) -> ([f64; 3], f64) {
        let value = |name: &str| {
            let old = name.strip_prefix("inputs:").unwrap_or(name);
            get(prim, name).or_else(|| get(prim, old))
        };
        let level =
            |name: &str, default: f64| value(name).and_then(Value::number).unwrap_or(default);
        let mut color = value("inputs:color")
            .and_then(Value::vector::<3>)
            .unwrap_or([1.0; 3]);
        if level("inputs:enableColorTemperature", 0.0) != 0.0 {
            let warmth = crate::color::rec709_from_kelvin(level("inputs:colorTemperature", 6500.0));
            for (channel, warmth) in color.iter_mut().zip(warmth) {
                *channel *= f64::from(warmth);
            }
        }
        (
            color,
            level("inputs:intensity", default) * level("inputs:exposure", 0.0).exp2(),
        )
    }

    fn light(&mut self, name: &str, prim: &Prim, world: DMat4) -> Option<Light> {
        let value = |name: &str, default: f64| {
            let old = name.strip_prefix("inputs:").unwrap_or(name);
            number(prim, name)
                .or_else(|| number(prim, old))
                .unwrap_or(default)
        };
        let is_even = value("inputs:normalize", 0.0) != 0.0;
        let (color, bright) = self.glow(
            prim,
            if prim.kind == "DistantLight" {
                50_000.0
            } else {
                1.0
            },
        );
        // Sizes in the world, in metres.
        let sizes = [0, 1, 2].map(|axis| world.col(axis).truncate().length());
        let unit = self.meters * self.meters;
        let wide = LightKind::Spot {
            range: None,
            inner_cone: 0.0,
            outer_cone: 89.0_f32.to_radians(),
        };
        // A surface of brightness L and size A sends L times A candela
        // straight ahead. With "normalize" the brightness is already
        // divided by the whole surface, in the scene's units.
        let (intensity, kind) = match prim.kind.as_str() {
            "DistantLight" => {
                let half = (value("inputs:angle", 0.53).to_radians() / 2.0).min(FRAC_PI_2);
                let spread = PI * half.sin().powi(2);
                let lux = if is_even || spread == 0.0 {
                    bright
                } else {
                    bright * spread
                };
                (lux, LightKind::Directional)
            }
            "SphereLight" => {
                let radius = value("inputs:radius", 0.5) * sizes[0];
                let is_point = value("treatAsPoint", 0.0) != 0.0;
                let candela = if is_even {
                    bright / 4.0 * unit
                } else if is_point && radius == 0.0 {
                    bright * unit
                } else {
                    bright * PI * radius * radius
                };
                (candela, LightKind::Point { range: None })
            }
            "DiskLight" => {
                let radius = value("inputs:radius", 0.5);
                let area = PI * radius * radius * sizes[0] * sizes[1];
                (
                    if is_even {
                        bright * unit
                    } else {
                        bright * area
                    },
                    wide,
                )
            }
            "RectLight" => {
                let area =
                    value("inputs:width", 1.0) * value("inputs:height", 1.0) * sizes[0] * sizes[1];
                (
                    if is_even {
                        bright * unit
                    } else {
                        bright * area
                    },
                    wide,
                )
            }
            "CylinderLight" => {
                let (radius, length) = (value("inputs:radius", 0.5), value("inputs:length", 1.0));
                let area = 2.0 * radius * length * sizes[0] * sizes[1];
                let candela = if is_even {
                    bright / PI * unit
                } else {
                    bright * area
                };
                (candela, LightKind::Point { range: None })
            }
            _ => return None,
        };
        if prim.kind != "DistantLight" && value("inputs:radius", 0.5) > 0.0 {
            self.warn("lights with a size are shown as points of the same strength");
        }
        // A cone to keep the light in, as a half angle.
        let cone = value("inputs:shaping:cone:angle", 90.0);
        let kind = match kind {
            LightKind::Point { .. } | LightKind::Spot { .. } if cone < 89.0 => {
                let soft = value("inputs:shaping:cone:softness", 0.0).clamp(0.0, 1.0);
                LightKind::Spot {
                    range: None,
                    inner_cone: (cone * (1.0 - soft)).to_radians() as f32,
                    outer_cone: cone.max(0.01).to_radians() as f32,
                }
            }
            kind => kind,
        };
        if word(prim, "inputs:shaping:ies:file").is_some()
            || get(prim, "inputs:texture:file").is_some()
        {
            self.warn("pictures and measured spreads on lights are not supported and were ignored");
        }
        Some(Light {
            name: Some(name.to_owned()),
            color: color.map(|value| value as f32),
            intensity: intensity as f32,
            kind,
            profile: None,
        })
    }

    /// Light from all around.
    fn dome(&mut self, prim: &Prim, world: DMat4) {
        if std::mem::replace(&mut self.has_dome, true) {
            self.warn("only one light from all around is supported; the others were skipped");
            return;
        }
        let (color, bright) = self.glow(prim, 1.0);
        let even = color.map(|value| (value * bright) as f32);
        let file = get(prim, "inputs:texture:file").or_else(|| get(prim, "texture:file"));
        if let Some(file) = file.and_then(Value::text).filter(|file| !file.is_empty()) {
            match self
                .composer
                .file(file)
                .and_then(|bytes| SkyMap::from_hdr(&bytes))
            {
                Ok(mut map) => {
                    // The middle of the picture is along Z in USD and
                    // against it here.
                    let turn = DMat3::from_mat4(world);
                    let (ahead, up) = (turn * DVec3::Z, (turn * DVec3::Y).normalize_or(DVec3::Y));
                    map.turn = (-ahead.x).atan2(-ahead.z) as f32;
                    if up.y < 0.999 {
                        self.warn("a panorama that is tipped over is shown upright");
                    }
                    let mean = (color[0] + color[1] + color[2]) / 3.0;
                    if color.iter().any(|channel| (channel - mean).abs() > 1e-3) {
                        self.warn("the tint of a panorama was ignored");
                    }
                    map.strength = (bright * mean) as f32;
                    self.scene.sky_map = Some(map);
                    return;
                }
                Err(error) => self.warn(format!("the panorama {file} was left out: {error}")),
            }
        }
        self.scene.environment.sky = even;
        self.scene.environment.ground = even;
        self.scene.environment.background = even;
    }
}
