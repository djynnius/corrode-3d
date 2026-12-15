//! Access to the graphics device.
//!
//! Everything here works with or without a window, so the same code serves
//! the viewer and headless rendering.

use std::fmt;

/// What a window system must provide so the engine can present to it.
pub type DisplayHandle = Box<dyn wgpu::wgt::WgpuHasDisplayHandle>;

/// Create the entry point to the graphics backends.
///
/// Pass the window system's display handle when rendering to a window, and
/// `None` when rendering headless. The `WGPU_BACKEND` and related environment
/// variables are honoured.
pub fn instance(display: Option<DisplayHandle>) -> wgpu::Instance {
    let descriptor = match display {
        Some(display) => wgpu::InstanceDescriptor::new_with_display_handle_from_env(display),
        None => wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
    };
    wgpu::Instance::new(descriptor)
}

/// A graphics adapter the engine could render with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterSummary {
    pub name: String,
    /// The graphics API in use, for example `Vulkan` or `Metal`.
    pub backend: String,
    /// The kind of device, for example `DiscreteGpu` or `Cpu`.
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
}

impl From<wgpu::AdapterInfo> for AdapterSummary {
    fn from(info: wgpu::AdapterInfo) -> Self {
        Self {
            name: info.name,
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: info.driver,
            driver_info: info.driver_info,
        }
    }
}

/// List every adapter available on this machine.
///
/// In a browser this always returns an empty list, because the page is not
/// allowed to enumerate adapters.
pub async fn adapters(instance: &wgpu::Instance) -> Vec<AdapterSummary> {
    instance
        .enumerate_adapters(wgpu::Backends::all())
        .await
        .into_iter()
        .map(|adapter| adapter.get_info().into())
        .collect()
}

/// Why a graphics device could not be opened.
#[derive(Debug)]
pub enum GpuError {
    /// No adapter on this machine can do what was asked.
    NoAdapter(wgpu::RequestAdapterError),
    /// An adapter was found but refused to open a device.
    NoDevice(wgpu::RequestDeviceError),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(error) => write!(f, "no usable graphics adapter: {error}"),
            Self::NoDevice(error) => write!(f, "could not open the graphics device: {error}"),
        }
    }
}

impl std::error::Error for GpuError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NoAdapter(error) => Some(error),
            Self::NoDevice(error) => Some(error),
        }
    }
}

/// Whether to open a device with its own ray tracing. `CORRODE_RAY_TRACING`
/// set to `off` does without, and to `on` uses it even where it is done in
/// software, which is slower than doing it ourselves.
fn wants_ray_tracing(adapter: &wgpu::Adapter) -> bool {
    let asked = std::env::var("CORRODE_RAY_TRACING").unwrap_or_default();
    let is_wanted = match asked.as_str() {
        "off" | "0" => false,
        "on" | "1" => true,
        _ => adapter.get_info().device_type != wgpu::DeviceType::Cpu,
    };
    is_wanted
        && adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
}

/// An open graphics device and the queue that feeds it.
#[derive(Debug)]
pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// Open the best available device.
    ///
    /// Pass the surface the device must be able to present to, or `None` for
    /// headless rendering.
    pub async fn new(
        instance: &wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, GpuError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::from_env()
                    .unwrap_or(wgpu::PowerPreference::HighPerformance),
                compatible_surface,
                ..Default::default()
            })
            .await
            .map_err(GpuError::NoAdapter)?;

        // Stay within what every backend offers, including phones and
        // browsers, until a feature needs more.
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        let plain = wgpu::DeviceDescriptor {
            label: Some("corrode device"),
            required_limits: limits.clone(),
            ..Default::default()
        };
        // Ray tracing in hardware, where there is any. A device that says it
        // has it and then will not open with it is opened without.
        let opened = if wants_ray_tracing(&adapter) {
            let limits = limits.using_acceleration_structure_values(adapter.limits());
            let descriptor = wgpu::DeviceDescriptor {
                required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                required_limits: limits,
                // SAFETY: wgpu asks for this because its checks of these
                // features are not finished. They are used in one place,
                // `Tracer::hand_over` and its shader, with buffers sized
                // from the triangles they hold and rays that are finite.
                experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                ..plain.clone()
            };
            adapter.request_device(&descriptor).await.ok()
        } else {
            None
        };
        let (device, queue) = match opened {
            Some(opened) => opened,
            None => adapter
                .request_device(&plain)
                .await
                .map_err(GpuError::NoDevice)?,
        };

        Ok(Self {
            adapter,
            device,
            queue,
        })
    }

    /// Whether the device was opened with its own ray tracing.
    pub fn ray_tracing(&self) -> bool {
        self.device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    }

    /// Details of the adapter this device was opened on.
    pub fn summary(&self) -> AdapterSummary {
        self.adapter.get_info().into()
    }

    /// Fill a render target with one colour.
    ///
    /// `color` is linear red, green, blue and alpha.
    pub fn clear(&self, target: &wgpu::TextureView, color: [f64; 4]) {
        let [r, g, b, a] = color;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("corrode clear"),
            });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("corrode clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.queue.submit([encoder.finish()]);
    }
}
