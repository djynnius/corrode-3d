//! How long it takes to move everything in a scene: by sending the scene to
//! the graphics device again, and by only saying where things now are.

use std::time::Instant;

use corrode_core::glam::Vec3;
use corrode_core::gpu::{self, Gpu};
use corrode_core::render::{PICTURE_FORMAT, Renderer};
use corrode_core::scene::{Node, Scene, Transform};
use corrode_core::shapes;

fn main() {
    let gpu = pollster::block_on(Gpu::new(&gpu::instance(None), None)).expect("a graphics device");
    let renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let mut scene = Scene::default();
    scene.meshes.push(shapes::sphere(0.4, 64));
    for index in 0..2000 {
        let (x, z) = (index % 50, index / 50);
        scene.add_node(Node {
            mesh: Some(0),
            transform: Transform::from_translation(Vec3::new(x as f32, 0.0, z as f32)),
            ..Node::default()
        });
    }
    let mut uploaded = renderer.upload(&scene);
    for (what, again) in [("sent again", true), ("moved", false)] {
        let started = Instant::now();
        for step in 0..20 {
            for node in &mut scene.nodes {
                node.transform.translation.y = step as f32 * 0.1;
            }
            if again {
                uploaded = renderer.upload(&scene);
            } else {
                renderer.update(&mut uploaded, &scene);
            }
        }
        let each = started.elapsed().as_secs_f64() * 1000.0 / 20.0;
        println!("{} things {what}: {each:.2} ms", scene.nodes.len());
    }
}
