//! USD files written by Pixar's own library and by Blender, read back and
//! compared with where that library says everything is.

use std::path::PathBuf;

use corrode_core::glam::{Vec3, vec3};
use corrode_core::import::{self, Imported};
use corrode_core::scene::{LightKind, Projection, Scene, Wrap};

fn file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/usd")
        .join(name)
}

fn load(name: &str) -> Imported {
    import::load(file(name)).unwrap()
}

/// The node at the end of a path such as `World/Chair0/Seat`.
fn node(scene: &Scene, path: &str) -> usize {
    let mut parent = None;
    for name in std::iter::once("USD units and axes").chain(path.split('/')) {
        let found = scene
            .nodes
            .iter()
            .position(|node| node.parent == parent && node.name.as_deref() == Some(name));
        parent = Some(found.unwrap_or_else(|| panic!("no {name} on the way to {path}")));
    }
    parent.unwrap()
}

/// A point given in the file's axes (Z up) and centimetres, in ours.
fn ours([x, y, z]: [f32; 3]) -> Vec3 {
    vec3(x, z, -y) / 100.0
}

#[track_caller]
fn near(found: Vec3, expected: Vec3) {
    assert!(found.distance(expected) < 2e-5, "{found} is not {expected}");
}

#[test]
fn layers_references_variants_and_copies_come_together_as_usd_says() {
    // The same scene as text, in the binary form, and zipped up. All three
    // are laid over `dress.usda` and bring in `chair.usdc`.
    for name in ["set.usda", "binary.usdc", "set.usdz"] {
        let Imported { scene, warnings } = load(name);
        let world = scene.world_matrices();

        // The smallest and largest corner of each mesh, from Pixar's library.
        for (path, low, high) in [
            (
                "World/Chair0/Back",
                [0.0, 30.0, 17.019],
                [60.0, 90.0, 22.997],
            ),
            (
                "World/Chair0/Seat",
                [-90.313, 36.0, -49.909],
                [162.452, 312.144, 63.922],
            ),
            (
                "World/Chair1/Back",
                [47.688, 45.569, 76.121],
                [108.236, 106.3, 95.463],
            ),
            (
                "World/Chair1/Seat",
                [-180.39, -39.745, -91.269],
                [94.938, 178.865, 124.545],
            ),
            (
                "World/Chair2/Seat",
                [74.889, -246.051, -128.489],
                [233.072, 26.522, 177.326],
            ),
        ] {
            let node = node(&scene, path);
            let mesh = &scene.meshes[scene.nodes[node].mesh.unwrap()];
            let points = mesh.primitives.iter().flat_map(|part| &part.vertices);
            let points: Vec<Vec3> = points
                .map(|vertex| world[node].transform_point3(vertex.position.into()))
                .collect();
            let least = points.iter().copied().reduce(Vec3::min).unwrap();
            let most = points.iter().copied().reduce(Vec3::max).unwrap();
            let (low, high) = (ours(low), ours(high));
            near(least, low.min(high));
            near(most, low.max(high));
        }

        // Turned about a pivot, in an unusual order, and inherited from.
        let post = node(&scene, "World/PostA");
        near(
            world[post].transform_point3(Vec3::ZERO),
            ours([2.565, -2.924, 5.146]),
        );
        near(
            world[post].transform_point3(vec3(40.0, 0.0, 0.0)),
            ours([36.305, 16.772, -3.438]),
        );
        assert!(scene.nodes[node(&scene, "World/PostA/Pole")].mesh.is_some());

        // Forty copies of a box, two of them hidden, all one mesh.
        let copy = node(&scene, "World/Many/copy 12/Box");
        // Its turn is kept in half precision, which says no more than this.
        let corner = world[copy].transform_point3(vec3(1.0, 2.0, 2.0));
        assert!(corner.distance(ours([88.265, -42.873, 5.673])) < 1e-4);
        let boxes = scene
            .nodes
            .iter()
            .filter(|node| node.mesh == scene.nodes[copy].mesh);
        assert_eq!(boxes.count(), 38);

        // Switched off and hidden things stay away.
        let has = |name: &str| {
            scene
                .nodes
                .iter()
                .filter(|n| n.name.as_deref() == Some(name))
                .count()
        };
        assert_eq!((has("Back"), has("Seat"), has("Hidden")), (2, 3, 0));

        let camera = node(&scene, "World/Cam");
        let view = scene.view_from(camera).unwrap();
        near(view.position, ours([350.0, -380.0, 240.0]));
        assert!((view.rotation * Vec3::NEG_Z).distance(ours([-46.534, 77.557, -42.656])) < 1e-4);
        let Projection::Perspective { yfov, znear } = view.projection else {
            panic!("an orthographic camera");
        };
        assert!((yfov - 2.0 * (13.365_f32 / 70.0).atan()).abs() < 1e-6);
        assert!((znear - 0.05).abs() < 1e-6);

        assert_eq!(scene.lights.len(), 1);
        assert_eq!(
            warnings,
            ["animation was ignored; the scene is shown at its first moment"]
        );
    }
}

#[test]
fn preview_materials_bring_their_pictures_and_coordinates() {
    let Imported { scene, .. } = load("set.usdz");
    let seat = &scene.meshes[scene.nodes[node(&scene, "World/Chair0/Seat")].mesh.unwrap()];
    let material = &scene.materials[seat.primitives[0].material.unwrap()];
    assert_eq!(material.name.as_deref(), Some("Wood"));
    // A number given on the material and passed to its shader.
    assert_eq!(material.metallic, 0.25);

    let color = scene.textures[material.base_color_texture.unwrap()];
    assert_eq!(
        (color.wrap_u, color.wrap_v),
        (Wrap::ClampToEdge, Wrap::Repeat)
    );
    assert_eq!(
        &scene.images[color.image].rgba[4 * 5..4 * 6],
        [20, 0, 30, 255]
    );
    // Roughness is in the red of its own picture, and wanted in green.
    let rough = scene.textures[material.metallic_roughness_texture.unwrap()];
    assert_eq!(
        &scene.images[rough.image].rgba[4 * 5..4 * 6],
        [255, 40, 255, 255]
    );

    // The first corner is at the bottom left of the picture: our V runs
    // down from the top.
    let first = seat.primitives[0].vertices[0];
    assert_eq!((first.position, first.uv), ([0.0; 3], [0.0, 1.0]));
}

#[test]
fn blenders_text_and_binary_files_read_alike() {
    for name in ["scene.usda", "scene.usdc"] {
        let Imported { scene, .. } = load(name);
        let size = scene.bounds().unwrap().size();
        assert!(
            (size - vec3(2.049, 4.0, 1.683)).abs().max_element() < 1e-3,
            "{size}"
        );

        let find = |name: &str| {
            scene
                .meshes
                .iter()
                .find(|m| m.name.as_deref() == Some(name))
                .unwrap()
        };
        // One side of the cube has a material of its own.
        let cube = find("Cube");
        let mut sides: Vec<(String, usize)> = cube
            .primitives
            .iter()
            .map(|part| {
                let material = &scene.materials[part.material.unwrap()];
                (material.name.clone().unwrap(), part.indices.len() / 3)
            })
            .collect();
        sides.sort();
        assert_eq!(sides, [("Red".to_owned(), 10), ("Steel".to_owned(), 2)]);
        let glow = scene
            .materials
            .iter()
            .find(|m| m.name.as_deref() == Some("Glow"))
            .unwrap();
        assert_eq!(glow.emissive, [2.0, 1.0, 0.5]);
        // Its smooth ball has normals that point straight out.
        for vertex in &find("Sphere").primitives[0].vertices {
            let out = Vec3::from(vertex.position).normalize();
            assert!(out.dot(vertex.normal.into()) > 0.99);
        }

        let light = |name: &str| {
            scene
                .lights
                .iter()
                .find(|l| l.name.as_deref() == Some(name))
                .unwrap()
        };
        assert_eq!(
            (light("Sun").kind, light("Sun").intensity),
            (LightKind::Directional, 0.75)
        );
        let LightKind::Spot {
            outer_cone,
            inner_cone,
            ..
        } = light("Spot").kind
        else {
            panic!("the spot is not one");
        };
        assert!((outer_cone.to_degrees() - 30.0).abs() < 1e-3);
        assert!((inner_cone.to_degrees() - 25.5).abs() < 1e-3);
        assert!((light("Spot").intensity - 39.789).abs() < 1e-3);
    }
}

#[test]
fn damaged_files_are_refused_and_never_crash() {
    for name in ["scene.usdc", "chair.usdc", "set.usdz", "dress.usda"] {
        let whole = std::fs::read(file(name)).unwrap();
        // Cut short at many places, and with bytes changed all through.
        for step in 0..200 {
            let end = whole.len() * step / 200;
            let _ = import::load_slice(&whole[..end]);
            let mut changed = whole.clone();
            let mut at = step * 37 + 8;
            while at < changed.len() {
                changed[at] ^= (step as u8).wrapping_mul(31) | 1;
                at += 977 + step;
            }
            let _ = import::load_slice(&changed);
        }
    }
}

#[test]
fn a_file_that_brings_in_itself_is_refused() {
    let text = r#"#usda 1.0
def Xform "A" { def Xform "B" ( references = </A> ) {} }
"#;
    let error = import::load_slice(text.as_bytes()).unwrap_err().to_string();
    assert!(
        error.contains("bring in themselves") || error.contains("brings in itself"),
        "{error}"
    );
}

#[test]
fn what_is_missing_is_said() {
    let text = r#"#usda 1.0
( defaultPrim = "Room" )
def Xform "Room"
{
    def Xform "Chair" ( prepend references = @./chair.usda@ ) {}
    def Mesh "Sheet"
    {
        int[] faceVertexCounts = [4]
        int[] faceVertexIndices = [0, 1, 2, 3]
        point3f[] points = [(0, 0, 0), (100, 0, 0), (100, 100, 0), (0, 100, 0)]
        color3f[] primvars:displayColor = [(0.25, 0.5, 1)]
        rel material:binding = </Room/Paint>
    }
}
"#;
    let Imported { scene, warnings } = import::load_slice(text.as_bytes()).unwrap();
    // With nothing said, USD's unit is the centimetre.
    near(scene.bounds().unwrap().size(), vec3(1.0, 1.0, 0.0));
    assert_eq!(
        scene.meshes[0].primitives[0].vertices[0].color,
        [0.25, 0.5, 1.0, 1.0]
    );
    for part in [
        "chair.usda could not be read",
        "/Room/Paint is missing",
        "shown as their cage",
    ] {
        assert!(
            warnings.iter().any(|w| w.contains(part)),
            "{part}: {warnings:?}"
        );
    }
}
