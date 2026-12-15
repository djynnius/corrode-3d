//! The reference renderer: a path tracer for pictures that must be right
//! rather than quick.
//!
//! It follows light backwards from the camera through as many bounces as
//! asked for, so it shows what the preview renderer leaves out: light
//! bouncing between surfaces, soft shadows from every light, light from
//! glowing surfaces, and reflections of the scene in itself. It uses the
//! same surfaces, lights, camera and colour as the preview renderer, and
//! the two agree where the preview is exact.
//!
//! A picture builds up over many samples, each one path of light through
//! every pixel. The same scene, seed and number of samples give the same
//! picture on the same graphics device.
//!
//! The scene is held in textures and traced in a fragment shader, which
//! every graphics backend offers, browsers and phones included.

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Vec3};

use wgpu::util::DeviceExt;

use crate::bvh::Bvh;
use crate::color;
use crate::gpu::Gpu;
use crate::render::{LightUniform, MAX_LIGHTS, RenderError, pack_lights};
use crate::scene::{AlphaMode, Material, Scene, View};

/// The format light is gathered in: linear ACEScg, 32-bit floats.
pub const TRACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Texels across each texture of scene data. The shader has the same.
const DATA_WIDTH: u32 = 1024;
/// Texels that describe each triangle. The shader has the same.
const TRIANGLE_TEXELS: usize = 11;
/// The most memory the scene's images may take once laid out for tracing.
const IMAGE_BUDGET: u64 = 512 << 20;

/// Choices for a traced picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceSettings {
    /// Pictures with different seeds have different noise.
    pub seed: u32,
    /// How many times light may bounce between surfaces on its way to the
    /// camera. 0 gives only light straight from the lights.
    pub max_bounces: u32,
}

impl Default for TraceSettings {
    fn default() -> Self {
        Self {
            seed: 0,
            max_bounces: 8,
        }
    }
}

/// What a pass says about the first surface seen through each pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The surface's normal in the world in the first three values, and
    /// its distance from the camera along the way the camera looks, in
    /// metres, in the fourth. All zero where there is nothing.
    NormalAndDepth,
    /// The surface's base colour, in linear ACEScg.
    Albedo,
    /// The scene node the surface belongs to, its material (0 for none,
    /// otherwise one more than the material's place in the scene) and the
    /// triangle. All -1 where there is nothing.
    Ids,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TraceUniform {
    camera_position: [f32; 3],
    seed: u32,
    camera_right: [f32; 3],
    sample_index: u32,
    camera_up: [f32; 3],
    max_bounces: u32,
    camera_forward: [f32; 3],
    light_count: u32,
    extent: [f32; 2],
    size: [f32; 2],
    lens_radius: f32,
    focus_distance: f32,
    orthographic: u32,
    mode: u32,
    sky: [f32; 3],
    node_count: u32,
    ground: [f32; 3],
    emitter_count: u32,
    background: [f32; 3],
    see_through: u32,
    working_from_rec709: [[f32; 4]; 3],
    /// x: how many times narrower the lens opening is across than up.
    lens_shape: [f32; 4],
    sky_map: [f32; 4],
    sky_size: [f32; 4],
    profiles: [[f32; 4]; crate::render::PROFILE_ROWS],
    lights: [LightUniform; MAX_LIGHTS],
}

/// What a scene came to when laid out for tracing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceStats {
    pub triangles: usize,
    /// Boxes in the tree around the triangles.
    pub nodes: usize,
    /// Triangles that give off light.
    pub emitters: usize,
    /// Lights left out because there were too many.
    pub lights_dropped: usize,
    /// Images left out because there were too many.
    pub images_dropped: usize,
}

/// A scene laid out for tracing.
#[derive(Clone)]
pub struct TraceScene {
    bind_group: wgpu::BindGroup,
    /// The names of the scene's lights, in the order the shader has them.
    light_names: Vec<String>,
    /// Everything the shader is told about the scene; the camera and the
    /// sample are filled in for each pass.
    uniform: TraceUniform,
    stats: TraceStats,
}

impl TraceScene {
    pub fn stats(&self) -> TraceStats {
        self.stats
    }

    /// The names of the scene's lights. One with no name is called by
    /// its number.
    pub fn light_names(&self) -> &[String] {
        &self.light_names
    }

    /// The same scene lit by one of its lights alone; or, with `None`, by
    /// everything that is not one of its lights: its surroundings and its
    /// glowing surfaces, with the background the camera sees. Pictures
    /// of each, added together, make the picture of the whole.
    pub fn lit_only_by(&self, light: Option<usize>) -> Self {
        let mut scene = self.clone();
        for (index, other) in scene.uniform.lights.iter_mut().enumerate() {
            if light != Some(index) {
                other.color = [0.0; 3];
            }
        }
        if light.is_some() {
            let uniform = &mut scene.uniform;
            (uniform.sky, uniform.ground, uniform.background) = ([0.0; 3], [0.0; 3], [0.0; 3]);
            uniform.sky_map[0] = 0.0;
            uniform.sky_size[2] = 0.0;
        }
        scene
    }
}

/// A picture being built up, sample by sample.
pub struct Accumulation {
    width: u32,
    height: u32,
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    /// For reading each of the two textures as the average so far.
    reading: [wgpu::BindGroup; 2],
    samples: u32,
}

impl Accumulation {
    /// Samples gathered so far.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The average of the samples so far: scene light in linear ACEScg,
    /// ready for [`crate::render::Renderer::develop`].
    pub fn average(&self) -> &wgpu::TextureView {
        &self.views[self.latest()]
    }

    /// The texture holding that average.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.textures[self.latest()]
    }

    /// Start again from nothing, as when the camera or the scene changes.
    pub fn restart(&mut self) {
        self.samples = 0;
    }

    fn latest(&self) -> usize {
        // Sample n is written to texture n % 2.
        (self.samples.max(1) as usize - 1) % 2
    }
}

/// The reference renderer.
pub struct Tracer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    scene_layout: wgpu::BindGroupLayout,
    reading_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// Something to bind as the average so far when there is none.
    nothing: wgpu::BindGroup,
    max_size: u32,
    max_layers: u32,
    /// Whether the graphics device finds what rays hit.
    hardware: bool,
}

fn data_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Lay values out as the bytes of a data texture, and say how many rows
/// it has.
fn data_rows(texels: &[[f32; 4]]) -> (Vec<u8>, u32) {
    let rows = texels.len().div_ceil(DATA_WIDTH as usize).max(1);
    let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(texels).to_vec();
    bytes.resize(rows * DATA_WIDTH as usize * 16, 0);
    (bytes, rows as u32)
}

/// Resize a picture by averaging the four nearest pixels.
fn resized(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    if from == to {
        return rgba.to_vec();
    }
    let mut out = Vec::with_capacity((to.0 * to.1 * 4) as usize);
    let at =
        |x: u32, y: u32, channel: usize| f32::from(rgba[((y * from.0 + x) * 4) as usize + channel]);
    for y in 0..to.1 {
        let v = ((y as f32 + 0.5) * from.1 as f32 / to.1 as f32 - 0.5).max(0.0);
        let y0 = (v as u32).min(from.1 - 1);
        let y1 = (y0 + 1).min(from.1 - 1);
        let fy = v - y0 as f32;
        for x in 0..to.0 {
            let u = ((x as f32 + 0.5) * from.0 as f32 / to.0 as f32 - 0.5).max(0.0);
            let x0 = (u as u32).min(from.0 - 1);
            let x1 = (x0 + 1).min(from.0 - 1);
            let fx = u - x0 as f32;
            for channel in 0..4 {
                let top = at(x0, y0, channel) * (1.0 - fx) + at(x1, y0, channel) * fx;
                let bottom = at(x0, y1, channel) * (1.0 - fx) + at(x1, y1, channel) * fx;
                out.push((top * (1.0 - fy) + bottom * fy).round() as u8);
            }
        }
    }
    out
}

impl Tracer {
    /// Whether this graphics device can run the reference renderer: it
    /// must be able to render to 32-bit float pictures, which a few old
    /// phones and browsers cannot.
    pub fn supported(gpu: &Gpu) -> bool {
        gpu.adapter
            .get_texture_format_features(TRACE_FORMAT)
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)
    }

    /// Make a tracer, using the graphics device's own ray tracing if it was
    /// opened with it. Check [`Tracer::supported`] first.
    pub fn new(gpu: &Gpu) -> Self {
        Self::with(gpu, gpu.ray_tracing())
    }

    /// Make a tracer that does not use the graphics device's own ray
    /// tracing, whether it has any or not.
    pub fn in_software(gpu: &Gpu) -> Self {
        Self::with(gpu, false)
    }

    fn with(gpu: &Gpu, hardware: bool) -> Self {
        let device = gpu.device.clone();
        let queue = gpu.queue.clone();

        let mut entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<TraceUniform>() as u64),
                },
                count: None,
            },
            data_entry(1),
            data_entry(2),
            data_entry(3),
            data_entry(4),
            data_entry(7),
            data_entry(8),
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        if hardware {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            });
        }
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode trace scene"),
            entries: &entries,
        });
        let reading_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode trace average"),
            entries: &[data_entry(0)],
        });
        let source = if hardware {
            concat!(
                "enable wgpu_ray_query;\n",
                include_str!("trace.wgsl"),
                include_str!("query.wgsl")
            )
        } else {
            concat!(include_str!("trace.wgsl"), include_str!("walk.wgsl"))
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode trace"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("corrode trace"),
            bind_group_layouts: &[Some(&scene_layout), Some(&reading_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode trace"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(TRACE_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode trace"),
            size: size_of::<TraceUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("corrode trace images"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let empty = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("corrode trace nothing"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TRACE_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let nothing = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode trace nothing"),
            layout: &reading_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&empty),
            }],
        });

        let limits = device.limits();
        Self {
            max_size: limits.max_texture_dimension_2d,
            max_layers: limits.max_texture_array_layers,
            hardware,
            nothing,
            device,
            queue,
            pipeline,
            scene_layout,
            reading_layout,
            uniform_buffer,
            sampler,
        }
    }

    fn data_texture(&self, label: &str, texels: &[[f32; 4]]) -> wgpu::TextureView {
        let (bytes, rows) = data_rows(texels);
        let size = wgpu::Extent3d {
            width: DATA_WIDTH,
            height: rows,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(DATA_WIDTH * 16),
                rows_per_image: None,
            },
            size,
        );
        texture.create_view(&Default::default())
    }

    /// The scene's images as layers of one texture, all made the same
    /// size, and how many were left out.
    fn images(&self, scene: &Scene) -> (wgpu::TextureView, usize) {
        let kept = scene.images.len().min(self.max_layers as usize);
        let mut width = 1;
        let mut height = 1;
        for image in &scene.images[..kept] {
            width = width.max(image.width);
            height = height.max(image.height);
        }
        width = width.min(self.max_size);
        height = height.min(self.max_size);
        while u64::from(width) * u64::from(height) * 4 * kept as u64 > IMAGE_BUDGET {
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: kept.max(1) as u32,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode trace images"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        for (layer, image) in scene.images[..kept].iter().enumerate() {
            if image.width == 0 || image.height == 0 {
                continue;
            }
            let rgba = resized(&image.rgba, (image.width, image.height), (width, height));
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        (view, scene.images.len() - kept)
    }

    /// Lay a scene out for tracing.
    pub fn upload(&self, scene: &Scene) -> Result<TraceScene, RenderError> {
        let world = scene.world_matrices();
        let (images, images_dropped) = self.images(scene);
        let layers = scene.images.len() - images_dropped;

        // Materials: the one used where a surface names none, then the
        // scene's own.
        let fallback = Material::default();
        let layer_of = |texture: Option<usize>| -> f32 {
            texture
                .and_then(|index| scene.textures.get(index))
                .filter(|texture| texture.image < layers)
                .map_or(-1.0, |texture| texture.image as f32)
        };
        let mut materials = Vec::new();
        let mut see_through = false;
        for material in std::iter::once(&fallback).chain(&scene.materials) {
            let alpha = match material.alpha_mode {
                AlphaMode::Opaque => -1.0,
                AlphaMode::Blend => -2.0,
                AlphaMode::Mask { cutoff } => cutoff.max(0.0),
            };
            see_through |= material.alpha_mode != AlphaMode::Opaque;
            materials.push(material.base_color);
            materials.push([material.metallic, material.roughness, alpha, 0.0]);
            materials.push([
                material.emissive[0],
                material.emissive[1],
                material.emissive[2],
                material.normal_scale,
            ]);
            materials.push([
                layer_of(material.base_color_texture),
                layer_of(material.metallic_roughness_texture),
                layer_of(material.normal_texture),
                layer_of(material.emissive_texture),
            ]);
        }

        // Every triangle, placed in the world.
        struct Triangle {
            texels: [[f32; 4]; TRIANGLE_TEXELS],
            area: f32,
            /// How strongly it glows, for choosing among those that do.
            glow: f32,
        }
        let mut corners: Vec<[Vec3; 3]> = Vec::new();
        let mut triangles: Vec<Triangle> = Vec::new();
        for (node_index, (node, matrix)) in scene.nodes.iter().zip(&world).enumerate() {
            let Some(mesh) = node.mesh.and_then(|index| scene.meshes.get(index)) else {
                continue;
            };
            let normal_matrix = Mat3::from_mat4(*matrix).inverse().transpose();
            for primitive in &mesh.primitives {
                let material = primitive
                    .material
                    .filter(|index| *index < scene.materials.len());
                let material_index = material.map_or(0, |index| index + 1);
                let emissive = material.map_or([0.0; 3], |index| scene.materials[index].emissive);
                let glow = emissive[0].max(emissive[1]).max(emissive[2]).max(0.0);
                for triangle in primitive.indices.as_chunks::<3>().0 {
                    let vertex = |corner: usize| primitive.vertices.get(triangle[corner] as usize);
                    let (Some(a), Some(b), Some(c)) = (vertex(0), vertex(1), vertex(2)) else {
                        continue;
                    };
                    let p = [a, b, c].map(|v| matrix.transform_point3(Vec3::from(v.position)));
                    let edge1 = p[1] - p[0];
                    let edge2 = p[2] - p[0];
                    let area = edge1.cross(edge2).length() * 0.5;
                    if !(area.is_finite() && area > 1e-18) {
                        continue;
                    }
                    let n = [a, b, c]
                        .map(|v| (normal_matrix * Vec3::from(v.normal)).normalize_or_zero());
                    corners.push(p);
                    triangles.push(Triangle {
                        texels: [
                            p[0].extend(material_index as f32).to_array(),
                            edge1.extend(node_index as f32).to_array(),
                            // The fourth value is filled in below.
                            edge2.extend(0.0).to_array(),
                            n[0].extend(0.0).to_array(),
                            n[1].extend(0.0).to_array(),
                            n[2].extend(0.0).to_array(),
                            [a.uv[0], a.uv[1], b.uv[0], b.uv[1]],
                            [c.uv[0], c.uv[1], 0.0, 0.0],
                            a.color,
                            b.color,
                            c.color,
                        ],
                        area,
                        glow,
                    });
                }
            }
        }

        let bvh = if self.hardware {
            // The device makes its own.
            Bvh {
                nodes: Vec::new(),
                order: (0..corners.len() as u32).collect(),
            }
        } else {
            Bvh::build(&corners)
        };
        let too_large = |what| RenderError::SceneTooLarge { what };
        let capacity = self.max_size as usize * DATA_WIDTH as usize;
        // Whole numbers are passed to the shader as 32-bit floats, which
        // hold them exactly up to 2^24.
        if triangles.len() * TRIANGLE_TEXELS > capacity || triangles.len() >= (1 << 22) {
            return Err(too_large("triangles"));
        }
        if self.hardware && triangles.len() as u64 * 36 > self.device.limits().max_buffer_size {
            return Err(too_large("triangles"));
        }
        if materials.len() > capacity {
            return Err(too_large("materials"));
        }

        // Glowing triangles are picked as lights in proportion to how much
        // light they give off.
        let total: f64 = triangles
            .iter()
            .map(|triangle| f64::from(triangle.area) * f64::from(triangle.glow))
            .sum();
        let mut emitters = Vec::new();
        let mut triangle_texels = Vec::with_capacity(triangles.len() * TRIANGLE_TEXELS);
        let mut running = 0.0_f64;
        for (place, index) in bvh.order.iter().enumerate() {
            let triangle = &triangles[*index as usize];
            let mut texels = triangle.texels;
            if triangle.glow > 0.0 && total > 0.0 {
                let chance = f64::from(triangle.area) * f64::from(triangle.glow) / total;
                running += chance;
                texels[2][3] = (chance / f64::from(triangle.area)) as f32;
                emitters.push([running as f32, place as f32, 0.0, 0.0]);
            }
            triangle_texels.extend_from_slice(&texels);
        }
        if let Some(last) = emitters.last_mut() {
            // Whatever the rounding, the last one catches every pick.
            last[0] = 2.0;
        }

        let mut node_texels = Vec::with_capacity(bvh.nodes.len() * 2);
        for node in &bvh.nodes {
            let leaf = node.leaf.map_or(-1.0, |(first, count)| {
                (first * crate::bvh::LEAF_SIZE as u32 + count - 1) as f32
            });
            node_texels.push(node.min.extend(node.miss as f32).to_array());
            node_texels.push(node.max.extend(leaf).to_array());
        }

        let packed = pack_lights(scene, &world);
        let mut lights = [LightUniform::zeroed(); MAX_LIGHTS];
        lights[..packed.lights.len()].copy_from_slice(&packed.lights);

        // The panorama, if the scene is lit by one.
        let sky = scene.sky_map.as_ref();
        if sky.is_some_and(|sky| sky.pixels.len() > capacity) {
            return Err(too_large("pixels in its panorama"));
        }
        let sky_texels: Vec<[f32; 4]> = sky.map_or(vec![[0.0; 4]], |sky| {
            sky.pixels
                .iter()
                .map(|[r, g, b]| [*r, *g, *b, 0.0])
                .collect()
        });
        let sky_picks: Vec<[f32; 4]> = sky.map_or(vec![[1.0; 4]], |sky| {
            sky.pick_table()
                .into_iter()
                .map(|upto| [upto, 0.0, 0.0, 0.0])
                .collect()
        });

        let world = self.hardware.then(|| self.hand_over(&corners));
        let data = |label, texels: &[[f32; 4]]| self.data_texture(label, texels);
        let nodes_view = data("corrode trace nodes", &node_texels);
        let triangles_view = data("corrode trace triangles", &triangle_texels);
        let materials_view = data("corrode trace materials", &materials);
        let emitters_view = data("corrode trace emitters", &emitters);
        let sky_view = data("corrode trace sky", &sky_texels);
        let sky_picks_view = data("corrode trace sky picks", &sky_picks);
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&nodes_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&triangles_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&materials_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&emitters_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&images),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&sky_view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(&sky_picks_view),
            },
        ];
        if let Some(world) = &world {
            entries.push(wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::AccelerationStructure(world),
            });
        }
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode trace scene"),
            layout: &self.scene_layout,
            entries: &entries,
        });

        let environment = scene.environment;
        let light_names = scene
            .nodes
            .iter()
            .filter_map(|node| scene.lights.get(node.light?))
            .take(MAX_LIGHTS)
            .enumerate()
            .map(|(index, light)| light.name.clone().unwrap_or(format!("light {index}")))
            .collect();
        Ok(TraceScene {
            bind_group,
            light_names,
            uniform: TraceUniform {
                light_count: packed.lights.len() as u32,
                sky: color::acescg_from_rec709(environment.sky),
                ground: color::acescg_from_rec709(environment.ground),
                background: color::acescg_from_rec709(environment.background),
                sky_map: sky.map_or([0.0; 4], |sky| {
                    [
                        1.0,
                        sky.turn,
                        sky.strength,
                        f32::from(u8::from(sky.backdrop)),
                    ]
                }),
                sky_size: sky.map_or([1.0, 1.0, 1.0, 0.0], |sky| {
                    [sky.width as f32, sky.height as f32, 1.0, 0.0]
                }),
                node_count: bvh.nodes.len() as u32,
                emitter_count: emitters.len() as u32,
                see_through: u32::from(see_through),
                working_from_rec709: color::shader_matrix(color::rgb_from_rgb(
                    &color::AP1,
                    &color::REC709,
                )),
                lights,
                profiles: packed.profiles,
                ..TraceUniform::zeroed()
            },
            stats: TraceStats {
                triangles: triangles.len(),
                nodes: bvh.nodes.len(),
                emitters: emitters.len(),
                lights_dropped: packed.dropped,
                images_dropped,
            },
        })
    }

    /// Give the graphics device the triangles to trace rays against.
    fn hand_over(&self, corners: &[[Vec3; 3]]) -> wgpu::Tlas {
        let quick = wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE;
        let mut world = self.device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("corrode trace world"),
            max_instances: 1,
            flags: quick,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode trace world"),
            });
        if corners.is_empty() {
            encoder.build_acceleration_structures([], [&world]);
            self.queue.submit([encoder.finish()]);
            return world;
        }
        let points: Vec<[f32; 3]> = corners
            .iter()
            .flat_map(|triangle| triangle.map(|corner| corner.to_array()))
            .collect();
        let vertices = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("corrode trace world"),
                contents: bytemuck::cast_slice(&points),
                usage: wgpu::BufferUsages::BLAS_INPUT,
            });
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: points.len() as u32,
            index_format: None,
            index_count: None,
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        let shape = self.device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("corrode trace world"),
                flags: quick,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        world[0] = Some(wgpu::TlasInstance::from_blas_untransformed(&shape));
        let build = wgpu::BlasBuildEntry {
            blas: &shape,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size: &size,
                vertex_buffer: &vertices,
                first_vertex: 0,
                vertex_stride: 12,
                index_buffer: None,
                first_index: None,
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        };
        encoder.build_acceleration_structures([&build], [&world]);
        self.queue.submit([encoder.finish()]);
        world
    }

    fn target(&self, width: u32, height: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode trace"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TRACE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    fn check_size(&self, width: u32, height: u32) -> Result<(), RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::Empty);
        }
        if width > self.max_size || height > self.max_size {
            return Err(RenderError::TooLarge {
                width,
                height,
                max: self.max_size,
            });
        }
        Ok(())
    }

    /// Start a picture of a given size, with no samples yet.
    pub fn begin(&self, width: u32, height: u32) -> Result<Accumulation, RenderError> {
        self.check_size(width, height)?;
        let textures = [self.target(width, height), self.target(width, height)];
        let views = [
            textures[0].create_view(&Default::default()),
            textures[1].create_view(&Default::default()),
        ];
        let reading = [0, 1].map(|index| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("corrode trace average"),
                layout: &self.reading_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&views[index]),
                }],
            })
        });
        Ok(Accumulation {
            width,
            height,
            textures,
            views,
            reading,
            samples: 0,
        })
    }

    /// One run of the shader over a whole picture.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        scene: &TraceScene,
        view: &View,
        settings: &TraceSettings,
        size: (u32, u32),
        mode: u32,
        sample_index: u32,
        target: &wgpu::TextureView,
        average: &wgpu::BindGroup,
    ) {
        use crate::scene::Projection;

        let aspect = size.0 as f32 / size.1 as f32;
        let (extent, orthographic) = match view.projection {
            Projection::Perspective { yfov, .. } => {
                let half = (yfov * 0.5).tan();
                ([half * aspect, half], 0)
            }
            Projection::Orthographic { ymag, .. } => ([ymag * aspect, ymag], 1),
        };
        let lens = view.lens.filter(|lens| lens.aperture_radius_m > 0.0);
        let uniform = TraceUniform {
            camera_position: view.position.to_array(),
            camera_right: (view.rotation * Vec3::X).to_array(),
            camera_up: (view.rotation * Vec3::Y).to_array(),
            camera_forward: (view.rotation * Vec3::NEG_Z).to_array(),
            seed: settings.seed,
            sample_index,
            max_bounces: settings.max_bounces,
            extent,
            size: [size.0 as f32, size.1 as f32],
            lens_radius: lens.map_or(0.0, |lens| lens.aperture_radius_m),
            focus_distance: lens.map_or(1.0, |lens| lens.focus_distance_m),
            lens_shape: [
                lens.map_or(1.0, |lens| lens.squeeze.max(1.0)),
                0.0,
                0.0,
                0.0,
            ],
            orthographic,
            mode,
            ..scene.uniform
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode trace"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("corrode trace"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &scene.bind_group, &[]);
            pass.set_bind_group(1, average, &[]);
            pass.draw(0..3, 0..1);
        }
        // Each sample is sent separately so that it sees its own copy of
        // the data above.
        self.queue.submit([encoder.finish()]);
    }

    /// Add samples to a picture: `count` more paths of light through
    /// every pixel.
    ///
    /// The scene and the view may differ from one call to the next, which
    /// blurs whatever moved between them, as a shutter held open does.
    pub fn advance(
        &self,
        picture: &mut Accumulation,
        scene: &TraceScene,
        view: &View,
        settings: &TraceSettings,
        count: u32,
    ) {
        for _ in 0..count {
            let into = picture.samples as usize % 2;
            self.run(
                scene,
                view,
                settings,
                (picture.width, picture.height),
                0,
                picture.samples,
                &picture.views[into],
                // The first sample has no average to add to.
                if picture.samples == 0 {
                    &self.nothing
                } else {
                    &picture.reading[1 - into]
                },
            );
            picture.samples += 1;
            // Let the device clear up after each sample rather than keep
            // them all until the end.
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
    }

    /// Wait until every sample asked for so far has been traced.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish(&self) -> Result<(), RenderError> {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| RenderError::Readback(error.to_string()))
    }

    /// The light gathered so far: red, green, blue and 1 for each pixel,
    /// row by row from the top, in linear ACEScg.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(&self, picture: &Accumulation) -> Result<Vec<f32>, RenderError> {
        if picture.samples == 0 {
            return Ok(vec![
                0.0;
                picture.width as usize * picture.height as usize * 4
            ]);
        }
        self.read_texture(picture.texture(), picture.width, picture.height)
    }

    /// What is seen through each pixel: four values a pixel, row by row
    /// from the top, as [`Pass`] describes.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pass(
        &self,
        scene: &TraceScene,
        view: &View,
        pass: Pass,
        width: u32,
        height: u32,
    ) -> Result<Vec<f32>, RenderError> {
        self.check_size(width, height)?;
        let texture = self.target(width, height);
        self.run(
            scene,
            view,
            &TraceSettings::default(),
            (width, height),
            match pass {
                Pass::NormalAndDepth => 1,
                Pass::Albedo => 2,
                Pass::Ids => 3,
            },
            0,
            &texture.create_view(&Default::default()),
            &self.nothing,
        );
        self.read_texture(&texture, width, height)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read_texture(
        &self,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<f32>, RenderError> {
        // Rows in the copy must start on a multiple of 256 bytes.
        let row = width * 16;
        let padded_row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode trace"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode trace"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);

        let readback = |error: &dyn std::fmt::Display| RenderError::Readback(error.to_string());
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| readback(&error))?;
        receiver
            .recv()
            .map_err(|error| readback(&error))?
            .map_err(|error| readback(&error))?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| readback(&error))?;
        let mut values = Vec::with_capacity(width as usize * height as usize * 4);
        for line in mapped.chunks_exact(padded_row as usize) {
            values.extend(
                line[..row as usize]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| f32::from_le_bytes(*bytes)),
            );
        }
        drop(mapped);
        buffer.unmap();
        Ok(values)
    }
}
