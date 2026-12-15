//! The public API, used as a program would.

use corrode_3d::{Camera, Film, Material, Renderer, Scene, Settings};

fn open() -> Option<Renderer> {
    match Renderer::open() {
        Ok(renderer) => Some(renderer),
        Err(error) if std::env::var_os("CORRODE_REQUIRE_GPU").is_some() => panic!("{error}"),
        Err(error) => {
            eprintln!("skipped: {error}");
            None
        }
    }
}

/// A scene with a red ball on a floor under a sun.
fn ball() -> (Scene, corrode_3d::Node) {
    let mut scene = Scene::new();
    let red = scene.add_material(Material {
        base_color: [0.8, 0.05, 0.05, 1.0],
        ..Material::default()
    });
    scene.add_plane(10.0, 10.0, None);
    let ball = scene.add_sphere(0.5, Some(red));
    scene.set_position(ball, [0.0, 0.5, 0.0]).unwrap();
    let sun = scene.add_sun([1.0; 3], 3.0);
    scene.set_rotation(sun, [-60.0, 20.0, 0.0]).unwrap();
    (scene, ball)
}

fn is_red([r, g, b, _]: [u8; 4]) -> bool {
    r > 100 && u32::from(r) > 2 * u32::from(g.max(b))
}

#[test]
fn draws_moves_and_traces_a_scene() {
    let Some(mut renderer) = open() else { return };
    let (mut scene, ball) = ball();
    let camera = Camera::new([0.0, 0.5, 5.0], [0.0, 0.5, 0.0]).with_lens(50.0);
    let look = Settings::default();
    let picture = renderer.render(&scene, &camera, &look, 96, 54).unwrap();
    assert!(is_red(picture.pixel(48, 27)));

    // The ball goes to the side; nothing of it stays behind.
    scene.set_position(ball, [1.0, 0.5, 0.0]).unwrap();
    let moved = renderer.render(&scene, &camera, &look, 96, 54).unwrap();
    assert!(!is_red(moved.pixel(48, 27)));
    // 50 mm on a 36 mm sensor takes in 3.6 m at 5 m: 1 m is 26.7 pixels.
    assert!(is_red(moved.pixel(75, 27)));

    let traced = renderer.trace(&scene, &camera, &look, 96, 54, 16).unwrap();
    assert!(is_red(traced.pixel(75, 27)) && !is_red(traced.pixel(48, 27)));
    // The same again is the same picture, not a longer one.
    let again = renderer.trace(&scene, &camera, &look, 96, 54, 16).unwrap();
    assert!(again.rgba == traced.rgba);
}

#[test]
fn groups_copies_and_aim() {
    let (mut scene, ball) = ball();
    let group = scene.add_group();
    scene.set_position(group, [0.0, 2.0, 0.0]).unwrap();
    scene.set_parent(ball, Some(group)).unwrap();
    let copy = scene.add_copy(ball).unwrap();
    scene.set_position(copy, [3.0, 0.5, 0.0]).unwrap();
    let [_, high] = scene.bounds().unwrap();
    assert!((high[1] - 3.0).abs() < 1e-4);
    assert_eq!(scene.raw().meshes.len(), 2);

    assert!(scene.set_parent(group, Some(ball)).is_err());
    assert!(scene.set_position(corrode_3d::Node(99), [0.0; 3]).is_err());

    // Aimed from within a turned group, the front still points there.
    scene.set_rotation(group, [0.0, 90.0, 0.0]).unwrap();
    scene.look_at(copy, [0.0, 0.0, 0.0]).unwrap();
    let matrix = scene.raw().world_matrices()[copy.0];
    let front = -matrix.z_axis.truncate().normalize();
    let wanted = -matrix.w_axis.truncate().normalize();
    assert!(front.distance(wanted) < 1e-4);
}

#[test]
fn meshes_are_checked() {
    let mut scene = Scene::new();
    let points = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let node = scene.add_mesh(&points, &[0, 1, 2], &[], &[], None).unwrap();
    let mesh = &scene.raw().meshes[scene.raw().nodes[node.0].mesh.unwrap()];
    assert_eq!(mesh.primitives[0].vertices[0].normal, [0.0, 0.0, 1.0]);
    assert!(scene.add_mesh(&points, &[0, 1, 3], &[], &[], None).is_err());
    assert!(
        scene
            .add_mesh(&points, &[0, 1, 2], &[0.0; 3], &[], None)
            .is_err()
    );
    assert!(
        scene
            .add_mesh(&points[..8], &[0, 1, 2], &[], &[], None)
            .is_err()
    );
}

#[test]
fn plays_the_shots_of_a_film() {
    let mut film = Film::parse(include_str!("../../corrode-film/src/example.json")).unwrap();
    let shots = film.shots();
    assert_eq!(shots[0].id, "1A");
    assert_eq!(shots[1].start, u64::from(shots[0].frames));
    let Some(mut renderer) = open() else { return };
    let first = renderer.render_shot(&mut film, "1A", 0.0, 160).unwrap();
    let later = renderer.render_shot(&mut film, "1A", 30.0, 160).unwrap();
    assert!(first.rgba != later.rgba, "someone walks across this shot");
    let back = renderer.render_shot(&mut film, "1A", 0.0, 160).unwrap();
    assert!(first.rgba == back.rgba);
    assert_eq!(f64::from(first.height), (160.0 / film.aspect()).round());
    let error = renderer.render_shot(&mut film, "9Z", 0.0, 160).unwrap_err();
    assert_eq!(error.to_string(), "there is no shot 9Z");
}
