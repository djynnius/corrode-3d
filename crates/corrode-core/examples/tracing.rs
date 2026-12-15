//! How long a sample takes by the graphics device's own ray tracing and
//! without it. Set `CORRODE_RAY_TRACING=on` to try it on a software device.

use std::time::Instant;

use corrode_core::glam::Vec3;
use corrode_core::gpu::{self, Gpu};
use corrode_core::scene::{Scene, Transform};
use corrode_core::shapes;
use corrode_core::trace::{TraceSettings, Tracer};

fn main() {
    let gpu = pollster::block_on(Gpu::new(&gpu::instance(None), None)).expect("a graphics device");
    println!("{:?}", gpu.summary());
    let mut scene = Scene::demo();
    for index in 0..200 {
        let angle = index as f32 * 0.7;
        let place = Vec3::new(angle.sin(), 0.02, angle.cos()) * (1.0 + index as f32 * 0.02);
        scene.add_mesh(shapes::sphere(0.1, 48), Transform::from_translation(place));
    }
    let view = scene.view_from(scene.camera_nodes()[0]).expect("a camera");
    let mut ways = vec![("in software", Tracer::in_software(&gpu))];
    if gpu.ray_tracing() {
        ways.push(("by the device", Tracer::new(&gpu)));
    }
    for (what, tracer) in ways {
        let started = Instant::now();
        let uploaded = tracer.upload(&scene).expect("a scene that fits");
        tracer.finish().expect("a device that works");
        let ready = started.elapsed().as_secs_f64() * 1000.0;
        let mut picture = tracer.begin(960, 540).expect("a picture that fits");
        let started = Instant::now();
        tracer.advance(&mut picture, &uploaded, &view, &TraceSettings::default(), 8);
        tracer.finish().expect("a device that works");
        let each = started.elapsed().as_secs_f64() * 1000.0 / 8.0;
        let triangles = uploaded.stats().triangles;
        println!("{what}: {triangles} triangles ready in {ready:.0} ms, {each:.0} ms a sample");
    }
}
