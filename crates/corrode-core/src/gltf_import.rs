//! Reading glTF 2.0 files (`.gltf` and `.glb`) into a [`Scene`].

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use glam::{Quat, Vec3};

use crate::scene::{
    AlphaMode, Camera, Image, Light, LightKind, Material, Mesh, Node, Primitive, Projection, Scene,
    Texture, Transform, Vertex, Wrap,
};

/// Extensions this importer understands. Anything else a file uses is
/// reported as a warning.
const SUPPORTED_EXTENSIONS: [&str; 2] = ["KHR_lights_punctual", "KHR_materials_emissive_strength"];

/// A scene read from a file, with notes on anything that was left out.
#[derive(Debug)]
pub struct Imported {
    pub scene: Scene,
    /// Things in the file that were ignored or changed, in plain language.
    pub warnings: Vec<String>,
}

/// Why a file could not be read.
#[derive(Debug)]
pub struct ImportError(String);

impl ImportError {
    pub(crate) fn new(message: String) -> Self {
        Self(message)
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

/// Read a `.gltf` or `.glb` file, along with any files it refers to.
pub fn load(path: impl AsRef<Path>) -> Result<Imported, ImportError> {
    let path = path.as_ref();
    let (document, buffers, images) = gltf::import(path)
        .map_err(|error| ImportError(format!("could not read {}: {error}", path.display())))?;
    Ok(convert(&document, &buffers, images))
}

/// Read a `.glb` file, or a `.gltf` file with everything embedded, from
/// memory.
pub fn load_slice(bytes: &[u8]) -> Result<Imported, ImportError> {
    let (document, buffers, images) = gltf::import_slice(bytes)
        .map_err(|error| ImportError(format!("could not read the glTF data: {error}")))?;
    Ok(convert(&document, &buffers, images))
}

/// Collects warnings, keeping one copy of each in a stable order.
#[derive(Default)]
struct Warnings(BTreeSet<String>);

impl Warnings {
    fn add(&mut self, warning: impl Into<String>) {
        self.0.insert(warning.into());
    }
}

fn convert(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    images: Vec<gltf::image::Data>,
) -> Imported {
    let mut warnings = Warnings::default();
    let mut scene = Scene::default();

    for extension in document.extensions_used() {
        if !SUPPORTED_EXTENSIONS.contains(&extension) {
            warnings.add(format!(
                "the {extension} extension is not supported and was ignored"
            ));
        }
    }
    let animations = document.animations().count();
    if animations > 0 {
        warnings.add(format!(
            "{animations} animation(s) were ignored; the scene is shown in its rest pose"
        ));
    }
    if document.skins().count() > 0 {
        warnings.add("skinning is not supported yet; skinned meshes are shown unposed");
    }
    if document.scenes().count() > 1 {
        warnings.add("the file holds several scenes; only the default one was read");
    }

    scene.images = images
        .into_iter()
        .enumerate()
        .map(|(index, image)| convert_image(index, image, &mut warnings))
        .collect();

    scene.textures = document
        .textures()
        .map(|texture| {
            let sampler = texture.sampler();
            Texture {
                image: texture.source().index(),
                wrap_u: convert_wrap(sampler.wrap_s()),
                wrap_v: convert_wrap(sampler.wrap_t()),
                smooth: sampler.mag_filter() != Some(gltf::texture::MagFilter::Nearest),
            }
        })
        .collect();

    scene.materials = document
        .materials()
        .map(|material| convert_material(&material, &mut warnings))
        .collect();

    scene.meshes = document
        .meshes()
        .map(|mesh| Mesh {
            name: mesh.name().map(str::to_owned),
            primitives: mesh
                .primitives()
                .filter_map(|primitive| convert_primitive(&primitive, buffers, &mut warnings))
                .collect(),
        })
        .collect();

    scene.cameras = document
        .cameras()
        .map(|camera| Camera {
            name: camera.name().map(str::to_owned),
            projection: match camera.projection() {
                gltf::camera::Projection::Perspective(perspective) => Projection::Perspective {
                    yfov: perspective.yfov(),
                    znear: perspective.znear(),
                },
                gltf::camera::Projection::Orthographic(orthographic) => Projection::Orthographic {
                    ymag: orthographic.ymag(),
                    znear: orthographic.znear(),
                    zfar: orthographic.zfar(),
                },
            },
        })
        .collect();

    if let Some(lights) = document.lights() {
        scene.lights = lights
            .map(|light| Light {
                profile: None,
                name: light.name().map(str::to_owned),
                color: light.color(),
                intensity: light.intensity(),
                kind: match light.kind() {
                    gltf::khr_lights_punctual::Kind::Directional => LightKind::Directional,
                    gltf::khr_lights_punctual::Kind::Point => LightKind::Point {
                        range: light.range(),
                    },
                    gltf::khr_lights_punctual::Kind::Spot {
                        inner_cone_angle,
                        outer_cone_angle,
                    } => LightKind::Spot {
                        range: light.range(),
                        inner_cone: inner_cone_angle,
                        outer_cone: outer_cone_angle,
                    },
                },
            })
            .collect();
    }

    let root = document
        .default_scene()
        .or_else(|| document.scenes().next());
    match root {
        Some(root) => {
            for node in root.nodes() {
                add_node(&mut scene, &node, None);
            }
        }
        None => warnings.add("the file holds no scene"),
    }

    Imported {
        scene,
        warnings: warnings.0.into_iter().collect(),
    }
}

fn add_node(scene: &mut Scene, node: &gltf::Node, parent: Option<usize>) {
    let (translation, rotation, scale) = node.transform().decomposed();
    let index = scene.add_node(Node {
        name: node.name().map(str::to_owned),
        parent,
        transform: Transform {
            translation: Vec3::from(translation),
            rotation: Quat::from_array(rotation).normalize(),
            scale: Vec3::from(scale),
        },
        mesh: node.mesh().map(|mesh| mesh.index()),
        camera: node.camera().map(|camera| camera.index()),
        light: node.light().map(|light| light.index()),
    });
    for child in node.children() {
        add_node(scene, &child, Some(index));
    }
}

fn convert_wrap(mode: gltf::texture::WrappingMode) -> Wrap {
    match mode {
        gltf::texture::WrappingMode::Repeat => Wrap::Repeat,
        gltf::texture::WrappingMode::MirroredRepeat => Wrap::MirroredRepeat,
        gltf::texture::WrappingMode::ClampToEdge => Wrap::ClampToEdge,
    }
}

fn convert_image(index: usize, image: gltf::image::Data, warnings: &mut Warnings) -> Image {
    use gltf::image::Format;

    let pixels = &image.pixels;
    let high = |bytes: &[u8]| (u16::from_ne_bytes([bytes[0], bytes[1]]) >> 8) as u8;
    let unit = |bytes: &[u8]| {
        let value = f32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let rgba: Vec<u8> = match image.format {
        Format::R8 => pixels.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        Format::R8G8 => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        Format::R8G8B8 => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        Format::R8G8B8A8 => pixels.clone(),
        Format::R16 => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| {
                let v = high(p);
                [v, v, v, 255]
            })
            .collect(),
        Format::R16G16 => pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let v = high(p);
                [v, v, v, high(&p[2..])]
            })
            .collect(),
        Format::R16G16B16 => pixels
            .as_chunks::<6>()
            .0
            .iter()
            .flat_map(|p| [high(p), high(&p[2..]), high(&p[4..]), 255])
            .collect(),
        Format::R16G16B16A16 => pixels
            .as_chunks::<8>()
            .0
            .iter()
            .flat_map(|p| [high(p), high(&p[2..]), high(&p[4..]), high(&p[6..])])
            .collect(),
        Format::R32G32B32FLOAT => pixels
            .as_chunks::<12>()
            .0
            .iter()
            .flat_map(|p| [unit(p), unit(&p[4..]), unit(&p[8..]), 255])
            .collect(),
        Format::R32G32B32A32FLOAT => pixels
            .as_chunks::<16>()
            .0
            .iter()
            .flat_map(|p| [unit(p), unit(&p[4..]), unit(&p[8..]), unit(&p[12..])])
            .collect(),
    };

    let expected = image.width as usize * image.height as usize * 4;
    if rgba.len() != expected || expected == 0 {
        warnings.add(format!(
            "image {index} could not be decoded and was replaced with white"
        ));
        return Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
    }
    Image {
        width: image.width,
        height: image.height,
        rgba,
    }
}

fn convert_material(material: &gltf::Material, warnings: &mut Warnings) -> Material {
    let pbr = material.pbr_metallic_roughness();
    let label = material
        .name()
        .map(|name| format!("material \"{name}\""))
        .unwrap_or_else(|| "a material".into());

    let mut second_uv_set = false;
    let mut texture = |index: usize, tex_coord: u32| {
        second_uv_set |= tex_coord != 0;
        Some(index)
    };

    let base_color_texture = pbr
        .base_color_texture()
        .and_then(|info| texture(info.texture().index(), info.tex_coord()));
    let metallic_roughness_texture = pbr
        .metallic_roughness_texture()
        .and_then(|info| texture(info.texture().index(), info.tex_coord()));
    let normal = material.normal_texture();
    let normal_texture = normal
        .as_ref()
        .and_then(|info| texture(info.texture().index(), info.tex_coord()));
    let occlusion = material.occlusion_texture();
    let occlusion_texture = occlusion
        .as_ref()
        .and_then(|info| texture(info.texture().index(), info.tex_coord()));
    let emissive_texture = material
        .emissive_texture()
        .and_then(|info| texture(info.texture().index(), info.tex_coord()));

    if second_uv_set {
        warnings.add(format!(
            "{label} uses a second set of texture coordinates, which is not supported; \
             the first set was used instead"
        ));
    }

    let strength = material.emissive_strength().unwrap_or(1.0);
    Material {
        name: material.name().map(str::to_owned),
        base_color: pbr.base_color_factor(),
        base_color_texture,
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        metallic_roughness_texture,
        normal_texture,
        normal_scale: normal.map_or(1.0, |info| info.scale()),
        occlusion_texture,
        occlusion_strength: occlusion.map_or(1.0, |info| info.strength()),
        emissive: material.emissive_factor().map(|value| value * strength),
        emissive_texture,
        alpha_mode: match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask {
                cutoff: material.alpha_cutoff().unwrap_or(0.5),
            },
            gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        },
        double_sided: material.double_sided(),
    }
}

fn convert_primitive(
    primitive: &gltf::Primitive,
    buffers: &[gltf::buffer::Data],
    warnings: &mut Warnings,
) -> Option<Primitive> {
    use gltf::mesh::Mode;

    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));

    let Some(positions) = reader.read_positions() else {
        warnings.add("a mesh part with no positions was skipped");
        return None;
    };
    let positions: Vec<[f32; 3]> = positions.collect();
    let count = positions.len();

    let listed: Vec<u32> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None => (0..count as u32).collect(),
    };
    let mut indices: Vec<u32> = match primitive.mode() {
        Mode::Triangles => listed,
        Mode::TriangleStrip => (0..listed.len().saturating_sub(2))
            .flat_map(|i| {
                // Every second triangle in a strip runs the other way round.
                if i % 2 == 0 {
                    [listed[i], listed[i + 1], listed[i + 2]]
                } else {
                    [listed[i + 1], listed[i], listed[i + 2]]
                }
            })
            .collect(),
        Mode::TriangleFan => (1..listed.len().saturating_sub(1))
            .flat_map(|i| [listed[0], listed[i], listed[i + 1]])
            .collect(),
        Mode::Points | Mode::Lines | Mode::LineLoop | Mode::LineStrip => {
            warnings.add("points and lines are not supported and were skipped");
            return None;
        }
    };
    indices.truncate(indices.len() / 3 * 3);
    if indices.iter().any(|&index| index as usize >= count) {
        warnings.add("a mesh part that refers to missing vertices was skipped");
        return None;
    }
    if indices.is_empty() {
        return None;
    }

    if primitive.morph_targets().len() > 0 {
        warnings.add("morph targets are not supported yet and were ignored");
    }

    let normals: Option<Vec<[f32; 3]>> = reader
        .read_normals()
        .map(Iterator::collect)
        .filter(|normals: &Vec<_>| normals.len() == count);
    let uvs: Option<Vec<[f32; 2]>> = reader
        .read_tex_coords(0)
        .map(|uvs| uvs.into_f32().collect())
        .filter(|uvs: &Vec<_>| uvs.len() == count);
    let colors: Option<Vec<[f32; 4]>> = reader
        .read_colors(0)
        .map(|colors| colors.into_rgba_f32().collect())
        .filter(|colors: &Vec<_>| colors.len() == count);

    let corner = |index: usize, normal: [f32; 3]| Vertex {
        position: positions[index],
        normal,
        uv: uvs.as_ref().map_or([0.0; 2], |uvs| uvs[index]),
        color: colors.as_ref().map_or([1.0; 4], |colors| colors[index]),
    };

    let (vertices, indices) = match &normals {
        Some(normals) => (
            (0..count)
                .map(|index| corner(index, normals[index]))
                .collect(),
            indices,
        ),
        None => {
            // The format asks for flat shading when a mesh has no normals,
            // so give every triangle its own three corners.
            let mut vertices = Vec::with_capacity(indices.len());
            for triangle in indices.as_chunks::<3>().0.iter() {
                let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| i as usize);
                let (pa, pb, pc) = (
                    Vec3::from(positions[a]),
                    Vec3::from(positions[b]),
                    Vec3::from(positions[c]),
                );
                let normal = (pb - pa).cross(pc - pa).normalize_or(Vec3::Y).to_array();
                vertices.extend([corner(a, normal), corner(b, normal), corner(c, normal)]);
            }
            let indices = (0..vertices.len() as u32).collect();
            (vertices, indices)
        }
    };

    Some(Primitive {
        vertices,
        indices,
        material: primitive.material().index(),
    })
}

/// Helpers for building small glTF files in tests.
#[cfg(test)]
pub(crate) mod testing {
    /// Wrap glTF JSON and its binary buffer into a `.glb` file.
    pub fn glb(json: &str, binary: &[u8]) -> Vec<u8> {
        let mut json = json.as_bytes().to_vec();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut binary = binary.to_vec();
        while !binary.len().is_multiple_of(4) {
            binary.push(0);
        }
        let total = 12 + 8 + json.len() + 8 + binary.len();
        let mut file = Vec::with_capacity(total);
        file.extend(b"glTF");
        file.extend(2u32.to_le_bytes());
        file.extend((total as u32).to_le_bytes());
        file.extend((json.len() as u32).to_le_bytes());
        file.extend(b"JSON");
        file.extend(json);
        file.extend((binary.len() as u32).to_le_bytes());
        file.extend(b"BIN\0");
        file.extend(binary);
        file
    }

    /// One triangle in the XY plane, facing positive Z, as raw buffer bytes:
    /// three positions followed by three 16-bit indices.
    pub fn triangle_buffer() -> Vec<u8> {
        let mut buffer = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            buffer.extend(value.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            buffer.extend(index.to_le_bytes());
        }
        buffer
    }

    /// A file with one red triangle under a moved parent node, a spot light
    /// and a camera.
    pub fn triangle_glb() -> Vec<u8> {
        let json = r#"{
            "asset": { "version": "2.0" },
            "extensionsUsed": ["KHR_lights_punctual", "KHR_made_up"],
            "extensions": { "KHR_lights_punctual": { "lights": [
                { "type": "spot", "color": [1, 0.5, 0.25], "intensity": 40,
                  "spot": { "innerConeAngle": 0.2, "outerConeAngle": 0.4 } }
            ] } },
            "scene": 0,
            "scenes": [{ "nodes": [0, 2, 3] }],
            "nodes": [
                { "name": "parent", "translation": [0, 2, 0], "children": [1] },
                { "name": "triangle", "mesh": 0, "scale": [2, 2, 2] },
                { "name": "lamp", "extensions": { "KHR_lights_punctual": { "light": 0 } } },
                { "name": "camera", "camera": 0, "translation": [0, 0, 5] }
            ],
            "cameras": [{ "type": "perspective",
                          "perspective": { "yfov": 0.5, "znear": 0.25 } }],
            "meshes": [{ "primitives": [
                { "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }
            ] }],
            "materials": [{
                "name": "red",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1, 0, 0, 1],
                    "metallicFactor": 0,
                    "roughnessFactor": 0.4
                },
                "alphaMode": "MASK",
                "alphaCutoff": 0.3,
                "doubleSided": true
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                  "min": [0, 0, 0], "max": [1, 1, 0] },
                { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 6 }
            ],
            "buffers": [{ "byteLength": 42 }]
        }"#;
        glb(json, &triangle_buffer())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_small_file() {
        let Imported { scene, warnings } = load_slice(&testing::triangle_glb()).unwrap();

        assert_eq!(
            warnings,
            ["the KHR_made_up extension is not supported and was ignored"]
        );

        let stats = scene.stats();
        assert_eq!(stats.nodes, 4);
        assert_eq!(stats.triangles, 1);
        assert_eq!(stats.cameras, 1);
        assert_eq!(stats.lights, 1);

        // The triangle is doubled in size and lifted two metres.
        let bounds = scene.bounds().unwrap();
        assert!((bounds.min - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-6);
        assert!((bounds.max - Vec3::new(2.0, 4.0, 0.0)).length() < 1e-6);
        assert_eq!(scene.nodes[1].parent, Some(0));

        let material = &scene.materials[0];
        assert_eq!(material.name.as_deref(), Some("red"));
        assert_eq!(material.base_color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(material.roughness, 0.4);
        assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.3 });
        assert!(material.double_sided);

        assert_eq!(
            scene.lights[0],
            Light {
                profile: None,
                name: None,
                color: [1.0, 0.5, 0.25],
                intensity: 40.0,
                kind: LightKind::Spot {
                    range: None,
                    inner_cone: 0.2,
                    outer_cone: 0.4,
                },
            }
        );

        let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
        assert_eq!(view.position, Vec3::new(0.0, 0.0, 5.0));
        assert_eq!(
            view.projection,
            Projection::Perspective {
                yfov: 0.5,
                znear: 0.25
            }
        );
    }

    #[test]
    fn meshes_without_normals_are_shaded_flat() {
        let Imported { scene, .. } = load_slice(&testing::triangle_glb()).unwrap();
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.indices, [0, 1, 2]);
        for vertex in &primitive.vertices {
            assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
            assert_eq!(vertex.color, [1.0; 4]);
        }
    }

    #[test]
    fn rejects_data_that_is_not_gltf() {
        let error = load_slice(b"not a model").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("could not read the glTF data")
        );
    }
}
