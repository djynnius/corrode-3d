//! `corrode inspect`: what is in a file?

use std::path::Path;

use corrode_core::gltf_import;
use corrode_core::scene::{LightKind, Projection, Scene, SceneStats};
use serde::Serialize;

use crate::Report;

#[derive(Serialize)]
pub struct Stats {
    nodes: usize,
    meshes: usize,
    triangles: usize,
    vertices: usize,
    materials: usize,
    textures: usize,
    images: usize,
    cameras: usize,
    lights: usize,
}

impl From<SceneStats> for Stats {
    fn from(stats: SceneStats) -> Self {
        Self {
            nodes: stats.nodes,
            meshes: stats.meshes,
            triangles: stats.triangles,
            vertices: stats.vertices,
            materials: stats.materials,
            textures: stats.textures,
            images: stats.images,
            cameras: stats.cameras,
            lights: stats.lights,
        }
    }
}

/// The box around everything in the scene, in metres.
#[derive(Serialize)]
pub struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
    size: [f32; 3],
}

#[derive(Serialize)]
pub struct CameraInfo {
    /// Position in this list, usable as `--camera`.
    pub index: usize,
    /// Name of the camera, or of the node that carries it.
    pub name: Option<String>,
    pub projection: &'static str,
    /// Vertical field of view in degrees, for perspective cameras.
    pub vertical_fov_degrees: Option<f32>,
    /// Where the camera is in the world, in metres.
    pub position: [f32; 3],
}

#[derive(Serialize)]
pub struct LightInfo {
    name: Option<String>,
    kind: &'static str,
    /// Lux for directional lights, candela for point and spot lights.
    intensity: f32,
    unit: &'static str,
    color: [f32; 3],
    position: [f32; 3],
}

#[derive(Serialize)]
pub struct Inspection {
    stats: Stats,
    bounds: Option<Bounds>,
    cameras: Vec<CameraInfo>,
    lights: Vec<LightInfo>,
    materials: Vec<Option<String>>,
    warnings: Vec<String>,
}

/// The cameras placed in a scene, in the order `--camera` counts them.
pub fn cameras(scene: &Scene) -> Vec<CameraInfo> {
    scene
        .camera_nodes()
        .into_iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let view = scene.view_from(node)?;
            let camera = &scene.cameras[scene.nodes[node].camera?];
            Some(CameraInfo {
                index,
                name: camera
                    .name
                    .clone()
                    .or_else(|| scene.nodes[node].name.clone()),
                projection: match view.projection {
                    Projection::Perspective { .. } => "perspective",
                    Projection::Orthographic { .. } => "orthographic",
                },
                vertical_fov_degrees: match view.projection {
                    Projection::Perspective { yfov, .. } => Some(yfov.to_degrees()),
                    Projection::Orthographic { .. } => None,
                },
                position: view.position.to_array(),
            })
        })
        .collect()
}

pub fn stats(scene: &Scene) -> Stats {
    scene.stats().into()
}

impl Report for Inspection {
    fn print_text(&self) {
        let s = &self.stats;
        println!(
            "{} triangles in {} meshes, {} materials, {} textures",
            s.triangles, s.meshes, s.materials, s.textures
        );
        match &self.bounds {
            Some(bounds) => println!(
                "Size: {:.3} x {:.3} x {:.3} m",
                bounds.size[0], bounds.size[1], bounds.size[2]
            ),
            None => println!("The scene holds no geometry."),
        }
        if self.cameras.is_empty() {
            println!("Cameras: none");
        } else {
            println!("Cameras:");
            for camera in &self.cameras {
                let name = camera.name.as_deref().unwrap_or("(unnamed)");
                match camera.vertical_fov_degrees {
                    Some(fov) => println!("  {}: {name}, {fov:.1} degrees", camera.index),
                    None => println!("  {}: {name}, orthographic", camera.index),
                }
            }
        }
        if self.lights.is_empty() {
            println!("Lights: none");
        } else {
            println!("Lights:");
            for light in &self.lights {
                let name = light.name.as_deref().unwrap_or("(unnamed)");
                println!(
                    "  {name}: {}, {} {}",
                    light.kind, light.intensity, light.unit
                );
            }
        }
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }
}

pub fn run(input: &Path) -> Result<Inspection, String> {
    let imported = gltf_import::load(input).map_err(|error| error.to_string())?;
    let scene = &imported.scene;
    let world = scene.world_matrices();

    let lights = scene
        .nodes
        .iter()
        .zip(&world)
        .filter_map(|(node, matrix)| {
            let light = scene.lights.get(node.light?)?;
            let (kind, unit) = match light.kind {
                LightKind::Directional => ("directional", "lux"),
                LightKind::Point { .. } => ("point", "candela"),
                LightKind::Spot { .. } => ("spot", "candela"),
            };
            Some(LightInfo {
                name: light.name.clone().or_else(|| node.name.clone()),
                kind,
                intensity: light.intensity,
                unit,
                color: light.color,
                position: matrix.w_axis.truncate().to_array(),
            })
        })
        .collect();

    Ok(Inspection {
        stats: stats(scene),
        bounds: scene.bounds().map(|bounds| Bounds {
            min: bounds.min.to_array(),
            max: bounds.max.to_array(),
            size: bounds.size().to_array(),
        }),
        cameras: cameras(scene),
        lights,
        materials: scene
            .materials
            .iter()
            .map(|material| material.name.clone())
            .collect(),
        warnings: imported.warnings,
    })
}
