//! The preview renderer: a rasteriser for fast, physically based stills and
//! interactive viewing.
//!
//! A frame is drawn in three stages: the scene from the shadow-casting
//! light, the scene from the camera into a high-dynamic-range target, and a
//! final pass that applies exposure and the view transform for the display.
//! Lighting is worked out in ACEScg.
//!
//! Depth of field is made the way a real lens makes it: the scene is drawn
//! many times from points spread across the lens opening and the results
//! are averaged.

mod textures;

use std::collections::HashMap;
use std::fmt;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::camera::ExposureSettings;
use crate::color::{self, Display};
#[cfg(not(target_arch = "wasm32"))]
use crate::frame::Frame;
use crate::gpu::Gpu;
use crate::grade::{Encoding, Lut};
use crate::scene::{
    AlphaMode, Bounds, Environment, LightKind, Material, Scene, Vertex, View, Wrap,
    rotation_looking_along,
};

/// The most lights the renderer will use from one scene.
pub const MAX_LIGHTS: usize = 16;

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Lens samples are averaged at full precision. Half precision loses a
/// little with every sample, which adds up to a visibly darker picture.
const ACCUMULATION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const SHADOW_SIZE: u32 = 2048;
/// The format a renderer must be made with to render pictures to memory.
/// The output pass encodes for the display itself, so the format is plain.
pub const PICTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Each object's data starts on a multiple of this, which every backend
/// accepts as an offset.
const OBJECT_STRIDE: u64 = 256;

/// How scene light is turned into a picture for a display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneMapping {
    /// The ACES 1.3 output transform for a 100 nit display in a dim room:
    /// the filmic look used across film and television.
    #[default]
    Aces,
    /// The Khronos PBR Neutral curve: colours stay true to their materials
    /// and highlights roll off to white.
    Neutral,
    /// No curve. Anything brighter than white is clipped.
    None,
}

/// How scene light relates to picture brightness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Exposure {
    /// Scene values are used as they are: a surface sending out 1.0 is at
    /// the top of the display's range before tone mapping. This suits scenes
    /// whose lights are not in real units.
    #[default]
    Relative,
    /// Lights are in lux and candela, and the camera settings decide how
    /// bright the picture is, as on a real camera.
    Physical(ExposureSettings),
}

impl Exposure {
    /// What scene light is multiplied by before tone mapping.
    pub fn multiplier(self) -> f64 {
        match self {
            Self::Relative => 1.0,
            Self::Physical(settings) => settings.multiplier(),
        }
    }
}

/// Choices that affect how a frame looks but not what is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSettings {
    pub exposure: Exposure,
    /// Brightness adjustment in stops on top of `exposure`. Each stop
    /// doubles the light.
    pub exposure_stops: f32,
    pub tone_mapping: ToneMapping,
    /// The display the picture is encoded for.
    pub display: Display,
    /// Write the picture as a camera's log recording instead, with no
    /// tone curve, for a show LUT or a grade to finish.
    pub encoding: Encoding,
    /// Whether the brightest directional light casts shadows.
    pub shadows: bool,
    /// How many points across the lens opening to render from when the view
    /// has depth of field. More gives smoother blur and takes longer.
    pub lens_samples: u32,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            exposure: Exposure::Relative,
            exposure_stops: 0.0,
            tone_mapping: ToneMapping::Aces,
            display: Display::Srgb,
            encoding: Encoding::Display,
            shadows: true,
            lens_samples: 64,
        }
    }
}

/// Why a frame could not be rendered to memory.
#[derive(Debug)]
pub enum RenderError {
    /// The picture is larger than this graphics device can render.
    TooLarge { width: u32, height: u32, max: u32 },
    /// The picture has no area.
    Empty,
    /// The renderer was made for a window, not for pictures in memory.
    WrongOutputFormat(wgpu::TextureFormat),
    /// The finished picture could not be read back from the device.
    Readback(String),
    /// The scene has more in it than the reference renderer can hold on
    /// this graphics device.
    SceneTooLarge { what: &'static str },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { width, height, max } => write!(
                f,
                "{width}x{height} is too large; this device can render at most {max} pixels on a side"
            ),
            Self::Empty => write!(f, "width and height must both be at least 1"),
            Self::WrongOutputFormat(format) => write!(
                f,
                "this renderer outputs {format:?}, but pictures need {PICTURE_FORMAT:?}"
            ),
            Self::SceneTooLarge { what } => write!(
                f,
                "the scene has too many {what} for the reference renderer on this device"
            ),
            Self::Readback(reason) => {
                write!(
                    f,
                    "could not read the picture back from the device: {reason}"
                )
            }
        }
    }
}

impl std::error::Error for RenderError {}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LightUniform {
    pub(crate) position: [f32; 3],
    pub(crate) kind: u32,
    pub(crate) direction: [f32; 3],
    pub(crate) range: f32,
    pub(crate) color: [f32; 3],
    /// Which measured profile shapes the light, counting from 1, or 0.
    pub(crate) profile: f32,
    pub(crate) cone: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    clip_from_world: [[f32; 4]; 4],
    shadow_from_world: [[f32; 4]; 4],
    working_from_rec709: [[f32; 4]; 3],
    camera_position: [f32; 3],
    light_count: u32,
    sky: [f32; 3],
    shadow_light: i32,
    ground: [f32; 3],
    shadow_texel: f32,
    shadow_offset: f32,
    sky_map: f32,
    sky_turn: f32,
    pad: f32,
    harmonics: [[f32; 4]; 9],
    profiles: [[f32; 4]; PROFILE_ROWS],
    lights: [LightUniform; MAX_LIGHTS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    base_color: [f32; 4],
    emissive: [f32; 3],
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    occlusion_strength: f32,
    alpha_cutoff: f32,
    has_normal_map: u32,
    pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjectUniform {
    world_from_model: [[f32; 4]; 4],
    normal_from_model: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OutputUniform {
    exposure: f32,
    tone_mapping: u32,
    transfer: u32,
    target_encodes_srgb: u32,
    display_from_working: [[f32; 4]; 3],
    ap0_from_ap1: [[f32; 4]; 3],
    ap1_from_ap0: [[f32; 4]; 3],
    rrt_saturation: [[f32; 4]; 3],
    xyz_from_ap1: [[f32; 4]; 3],
    display_from_dimmed_xyz: [[f32; 4]; 3],
    camera_from_working: [[f32; 4]; 3],
    lut_min: [f32; 3],
    encoding: u32,
    lut_scale: [f32; 3],
    lut_size: f32,
}

/// Which variant of the surface pipeline a draw needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PipelineKey {
    blend: bool,
    double_sided: bool,
    /// The object is mirrored, which turns its triangles the other way round.
    mirrored: bool,
}

impl PipelineKey {
    fn index(self) -> usize {
        usize::from(self.blend)
            | usize::from(self.double_sided) << 1
            | usize::from(self.mirrored) << 2
    }

    fn from_index(index: usize) -> Self {
        Self {
            blend: index & 1 != 0,
            double_sided: index & 2 != 0,
            mirrored: index & 4 != 0,
        }
    }
}

struct Draw {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    material: usize,
    object_offset: u32,
    pipeline: PipelineKey,
    /// The scene node this draws.
    node: usize,
    /// The box around it in its own space.
    size: Bounds,
    /// The middle of that in the world. See-through things are put in order
    /// by it.
    center: Vec3,
}

/// The middle and radius of a ball around everything drawn, which shadows
/// are fitted to. It goes by the corners of each thing's own box, so that it
/// need not look at every vertex whenever something moves.
fn extent(draws: &[Draw], world: &[Mat4]) -> (Vec3, f32) {
    let corners = || {
        draws.iter().flat_map(|draw| {
            let matrix = world[draw.node];
            let corners = draw.size.corners().into_iter();
            corners.map(move |corner| matrix.transform_point3(corner))
        })
    };
    if draws.is_empty() {
        return (Vec3::ZERO, 1.0);
    }
    let bounds = Bounds {
        min: corners().fold(Vec3::INFINITY, Vec3::min),
        max: corners().fold(Vec3::NEG_INFINITY, Vec3::max),
    };
    (bounds.center(), bounds.radius().max(1e-3))
}

/// A scene copied to the graphics device, ready to render any number of
/// times.
pub struct SceneGpu {
    draws: Vec<Draw>,
    materials: Vec<wgpu::BindGroup>,
    objects: wgpu::BindGroup,
    object_buffer: wgpu::Buffer,
    /// The scene nodes that have an entry in `object_buffer`, in order.
    placed: Vec<usize>,
    lights: Vec<LightUniform>,
    profiles: [[f32; 4]; PROFILE_ROWS],
    /// Index into `lights` of the light that casts shadows, with the way it
    /// travels.
    shadow_light: Option<(usize, Vec3)>,
    center: Vec3,
    radius: f32,
    environment: Environment,
    /// The panorama that lights the scene, if there is one.
    sky: Option<SkyGpu>,
    /// Lights left out because the scene has more than [`MAX_LIGHTS`].
    pub lights_dropped: usize,
    /// How many nodes the scene had.
    nodes: usize,
}

/// Where each placed node is, laid out as the shaders read it.
fn object_data(placed: &[usize], world: &[Mat4]) -> Vec<u8> {
    let stride = OBJECT_STRIDE as usize;
    let mut data = vec![0; placed.len().max(1) * stride];
    for (&node, entry) in placed.iter().zip(data.chunks_exact_mut(stride)) {
        let uniform = ObjectUniform {
            world_from_model: world[node].to_cols_array_2d(),
            normal_from_model: world[node].inverse().transpose().to_cols_array_2d(),
        };
        entry[..size_of::<ObjectUniform>()].copy_from_slice(bytemuck::bytes_of(&uniform));
    }
    data
}

/// A panorama as the preview renderer holds it.
struct SkyGpu {
    harmonics: [[f32; 4]; 9],
    turn: f32,
    strength: f32,
    /// Draws it behind everything, when the camera is to see it.
    backdrop: Option<wgpu::BindGroup>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniform {
    right: [f32; 3],
    orthographic: f32,
    up: [f32; 3],
    turn: f32,
    forward: [f32; 3],
    strength: f32,
    extent: [f32; 2],
    pad: [f32; 2],
}

/// Targets that depend on the size of the picture.
struct Targets {
    width: u32,
    height: u32,
    /// Multisampled colour, when multisampling is on.
    color: Option<wgpu::TextureView>,
    /// Single-sample colour that the output pass reads.
    resolved: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Shows the single sample of a picture with no depth of field.
    output_single: wgpu::BindGroup,
    /// Made the first time a picture with depth of field is drawn.
    averaging: Option<Averaging>,
}

/// What is needed to average lens samples for depth of field.
struct Averaging {
    /// Running averages of the lens samples. Each sample reads the average
    /// so far from one and writes the new average to the other.
    accumulated: [wgpu::TextureView; 2],
    /// Folds one lens sample into the running average: entry `n` reads
    /// average `1 - n`, to be written to average `n`.
    accumulate_bind_groups: [wgpu::BindGroup; 2],
    /// Shows one of the running averages.
    output_accumulated: [wgpu::BindGroup; 2],
}

/// The preview renderer.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output_format: wgpu::TextureFormat,
    sample_count: u32,
    max_size: u32,
    anisotropy: u16,

    frame_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    shadow_buffer: wgpu::Buffer,
    shadow_bind_group: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    output_buffer: wgpu::Buffer,
    accumulate_buffer: wgpu::Buffer,

    material_layout: wgpu::BindGroupLayout,
    object_layout: wgpu::BindGroupLayout,
    output_layout: wgpu::BindGroupLayout,
    accumulate_layout: wgpu::BindGroupLayout,

    surface_pipelines: Vec<wgpu::RenderPipeline>,
    shadow_pipeline: wgpu::RenderPipeline,
    accumulate_pipeline: wgpu::RenderPipeline,
    output_pipeline: wgpu::RenderPipeline,

    white: wgpu::TextureView,
    flat_normal: wgpu::TextureView,

    sky_layout: wgpu::BindGroupLayout,
    sky_buffer: wgpu::Buffer,
    sky_pipeline: wgpu::RenderPipeline,
    lut_layout: wgpu::BindGroupLayout,
    lut_bind_group: wgpu::BindGroup,
    /// The show LUT in use: its size and the input range it covers.
    lut: Option<(u32, [f32; 3], [f32; 3])>,

    targets: Option<Targets>,
}

/// A scene's lights, placed in the world and ready for a shader.
pub(crate) struct PackedLights {
    pub(crate) lights: Vec<LightUniform>,
    /// Lights left out because there were more than [`MAX_LIGHTS`].
    pub(crate) dropped: usize,
    /// The light that casts shadows in the preview renderer, and the way
    /// it shines.
    pub(crate) shadow_light: Option<(usize, Vec3)>,
    /// The lights' measured profiles, one after another.
    pub(crate) profiles: [[f32; 4]; PROFILE_ROWS],
}

/// How many different measured profiles one scene's lights may have. A
/// light whose profile is one too many shines as it would without it.
pub const MAX_PROFILES: usize = 4;
pub(crate) const PROFILE_ROWS: usize = MAX_PROFILES * crate::ies::PROFILE_SAMPLES / 4;

pub(crate) fn pack_lights(scene: &Scene, world: &[Mat4]) -> PackedLights {
    let mut lights = Vec::new();
    let mut dropped = 0;
    let mut shadow_light: Option<(usize, Vec3, f32)> = None;
    let mut profiles: Vec<crate::ies::Profile> = Vec::new();
    for (node, matrix) in scene.nodes.iter().zip(world) {
        let Some(light) = node.light.and_then(|index| scene.lights.get(index)) else {
            continue;
        };
        if lights.len() == MAX_LIGHTS {
            dropped += 1;
            continue;
        }
        let direction = matrix
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z);
        let color = Vec3::from(color::acescg_from_rec709(light.color)) * light.intensity;
        let (kind, range, cone) = match light.kind {
            LightKind::Directional => {
                // The brightest directional light casts the shadows.
                let brightness = color.max_element();
                if shadow_light.is_none_or(|(_, _, best)| brightness > best) {
                    shadow_light = Some((lights.len(), direction, brightness));
                }
                (0, None, [0.0; 4])
            }
            LightKind::Point { range } => (1, range, [0.0; 4]),
            LightKind::Spot {
                range,
                inner_cone,
                outer_cone,
            } => {
                let scale = 1.0 / (inner_cone.cos() - outer_cone.cos()).max(1e-3);
                (2, range, [scale, -outer_cone.cos() * scale, 0.0, 0.0])
            }
        };
        // A measured light is a point light shaped by its profile.
        let (mut kind, mut cone, mut profile_slot) = (kind, cone, 0.0);
        if let Some(profile) = light.profile.filter(|_| kind != 0) {
            let slot = profiles
                .iter()
                .position(|known| *known == profile)
                .or_else(|| {
                    (profiles.len() < MAX_PROFILES).then(|| {
                        profiles.push(profile);
                        profiles.len() - 1
                    })
                });
            if let Some(slot) = slot {
                kind = 1;
                let steps = (crate::ies::PROFILE_SAMPLES - 1) as f32;
                cone = [0.0, 0.0, steps / profile.max_angle.max(1e-3), 0.0];
                profile_slot = (slot + 1) as f32;
            }
        }
        lights.push(LightUniform {
            position: matrix.transform_point3(Vec3::ZERO).to_array(),
            kind,
            direction: direction.to_array(),
            range: range.unwrap_or(0.0),
            color: color.to_array(),
            profile: profile_slot,
            cone,
        });
    }
    let mut table = [[0.0; 4]; PROFILE_ROWS];
    for (slot, profile) in profiles.iter().enumerate() {
        for (index, sample) in profile.samples.iter().enumerate() {
            let place = slot * crate::ies::PROFILE_SAMPLES + index;
            table[place / 4][place % 4] = *sample;
        }
    }
    PackedLights {
        lights,
        dropped,
        profiles: table,
        shadow_light: shadow_light.map(|(index, direction, _)| (index, direction)),
    }
}

fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    size: u64,
    dynamic: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: wgpu::BufferSize::new(size),
        },
        count: None,
    }
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// A show LUT as a 3D texture with its sampler.
fn lut_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    size: u32,
    data: &[[f32; 3]],
) -> wgpu::BindGroup {
    let extent = wgpu::Extent3d {
        width: size,
        height: size,
        depth_or_array_layers: size,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("corrode show lut"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let halves: Vec<u16> = data
        .iter()
        .flat_map(|[r, g, b]| [*r, *g, *b, 1.0].map(crate::exr::half_from_f32))
        .collect();
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&halves),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size * 8),
            rows_per_image: Some(size),
        },
        extent,
    );
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("corrode show lut"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("corrode show lut"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}

fn texture_binding<'a>(
    binding: u32,
    view: &'a Option<wgpu::TextureView>,
    fallback: &'a wgpu::TextureView,
) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view.as_ref().unwrap_or(fallback)),
    }
}

/// One of `count` points spread evenly over a disc of radius 1, in a
/// sunflower pattern.
fn lens_point(index: u32, count: u32) -> glam::Vec2 {
    // The golden angle, which never lines points up along spokes.
    const GOLDEN_ANGLE: f32 = 2.399_963_2;
    let radius = ((index as f32 + 0.5) / count as f32).sqrt();
    let angle = index as f32 * GOLDEN_ANGLE;
    glam::Vec2::new(angle.cos(), angle.sin()) * radius
}

impl Renderer {
    /// Make a renderer whose finished frames have the given format.
    ///
    /// Use the surface's format when drawing to a window, and
    /// [`PICTURE_FORMAT`] for [`Renderer::render_frame`].
    pub fn new(gpu: &Gpu, output_format: wgpu::TextureFormat) -> Self {
        let device = gpu.device.clone();
        let queue = gpu.queue.clone();

        // Use 4x multisampling where the device can both draw and resolve
        // the formats involved.
        let supports = |format: wgpu::TextureFormat, resolve: bool| {
            let flags = gpu.adapter.get_texture_format_features(format).flags;
            flags.sample_count_supported(4)
                && (!resolve
                    || flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE))
        };
        let sample_count = if supports(HDR_FORMAT, true) && supports(DEPTH_FORMAT, false) {
            4
        } else {
            1
        };
        let anisotropy = if gpu
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING)
        {
            8
        } else {
            1
        };

        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode frame"),
            entries: &[
                uniform_entry(0, both, size_of::<FrameUniform>() as u64, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode material"),
            entries: &[
                uniform_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    size_of::<MaterialUniform>() as u64,
                    false,
                ),
                texture_entry(1, true),
                texture_entry(2, true),
                texture_entry(3, true),
                texture_entry(4, true),
                texture_entry(5, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let object_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode object"),
            entries: &[uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX,
                size_of::<ObjectUniform>() as u64,
                true,
            )],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode shadow"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX, 64, false)],
        });
        let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode output"),
            entries: &[
                uniform_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    size_of::<OutputUniform>() as u64,
                    false,
                ),
                texture_entry(1, false),
            ],
        });

        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode frame"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode shadow"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode output"),
            size: size_of::<OutputUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let shadow_view = shadow_texture.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("corrode shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode frame"),
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode shadow"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_buffer.as_entire_binding(),
            }],
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32x2,
                3 => Float32x4,
            ],
        };

        // Surface pipelines, one for each combination of blending, culling
        // and winding.
        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let surface_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("corrode surface"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&material_layout),
                Some(&object_layout),
            ],
            immediate_size: 0,
        });
        let surface_pipelines = (0..8)
            .map(PipelineKey::from_index)
            .map(|key| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("corrode surface"),
                    layout: Some(&surface_layout),
                    vertex: wgpu::VertexState {
                        module: &scene_shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[Some(vertex_layout.clone())],
                    },
                    primitive: wgpu::PrimitiveState {
                        front_face: if key.mirrored {
                            wgpu::FrontFace::Cw
                        } else {
                            wgpu::FrontFace::Ccw
                        },
                        cull_mode: (!key.double_sided).then_some(wgpu::Face::Back),
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        // See-through surfaces are hidden by nearer things
                        // but do not hide what is behind them.
                        depth_write_enabled: Some(!key.blend),
                        // Depth is reversed: nearer is greater.
                        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: sample_count,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &scene_shader,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: HDR_FORMAT,
                            blend: key.blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .collect();

        // The panorama behind everything.
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode sky"),
            entries: &[
                uniform_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    size_of::<SkyUniform>() as u64,
                    false,
                ),
                texture_entry(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sky_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode sky"),
            size: size_of::<SkyUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode sky"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
        });
        let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("corrode sky"),
            bind_group_layouts: &[Some(&sky_layout)],
            immediate_size: 0,
        });
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode sky"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            // Behind everything: it neither tests nor writes depth.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(HDR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode shadow"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("corrode shadow"),
                bind_group_layouts: &[Some(&shadow_layout), Some(&object_layout)],
                immediate_size: 0,
            });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode shadow"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout.clone())],
            },
            // Draw both sides, so thin and open shapes still cast shadows.
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                // Push depths back a little so surfaces do not shadow
                // themselves.
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        // Averages lens samples: each new sample is mixed into the running
        // average with a weight set per draw.
        let accumulate_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode accumulate"),
            entries: &[
                texture_entry(0, false),
                texture_entry(1, false),
                uniform_entry(2, wgpu::ShaderStages::FRAGMENT, 16, false),
            ],
        });
        let accumulate_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode accumulate"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let accumulate_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode accumulate"),
            source: wgpu::ShaderSource::Wgsl(include_str!("accumulate.wgsl").into()),
        });
        let accumulate_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("corrode accumulate"),
                bind_group_layouts: &[Some(&accumulate_layout)],
                immediate_size: 0,
            });
        let accumulate_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode accumulate"),
            layout: Some(&accumulate_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &accumulate_shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &accumulate_shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(ACCUMULATION_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let lut_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode show lut"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        // Until a show LUT is given, a table that is never looked at.
        let lut_bind_group = lut_group(&device, &queue, &lut_layout, 2, &[[0.0; 3]; 8]);

        let output_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode output"),
            source: wgpu::ShaderSource::Wgsl(include_str!("output.wgsl").into()),
        });
        let output_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("corrode output"),
                bind_group_layouts: &[Some(&output_layout), Some(&lut_layout)],
                immediate_size: 0,
            });
        let output_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode output"),
            layout: Some(&output_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &output_shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &output_shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(output_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let white = textures::solid(&device, &queue, [255; 4]);
        let flat_normal = textures::solid(&device, &queue, [128, 128, 255, 255]);

        Self {
            max_size: device.limits().max_texture_dimension_2d,
            device,
            queue,
            output_format,
            sample_count,
            anisotropy,
            frame_buffer,
            frame_bind_group,
            shadow_buffer,
            shadow_bind_group,
            shadow_view,
            output_buffer,
            accumulate_buffer,
            material_layout,
            object_layout,
            output_layout,
            accumulate_layout,
            surface_pipelines,
            shadow_pipeline,
            accumulate_pipeline,
            output_pipeline,
            white,
            flat_normal,
            sky_layout,
            sky_buffer,
            sky_pipeline,
            lut_layout,
            lut_bind_group,
            lut: None,
            targets: None,
        }
    }

    /// The largest width or height this renderer can produce, in pixels.
    pub fn max_size(&self) -> u32 {
        self.max_size
    }

    /// Samples taken per pixel to smooth edges: 4, or 1 where the device
    /// cannot multisample.
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Copy a scene to the graphics device.
    pub fn upload(&self, scene: &Scene) -> SceneGpu {
        let world = scene.world_matrices();

        // Textures, made on first use. The same image may be needed both as
        // colour and as plain data, so the two are kept apart.
        let mut texture_views: HashMap<(usize, bool), wgpu::TextureView> = HashMap::new();
        let mut samplers: HashMap<(Wrap, Wrap, bool, u16), wgpu::Sampler> = HashMap::new();

        let fallback_material = Material::default();
        let material_count = scene.materials.len();
        let materials = scene
            .materials
            .iter()
            .chain(std::iter::once(&fallback_material))
            .map(|material| {
                let mut view = |texture: Option<usize>, is_color: bool| {
                    let texture = scene.textures.get(texture?)?;
                    let image = scene.images.get(texture.image)?;
                    Some(
                        texture_views
                            .entry((texture.image, is_color))
                            .or_insert_with(|| {
                                textures::upload(
                                    &self.device,
                                    &self.queue,
                                    image,
                                    is_color,
                                    self.max_size,
                                )
                            })
                            .clone(),
                    )
                };
                let base_color = view(material.base_color_texture, true);
                let metallic_roughness = view(material.metallic_roughness_texture, false);
                let normal = view(material.normal_texture, false);
                let occlusion = view(material.occlusion_texture, false);
                let emissive = view(material.emissive_texture, true);

                // One sampler serves all of a material's textures; it follows
                // the first texture the material has.
                let first_texture = material
                    .textures()
                    .find_map(|index| scene.textures.get(index));
                let sampling = first_texture
                    .map_or((Wrap::Repeat, Wrap::Repeat, true), |texture| {
                        (texture.wrap_u, texture.wrap_v, texture.smooth)
                    });
                // Anisotropic filtering only helps real textures. It is left
                // off for plain materials because some software drivers
                // return invalid values from it when texture coordinates do
                // not change across a surface, as on meshes that have none.
                let anisotropy = if first_texture.is_some() && sampling.2 {
                    self.anisotropy
                } else {
                    1
                };
                let sampling = (sampling.0, sampling.1, sampling.2, anisotropy);
                let sampler = samplers.entry(sampling).or_insert_with(|| {
                    let address = |wrap| match wrap {
                        Wrap::Repeat => wgpu::AddressMode::Repeat,
                        Wrap::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
                        Wrap::ClampToEdge => wgpu::AddressMode::ClampToEdge,
                    };
                    let smooth = sampling.2;
                    self.device.create_sampler(&wgpu::SamplerDescriptor {
                        label: Some("corrode material"),
                        address_mode_u: address(sampling.0),
                        address_mode_v: address(sampling.1),
                        mag_filter: if smooth {
                            wgpu::FilterMode::Linear
                        } else {
                            wgpu::FilterMode::Nearest
                        },
                        min_filter: wgpu::FilterMode::Linear,
                        mipmap_filter: wgpu::MipmapFilterMode::Linear,
                        // Anisotropic filtering needs every filter to be
                        // linear, which `smooth` guarantees.
                        anisotropy_clamp: anisotropy,
                        ..Default::default()
                    })
                });

                let uniform = MaterialUniform {
                    base_color: material.base_color,
                    emissive: material.emissive,
                    metallic: material.metallic,
                    roughness: material.roughness,
                    normal_scale: material.normal_scale,
                    occlusion_strength: material.occlusion_strength,
                    alpha_cutoff: match material.alpha_mode {
                        AlphaMode::Mask { cutoff } => cutoff,
                        AlphaMode::Opaque | AlphaMode::Blend => -1.0,
                    },
                    has_normal_map: u32::from(normal.is_some()),
                    pad: [0; 3],
                };
                let buffer = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("corrode material"),
                        contents: bytemuck::bytes_of(&uniform),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let texture = texture_binding;
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("corrode material"),
                    layout: &self.material_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        },
                        texture(1, &base_color, &self.white),
                        texture(2, &metallic_roughness, &self.white),
                        texture(3, &normal, &self.flat_normal),
                        texture(4, &occlusion, &self.white),
                        texture(5, &emissive, &self.white),
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
            })
            .collect();

        // One draw for each primitive of each placed mesh.
        let mut draws = Vec::new();
        let mut placed = Vec::new();
        // A mesh is held once however many places it stands in.
        let mut held: HashMap<(usize, usize), (wgpu::Buffer, wgpu::Buffer, Bounds)> =
            HashMap::new();
        for (node_index, (node, matrix)) in scene.nodes.iter().zip(&world).enumerate() {
            let Some((mesh_index, mesh)) = node
                .mesh
                .and_then(|index| Some((index, scene.meshes.get(index)?)))
            else {
                continue;
            };
            let mut object_offset = None;
            for (part, primitive) in mesh.primitives.iter().enumerate() {
                if primitive.indices.is_empty() || primitive.vertices.is_empty() {
                    continue;
                }
                // Primitives of one mesh share the node's object data.
                let offset = *object_offset.get_or_insert_with(|| {
                    placed.push(node_index);
                    (placed.len() as u32 - 1) * OBJECT_STRIDE as u32
                });

                let material_index = primitive
                    .material
                    .filter(|&index| index < material_count)
                    .unwrap_or(material_count);
                let material = scene
                    .materials
                    .get(material_index)
                    .unwrap_or(&fallback_material);

                let (vertices, indices, size) =
                    held.entry((mesh_index, part)).or_insert_with(|| {
                        let buffer = |label, contents, usage| {
                            self.device
                                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                    label: Some(label),
                                    contents,
                                    usage,
                                })
                        };
                        let points = || primitive.vertices.iter().map(|v| Vec3::from(v.position));
                        let size = Bounds {
                            min: points().fold(Vec3::INFINITY, Vec3::min),
                            max: points().fold(Vec3::NEG_INFINITY, Vec3::max),
                        };
                        (
                            buffer(
                                "corrode vertices",
                                bytemuck::cast_slice(&primitive.vertices),
                                wgpu::BufferUsages::VERTEX,
                            ),
                            buffer(
                                "corrode indices",
                                bytemuck::cast_slice(&primitive.indices),
                                wgpu::BufferUsages::INDEX,
                            ),
                            size,
                        )
                    });
                draws.push(Draw {
                    vertices: vertices.clone(),
                    indices: indices.clone(),
                    index_count: primitive.indices.len() as u32,
                    material: material_index,
                    object_offset: offset,
                    pipeline: PipelineKey {
                        blend: material.alpha_mode == AlphaMode::Blend,
                        double_sided: material.double_sided,
                        mirrored: matrix.determinant() < 0.0,
                    },
                    node: node_index,
                    size: *size,
                    center: matrix.transform_point3(size.center()),
                });
            }
        }
        let object_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("corrode objects"),
                contents: &object_data(&placed, &world),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let objects = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode objects"),
            layout: &self.object_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &object_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<ObjectUniform>() as u64),
                }),
            }],
        });

        let PackedLights {
            lights,
            dropped: lights_dropped,
            shadow_light,
            profiles,
        } = pack_lights(scene, &world);

        let sky = scene.sky_map.as_ref().map(|map| SkyGpu {
            harmonics: map.harmonics().map(|[r, g, b]| [r, g, b, 0.0]),
            turn: map.turn,
            strength: map.strength,
            backdrop: map.backdrop.then(|| self.backdrop(map)),
        });

        let (center, radius) = extent(&draws, &world);
        SceneGpu {
            sky,
            draws,
            materials,
            objects,
            object_buffer,
            placed,
            lights,
            shadow_light,
            center,
            radius,
            environment: scene.environment,
            lights_dropped,
            profiles,
            nodes: scene.nodes.len(),
        }
    }

    /// Bring an uploaded scene up to date after things in it have moved or
    /// its lights or surroundings have changed. Much quicker than uploading
    /// it again, as no shapes or pictures are sent.
    ///
    /// The scene must hold the same nodes, meshes, materials and panorama
    /// as when it was uploaded; changes to those need a new upload. A
    /// different number of nodes is refused, and nothing is changed.
    pub fn update(&self, uploaded: &mut SceneGpu, scene: &Scene) -> bool {
        if scene.nodes.len() != uploaded.nodes {
            return false;
        }
        let world = scene.world_matrices();
        self.queue.write_buffer(
            &uploaded.object_buffer,
            0,
            &object_data(&uploaded.placed, &world),
        );
        for draw in &mut uploaded.draws {
            let matrix = world[draw.node];
            draw.center = matrix.transform_point3(draw.size.center());
            draw.pipeline.mirrored = matrix.determinant() < 0.0;
        }
        let packed = pack_lights(scene, &world);
        uploaded.lights = packed.lights;
        uploaded.lights_dropped = packed.dropped;
        uploaded.shadow_light = packed.shadow_light;
        uploaded.profiles = packed.profiles;
        uploaded.environment = scene.environment;
        if let Some((sky, map)) = uploaded.sky.as_mut().zip(scene.sky_map.as_ref()) {
            sky.turn = map.turn;
            sky.strength = map.strength;
        }
        (uploaded.center, uploaded.radius) = extent(&uploaded.draws, &world);
        true
    }

    /// A panorama as a texture, ready to be drawn behind a scene.
    fn backdrop(&self, map: &crate::sky::SkyMap) -> wgpu::BindGroup {
        let size = wgpu::Extent3d {
            width: map.width,
            height: map.height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode sky"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        // Half floats stop at 65504: a sun brighter than that is clipped
        // in the backdrop, though not in the light it gives.
        let halves: Vec<u16> = map
            .pixels
            .iter()
            .flat_map(|[r, g, b]| {
                [*r, *g, *b, 1.0].map(|value| crate::exr::half_from_f32(value.min(65000.0)))
            })
            .collect();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&halves),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(map.width * 8),
                rows_per_image: None,
            },
            size,
        );
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("corrode sky"),
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode sky"),
            layout: &self.sky_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.sky_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        })
    }

    fn ensure_targets(&mut self, width: u32, height: u32, averaging: bool) {
        if self.targets.as_ref().is_some_and(|targets| {
            targets.width == width
                && targets.height == height
                && (targets.averaging.is_some() || !averaging)
        }) {
            return;
        }
        let texture = |label, format, sample_count, usage| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let color = (self.sample_count > 1)
            .then(|| texture("corrode colour", HDR_FORMAT, self.sample_count, attachment));
        let resolved = texture(
            "corrode resolved colour",
            HDR_FORMAT,
            1,
            attachment | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = texture("corrode depth", DEPTH_FORMAT, self.sample_count, attachment);
        let output_from = |source: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("corrode output"),
                layout: &self.output_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.output_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                ],
            })
        };
        let output_single = output_from(&resolved);
        let averaging = averaging.then(|| {
            let accumulated = [(); 2].map(|()| {
                texture(
                    "corrode accumulated colour",
                    ACCUMULATION_FORMAT,
                    1,
                    attachment | wgpu::TextureUsages::TEXTURE_BINDING,
                )
            });
            let output_accumulated = [output_from(&accumulated[0]), output_from(&accumulated[1])];
            let accumulate_into = |target: usize| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("corrode accumulate"),
                    layout: &self.accumulate_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&resolved),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&accumulated[1 - target]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.accumulate_buffer.as_entire_binding(),
                        },
                    ],
                })
            };
            let accumulate_bind_groups = [accumulate_into(0), accumulate_into(1)];
            Averaging {
                accumulated,
                accumulate_bind_groups,
                output_accumulated,
            }
        });
        self.targets = Some(Targets {
            width,
            height,
            color,
            resolved,
            depth,
            output_single,
            averaging,
        });
    }

    /// Draw the scene into `target`, which must have this renderer's output
    /// format and be `width` by `height` pixels.
    pub fn render(
        &mut self,
        scene: &SceneGpu,
        view: &View,
        settings: &RenderSettings,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        let (width, height) = (width.max(1), height.max(1));
        // Points across the lens opening to render from. A view with no lens
        // is a pinhole: one point, and everything sharp.
        let lens = view
            .lens
            .filter(|lens| lens.aperture_radius_m > 0.0 && lens.focus_distance_m > 0.0);
        let sample_count = match lens {
            Some(_) => settings.lens_samples.max(1),
            None => 1,
        };
        self.ensure_targets(width, height, sample_count > 1);

        let aspect = width as f32 / height as f32;
        let clip_from_camera = view.projection_matrix(aspect);
        let camera_from_world = view.view_matrix();

        // Fit the shadow map around the whole scene, looking along the light.
        let shadow = scene
            .shadow_light
            .filter(|_| settings.shadows && !scene.draws.is_empty());
        let shadow_from_world = shadow.map_or(Mat4::IDENTITY, |(_, direction)| {
            let radius = scene.radius;
            let eye = scene.center - direction * radius;
            let light_from_world =
                Mat4::from_rotation_translation(rotation_looking_along(direction, Vec3::Y), eye)
                    .inverse();
            // Depth runs from 0 at the light to 1 at the far side.
            let depth = radius * 2.0;
            let clip_from_light = Mat4::from_cols(
                Vec4::new(1.0 / radius, 0.0, 0.0, 0.0),
                Vec4::new(0.0, 1.0 / radius, 0.0, 0.0),
                Vec4::new(0.0, 0.0, -1.0 / depth, 0.0),
                Vec4::new(0.0, 0.0, 0.0, 1.0),
            );
            clip_from_light * light_from_world
        });
        self.queue.write_buffer(
            &self.shadow_buffer,
            0,
            bytemuck::bytes_of(&shadow_from_world.to_cols_array_2d()),
        );

        let mut lights = [LightUniform::zeroed(); MAX_LIGHTS];
        lights[..scene.lights.len()].copy_from_slice(&scene.lights);
        let texel = 1.0 / SHADOW_SIZE as f32;
        let environment = &scene.environment;
        let frame = FrameUniform {
            clip_from_world: Mat4::IDENTITY.to_cols_array_2d(),
            shadow_from_world: shadow_from_world.to_cols_array_2d(),
            working_from_rec709: color::shader_matrix(color::rgb_from_rgb(
                &color::AP1,
                &color::REC709,
            )),
            camera_position: view.position.to_array(),
            light_count: scene.lights.len() as u32,
            sky: color::acescg_from_rec709(environment.sky),
            shadow_light: shadow.map_or(-1, |(index, _)| index as i32),
            ground: color::acescg_from_rec709(environment.ground),
            shadow_texel: texel,
            // One and a half texels, in metres.
            shadow_offset: scene.radius * 2.0 * texel * 1.5,
            sky_map: f32::from(u8::from(scene.sky.is_some())),
            sky_turn: scene.sky.as_ref().map_or(0.0, |sky| sky.turn),
            pad: 0.0,
            harmonics: scene
                .sky
                .as_ref()
                .map_or([[0.0; 4]; 9], |sky| sky.harmonics),
            profiles: scene.profiles,
            lights,
        };

        if let Some(sky) = &scene.sky {
            use crate::scene::Projection;
            let (extent, orthographic) = match view.projection {
                Projection::Perspective { yfov, .. } => {
                    let half = (yfov * 0.5).tan();
                    ([half * aspect, half], 0.0)
                }
                Projection::Orthographic { .. } => ([0.0; 2], 1.0),
            };
            let uniform = SkyUniform {
                right: (view.rotation * Vec3::X).to_array(),
                orthographic,
                up: (view.rotation * Vec3::Y).to_array(),
                turn: sky.turn,
                forward: (view.rotation * Vec3::NEG_Z).to_array(),
                strength: sky.strength,
                extent,
                pad: [0.0; 2],
            };
            self.queue
                .write_buffer(&self.sky_buffer, 0, bytemuck::bytes_of(&uniform));
        }

        self.queue.write_buffer(
            &self.output_buffer,
            0,
            bytemuck::bytes_of(&self.output_uniform(settings)),
        );

        // Opaque things first in any order, then see-through things from the
        // farthest to the nearest.
        let mut order: Vec<&Draw> = scene.draws.iter().collect();
        let distance = |draw: &Draw| draw.center.distance_squared(view.position);
        order.sort_by(|a, b| {
            a.pipeline.blend.cmp(&b.pipeline.blend).then_with(|| {
                if a.pipeline.blend {
                    distance(b).total_cmp(&distance(a))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        let [r, g, b] = color::acescg_from_rec709(environment.background).map(f64::from);

        let targets = self.targets.as_ref().expect("targets were just made");
        for sample in 0..sample_count {
            // Where on the lens this sample looks from, in camera space.
            let offset = match lens {
                Some(lens) if sample_count > 1 => {
                    // An anamorphic lens blurs less across than up and down.
                    lens_point(sample, sample_count)
                        * lens.aperture_radius_m
                        * glam::Vec2::new(1.0 / lens.squeeze.max(1.0), 1.0)
                }
                _ => glam::Vec2::ZERO,
            };
            // Moving the eye across the lens while shearing the view keeps
            // the plane of focus still and slides everything else, which is
            // what blurs it.
            let shear = match lens {
                Some(lens) => {
                    let slope = offset / lens.focus_distance_m;
                    Mat4::from_cols(
                        Vec4::X,
                        Vec4::Y,
                        Vec4::new(-slope.x, -slope.y, 1.0, 0.0),
                        Vec4::new(-offset.x, -offset.y, 0.0, 1.0),
                    )
                }
                None => Mat4::IDENTITY,
            };
            let frame = FrameUniform {
                clip_from_world: (clip_from_camera * shear * camera_from_world).to_cols_array_2d(),
                camera_position: (view.position + view.rotation * offset.extend(0.0)).to_array(),
                ..frame
            };
            self.queue
                .write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame));

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("corrode frame"),
                });

            // Shadows do not depend on where the eye is, so draw them once.
            if sample == 0 && shadow.is_some() {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("corrode shadow"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.shadow_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &self.shadow_bind_group, &[]);
                for draw in &scene.draws {
                    pass.set_bind_group(1, &scene.objects, &[draw.object_offset]);
                    pass.set_vertex_buffer(0, draw.vertices.slice(..));
                    pass.set_index_buffer(draw.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..draw.index_count, 0, 0..1);
                }
            }

            {
                let (color_view, resolve_target) = match &targets.color {
                    Some(color) => (color, Some(&targets.resolved)),
                    None => (&targets.resolved, None),
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("corrode scene"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        depth_slice: None,
                        resolve_target,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth,
                        depth_ops: Some(wgpu::Operations {
                            // Reversed depth: 0 is infinitely far away.
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some(backdrop) = scene.sky.as_ref().and_then(|sky| sky.backdrop.as_ref()) {
                    pass.set_pipeline(&self.sky_pipeline);
                    pass.set_bind_group(0, backdrop, &[]);
                    pass.draw(0..3, 0..1);
                }
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                for draw in &order {
                    pass.set_pipeline(&self.surface_pipelines[draw.pipeline.index()]);
                    pass.set_bind_group(1, &scene.materials[draw.material], &[]);
                    pass.set_bind_group(2, &scene.objects, &[draw.object_offset]);
                    pass.set_vertex_buffer(0, draw.vertices.slice(..));
                    pass.set_index_buffer(draw.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..draw.index_count, 0, 0..1);
                }
            }

            // Which of the two running averages this sample writes.
            let slot = (sample % 2) as usize;
            if let Some(averaging) = targets.averaging.as_ref().filter(|_| sample_count > 1) {
                // Fold this sample into the running average. Giving sample
                // number n a weight of 1/n keeps the average exact so far
                // and its values within range.
                let weight = 1.0 / (sample + 1) as f32;
                self.queue.write_buffer(
                    &self.accumulate_buffer,
                    0,
                    bytemuck::bytes_of(&[weight, 0.0, 0.0, 0.0]),
                );
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("corrode accumulate"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &averaging.accumulated[slot],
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
                pass.set_pipeline(&self.accumulate_pipeline);
                pass.set_bind_group(0, &averaging.accumulate_bind_groups[slot], &[]);
                pass.draw(0..3, 0..1);
            }

            if sample + 1 == sample_count {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("corrode output"),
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
                pass.set_pipeline(&self.output_pipeline);
                pass.set_bind_group(1, &self.lut_bind_group, &[]);
                let source = match &targets.averaging {
                    Some(averaging) if sample_count > 1 => &averaging.output_accumulated[slot],
                    _ => &targets.output_single,
                };
                pass.set_bind_group(0, source, &[]);
                pass.draw(0..3, 0..1);
            }

            // Each sample is sent separately so that it sees its own copy of
            // the frame data.
            self.queue.submit([encoder.finish()]);
        }
    }

    fn output_uniform(&self, settings: &RenderSettings) -> OutputUniform {
        use color::{AP0, AP1, REC709};

        let luminance = color::acescg_luminance_weights();
        let xyz_from_ap1 = color::xyz_from_rgb(&AP1);
        // Both displays use the Rec.709 primaries and white point.
        let display = REC709;
        let display_from_xyz = color::xyz_from_rgb(&display).inverse()
            * color::white_adaptation(AP1.white, display.white);

        let lut = self.lut;
        OutputUniform {
            exposure: (settings.exposure.multiplier() * f64::from(settings.exposure_stops).exp2())
                as f32,
            tone_mapping: match settings.tone_mapping {
                ToneMapping::None => 0,
                ToneMapping::Neutral => 1,
                ToneMapping::Aces => 2,
            },
            transfer: match settings.display {
                Display::Srgb => 0,
                Display::Rec709 => 1,
            },
            // A target with an sRGB format applies that curve on writing.
            target_encodes_srgb: u32::from(
                self.output_format.remove_srgb_suffix() != self.output_format,
            ),
            display_from_working: color::shader_matrix(color::rgb_from_rgb(&display, &AP1)),
            ap0_from_ap1: color::shader_matrix(color::rgb_from_rgb(&AP0, &AP1)),
            ap1_from_ap0: color::shader_matrix(color::rgb_from_rgb(&AP1, &AP0)),
            rrt_saturation: color::shader_matrix(color::saturation(0.96, luminance)),
            xyz_from_ap1: color::shader_matrix(xyz_from_ap1),
            display_from_dimmed_xyz: color::shader_matrix(
                display_from_xyz
                    * xyz_from_ap1
                    * color::saturation(0.93, luminance)
                    * xyz_from_ap1.inverse(),
            ),
            camera_from_working: color::shader_matrix(
                settings
                    .encoding
                    .gamut()
                    .map_or(glam::DMat3::IDENTITY, |gamut| {
                        color::rgb_from_rgb(&gamut, &AP1)
                    }),
            ),
            encoding: settings.encoding.code(),
            lut_min: lut.map_or([0.0; 3], |(_, low, _)| low),
            lut_scale: lut.map_or([1.0; 3], |(_, low, high)| {
                [0, 1, 2].map(|channel| 1.0 / (high[channel] - low[channel]))
            }),
            lut_size: lut.map_or(0.0, |(size, ..)| size as f32),
        }
    }

    /// Put every picture through a show LUT, after its encoding, or stop
    /// doing so. It stays until changed.
    pub fn set_lut(&mut self, lut: Option<&Lut>) {
        self.lut = lut.map(|lut| (lut.size, lut.domain_min, lut.domain_max));
        if let Some(lut) = lut {
            self.lut_bind_group = lut_group(
                &self.device,
                &self.queue,
                &self.lut_layout,
                lut.size,
                &lut.data,
            );
        }
    }

    /// Render the scene to a picture in memory.
    ///
    /// The renderer must have been made with [`PICTURE_FORMAT`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_frame(
        &mut self,
        scene: &SceneGpu,
        view: &View,
        settings: &RenderSettings,
        width: u32,
        height: u32,
    ) -> Result<Frame, RenderError> {
        const FORMAT: wgpu::TextureFormat = PICTURE_FORMAT;
        if self.output_format != FORMAT {
            return Err(RenderError::WrongOutputFormat(self.output_format));
        }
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

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.render(
            scene,
            view,
            settings,
            &texture.create_view(&Default::default()),
            width,
            height,
        );

        self.read_back(&texture, width, height, settings.display)
    }

    /// Turn scene light held in a texture into a picture for a display:
    /// exposure, tone mapping and encoding, as for the preview renderer.
    ///
    /// `source` holds linear ACEScg, as [`crate::trace::Tracer`] makes.
    pub fn develop(
        &self,
        source: &wgpu::TextureView,
        settings: &RenderSettings,
        target: &wgpu::TextureView,
    ) {
        self.queue.write_buffer(
            &self.output_buffer,
            0,
            bytemuck::bytes_of(&self.output_uniform(settings)),
        );
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("corrode develop"),
            layout: &self.output_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.output_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode develop"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("corrode develop"),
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
            pass.set_pipeline(&self.output_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(1, &self.lut_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    /// As [`Renderer::develop`], to a picture in memory.
    ///
    /// The renderer must have been made with [`PICTURE_FORMAT`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn develop_frame(
        &self,
        source: &wgpu::TextureView,
        settings: &RenderSettings,
        width: u32,
        height: u32,
    ) -> Result<Frame, RenderError> {
        if self.output_format != PICTURE_FORMAT {
            return Err(RenderError::WrongOutputFormat(self.output_format));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode picture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PICTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.develop(source, settings, &texture.create_view(&Default::default()));
        self.read_back(&texture, width, height, settings.display)
    }

    /// Copy a texture of [`PICTURE_FORMAT`] out of the graphics device.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_back(
        &self,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        display: Display,
    ) -> Result<Frame, RenderError> {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // Rows in the copy must start on a multiple of 256 bytes.
        let row = width * 4;
        let padded_row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode picture"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode picture"),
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
            size,
        );
        self.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::Readback(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| RenderError::Readback(error.to_string()))?
            .map_err(|error| RenderError::Readback(error.to_string()))?;

        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| RenderError::Readback(error.to_string()))?;
        let mut rgba = Vec::with_capacity(row as usize * height as usize);
        for line in mapped.chunks_exact(padded_row as usize) {
            rgba.extend_from_slice(&line[..row as usize]);
        }
        drop(mapped);
        buffer.unmap();

        Ok(Frame {
            width,
            height,
            rgba,
            display,
        })
    }
}
