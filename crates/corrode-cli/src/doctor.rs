//! `corrode doctor`: can this machine render?

use corrode_core::gpu::{self, AdapterSummary};
use serde::Serialize;

use crate::Report;

#[derive(Serialize)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
}

impl From<AdapterSummary> for Adapter {
    fn from(summary: AdapterSummary) -> Self {
        Self {
            name: summary.name,
            backend: summary.backend,
            device_type: summary.device_type,
            driver: summary.driver,
            driver_info: summary.driver_info,
        }
    }
}

impl Adapter {
    pub fn describe(&self) -> String {
        format!("{} ({}, {})", self.name, self.backend, self.device_type)
    }
}

#[derive(Serialize)]
pub struct Doctor {
    /// True when a device could be opened for headless rendering.
    can_render: bool,
    /// The adapter headless rendering would use.
    selected: Option<Adapter>,
    /// Whether the reference renderer uses that adapter's own ray tracing.
    ray_tracing: bool,
    /// Every adapter found on this machine.
    adapters: Vec<Adapter>,
    /// Why no device could be opened, when `can_render` is false.
    error: Option<String>,
}

impl Report for Doctor {
    fn print_text(&self) {
        match (&self.selected, &self.error) {
            (Some(adapter), _) => {
                println!("Can render with {}.", adapter.describe());
                if self.ray_tracing {
                    println!("The reference renderer uses its ray tracing.");
                }
            }
            (None, Some(error)) => println!("Cannot render: {error}."),
            (None, None) => println!("Cannot render."),
        }
        if self.adapters.is_empty() {
            println!("No graphics adapters were found.");
        } else {
            println!("Adapters found:");
            for adapter in &self.adapters {
                println!("  {}", adapter.describe());
            }
        }
    }

    fn succeeded(&self) -> bool {
        self.can_render
    }
}

pub fn run() -> Doctor {
    let instance = gpu::instance(None);
    let adapters = pollster::block_on(gpu::adapters(&instance))
        .into_iter()
        .map(Adapter::from)
        .collect();
    match pollster::block_on(gpu::Gpu::new(&instance, None)) {
        Ok(device) => Doctor {
            can_render: true,
            selected: Some(device.summary().into()),
            ray_tracing: device.ray_tracing(),
            adapters,
            error: None,
        },
        Err(error) => Doctor {
            can_render: false,
            selected: None,
            ray_tracing: false,
            adapters,
            error: Some(error.to_string()),
        },
    }
}
