//! A ball on a floor, drawn quickly and then traced.
//!
//!     cargo run --release -p corrode-3d --example ball

use corrode_3d::{Camera, Error, Material, Renderer, Scene, Settings};

fn main() -> Result<(), Error> {
    let mut scene = Scene::new();
    let red = scene.add_material(Material {
        base_color: [0.8, 0.05, 0.05, 1.0],
        roughness: 0.3,
        ..Material::default()
    });
    scene.add_plane(10.0, 10.0, None);
    let ball = scene.add_sphere(0.5, Some(red));
    scene.set_position(ball, [0.0, 0.5, 0.0])?;
    let sun = scene.add_sun([1.0, 0.95, 0.9], 3.0);
    scene.set_rotation(sun, [-50.0, 30.0, 0.0])?;

    let camera = Camera::new([2.0, 1.5, 4.0], [0.0, 0.5, 0.0])
        .with_lens(50.0)
        .with_focus(2.0, None);
    let look = Settings::default();
    let mut renderer = Renderer::open()?;
    for (name, picture) in [
        (
            "ball.png",
            renderer.render(&scene, &camera, &look, 960, 540)?,
        ),
        (
            "ball-traced.png",
            renderer.trace(&scene, &camera, &look, 960, 540, 64)?,
        ),
    ] {
        let png = picture.to_png().expect("a picture that can be written");
        std::fs::write(name, png).expect("a folder that can be written to");
        println!("wrote {name}");
    }
    Ok(())
}
