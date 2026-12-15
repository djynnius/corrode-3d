//! Draws what the player shows: the picture, the reference over it and
//! the bars, into a window or any other texture.

use corrode_core::frame::Frame;
use corrode_core::gpu::Gpu;
use corrode_core::render::{PICTURE_FORMAT, Renderer, SceneGpu};
use corrode_core::scene::View;
use corrode_core::trace::{Accumulation, TraceScene, TraceSettings, Tracer};
use corrode_core::wgpu;
use corrode_film::compare::{Fit, fitted};

use crate::hud::{self, Layout, Rect};
use crate::player::{Look, Player, Readout};

/// Samples after which the reference renderer's picture is left as it is.
const REFERENCE_SAMPLES: u32 = 2048;

/// A texture of display-encoded colour that can be drawn to, written to
/// and read from.
struct Sheet {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

impl Sheet {
    fn new(device: &wgpu::Device, (width, height): (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("corrode view"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PICTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Self {
            texture,
            view,
            size: (width, height),
        }
    }

    fn write(&self, queue: &wgpu::Queue, picture: &Frame) {
        debug_assert_eq!((picture.width, picture.height), self.size);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &picture.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(picture.width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: picture.width,
                height: picture.height,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// The reference renderer and the picture it is building up.
struct Reference {
    tracer: Tracer,
    /// The scene as the tracer holds it, and the version it was made from.
    scene: Option<(u64, TraceScene)>,
    picture: Option<Accumulation>,
    /// What the picture so far is of.
    of: Option<(u64, View)>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Compose {
    picture: [f32; 4],
    reference: f32,
    bars: f32,
    decode: f32,
    unused: f32,
}

pub struct Screen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    /// The scene as the preview renderer holds it, and its version.
    /// Also which shapes it holds: see [`Player::shapes`].
    uploaded: Option<(u64, (usize, u64), SceneGpu)>,
    reference: Option<Reference>,
    /// Stop adding samples to the reference renderer's picture here.
    pub samples: u32,

    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    decode: bool,
    picture: Sheet,
    /// The card in the picture, if it is one, by its key and size.
    card: Option<(u64, (u32, u32))>,
    overlay: Sheet,
    overlaid: Option<(u64, (u32, u32))>,
    bars: Sheet,
    drawn: Option<(Layout, Readout)>,
    /// Remade whenever one of the three textures is.
    bind_group: Option<wgpu::BindGroup>,
}

impl Screen {
    /// A screen that draws to textures of `format`.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let device = gpu.device.clone();
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("corrode view"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                texture(2),
                texture(3),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("corrode view"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compose.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("corrode view"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("corrode view"),
            layout: Some(&pipeline_layout),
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
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("corrode view"),
            size: size_of::<Compose>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            queue: gpu.queue.clone(),
            renderer: Renderer::new(gpu, PICTURE_FORMAT),
            uploaded: None,
            reference: None,
            samples: REFERENCE_SAMPLES,
            pipeline,
            layout,
            uniform,
            decode: format.remove_srgb_suffix() != format,
            picture: Sheet::new(&device, (1, 1)),
            card: None,
            overlay: Sheet::new(&device, (1, 1)),
            overlaid: None,
            bars: Sheet::new(&device, (1, 1)),
            drawn: None,
            bind_group: None,
            device,
        }
    }

    /// Samples in the reference renderer's picture so far.
    pub fn samples_so_far(&self) -> u32 {
        self.reference
            .as_ref()
            .and_then(|reference| reference.picture.as_ref())
            .map_or(0, Accumulation::samples)
    }

    /// Draw the player's present frame into `target`, which is `width` by
    /// `height`. Returns whether the picture is still being built up and
    /// wants drawing again.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        player: &mut Player,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> bool {
        let layout = Layout::new(
            width,
            height,
            player.aspect(),
            player.total() > 1,
            player.hud,
        );
        let place = layout.picture;
        let size = (place.width, place.height);
        if self.picture.size != size {
            self.picture = Sheet::new(&self.device, size);
            self.card = None;
            self.bind_group = None;
        }

        if let Some(lut) = player.take_show_lut() {
            self.renderer.set_lut(Some(&lut));
        }
        let mut again = false;
        match player.look(place.width as f32 / place.height as f32) {
            Look::Render { view, settings } => {
                self.card = None;
                let version = player.version();
                // The reference renderer is for a frame that is held: while
                // playing there is no time to build a picture up.
                let traced = player.reference_renderer
                    && !player.is_playing()
                    && self.trace(gpu, player, version, &view, size);
                if traced {
                    let reference = self.reference.as_mut().expect("just used");
                    let (_, scene) = reference.scene.as_ref().expect("just uploaded");
                    let picture = reference.picture.as_mut().expect("just begun");
                    if picture.samples() < self.samples {
                        reference.tracer.advance(
                            picture,
                            scene,
                            &view,
                            &TraceSettings::default(),
                            1,
                        );
                    }
                    again = picture.samples() < self.samples;
                    self.renderer
                        .develop(picture.average(), &settings, &self.picture.view);
                } else if let Some(scene) = player.scene_now() {
                    let shapes = player.shapes();
                    let is_ready = match &mut self.uploaded {
                        Some((of, _, _)) if *of == version => true,
                        Some((of, held, uploaded)) if *held == shapes => {
                            *of = version;
                            self.renderer.update(uploaded, scene)
                        }
                        _ => false,
                    };
                    if !is_ready {
                        self.uploaded = Some((version, shapes, self.renderer.upload(scene)));
                    }
                    let (_, _, uploaded) = self.uploaded.as_ref().expect("just uploaded");
                    // The preview keeps everything sharp, which is quicker
                    // and easier to judge framing by.
                    let view = View { lens: None, ..view };
                    self.renderer.render(
                        uploaded,
                        &view,
                        &settings,
                        &self.picture.view,
                        size.0,
                        size.1,
                    );
                }
            }
            Look::Card { picture, key } => {
                if self.card != Some((key, size)) {
                    let card = match &picture {
                        Some(picture) => fitted(picture, size.0, size.1, Fit::Contain),
                        None => Frame::filled(size.0, size.1, [40, 40, 44]),
                    };
                    self.picture.write(&self.queue, &card);
                    self.card = Some((key, size));
                }
            }
        }

        // The reference laid over the picture.
        let mut strength = 0.0;
        if let Some((key, reference, opacity)) = player.overlay() {
            if self.overlaid != Some((key, size)) {
                if self.overlay.size != size {
                    self.overlay = Sheet::new(&self.device, size);
                    self.bind_group = None;
                }
                self.overlay.write(
                    &self.queue,
                    &fitted(&reference, size.0, size.1, Fit::Contain),
                );
                self.overlaid = Some((key, size));
            }
            strength = opacity;
        }

        // The bars, drawn again only when something on them changes.
        let bars = layout.top.is_some();
        if bars {
            let readout = player.readout();
            let same = self
                .drawn
                .as_ref()
                .is_some_and(|(was, said)| *was == layout && *said == readout);
            if !same {
                if self.bars.size != (width, height) {
                    self.bars = Sheet::new(&self.device, (width, height));
                    self.bind_group = None;
                }
                self.bars
                    .write(&self.queue, &hud::draw(&layout, &readout, player.blocks()));
                self.drawn = Some((layout, readout));
            }
        }

        self.compose(target, place, strength, bars);
        again
    }

    /// Make the reference renderer ready for this scene and view. False
    /// if it cannot show them, in which case the preview does.
    fn trace(
        &mut self,
        gpu: &Gpu,
        player: &mut Player,
        version: u64,
        view: &View,
        size: (u32, u32),
    ) -> bool {
        if self.reference.is_none() {
            if !Tracer::supported(gpu) {
                log::warn!("this graphics device cannot run the reference renderer");
                player.reference_renderer = false;
                return false;
            }
            self.reference = Some(Reference {
                tracer: Tracer::new(gpu),
                scene: None,
                picture: None,
                of: None,
            });
        }
        let reference = self.reference.as_mut().expect("just made");
        if reference
            .scene
            .as_ref()
            .is_none_or(|(of, _)| *of != version)
        {
            let Some(scene) = player.scene_now() else {
                return false;
            };
            match reference.tracer.upload(scene) {
                Ok(scene) => reference.scene = Some((version, scene)),
                Err(error) => {
                    log::warn!("the reference renderer cannot show this scene: {error}");
                    player.reference_renderer = false;
                    return false;
                }
            }
        }
        if reference
            .picture
            .as_ref()
            .is_none_or(|picture| picture.size() != size)
        {
            match reference.tracer.begin(size.0, size.1) {
                Ok(picture) => reference.picture = Some(picture),
                Err(error) => {
                    log::warn!("the reference renderer cannot make this picture: {error}");
                    player.reference_renderer = false;
                    return false;
                }
            }
            reference.of = None;
        }
        // Start again whenever what the picture is of changes.
        if reference.of != Some((version, *view)) {
            if let Some(picture) = &mut reference.picture {
                picture.restart();
            }
            reference.of = Some((version, *view));
        }
        true
    }

    fn compose(&mut self, target: &wgpu::TextureView, place: Rect, reference: f32, bars: bool) {
        self.queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Compose {
                picture: [
                    place.x as f32,
                    place.y as f32,
                    place.width as f32,
                    place.height as f32,
                ],
                reference,
                bars: f32::from(u8::from(bars)),
                decode: f32::from(u8::from(self.decode)),
                unused: 0.0,
            }),
        );
        let bind_group = self.bind_group.get_or_insert_with(|| {
            fn texture(binding: u32, sheet: &Sheet) -> wgpu::BindGroupEntry<'_> {
                wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(&sheet.view),
                }
            }
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("corrode view"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    texture(1, &self.picture),
                    texture(2, &self.overlay),
                    texture(3, &self.bars),
                ],
            })
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode view"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("corrode view"),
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
            pass.set_bind_group(0, &*bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// What the viewer would show for the player's present frame in a window
/// of a size, as a picture. With `samples` above 0 the reference renderer
/// makes it, with that many samples.
#[cfg(not(target_arch = "wasm32"))]
pub fn snapshot(
    gpu: &Gpu,
    player: &mut Player,
    width: u32,
    height: u32,
    samples: u32,
) -> Result<Frame, String> {
    let mut screen = Screen::new(gpu, PICTURE_FORMAT);
    player.reference_renderer = samples > 0;
    screen.samples = samples;
    let window = Sheet::new(&gpu.device, (width.max(1), height.max(1)));
    while screen.draw(gpu, player, &window.view, window.size.0, window.size.1) {}
    if samples > 0 && !player.reference_renderer {
        return Err("this graphics device cannot run the reference renderer".into());
    }
    screen
        .renderer
        .read_back(
            &window.texture,
            window.size.0,
            window.size.1,
            corrode_core::color::Display::Srgb,
        )
        .map_err(|error| error.to_string())
}
