# The library: Rust and JavaScript

A small 3D engine for film previsualisation, from Rust or JavaScript. It has
scenes, cameras with real lenses, a quick preview renderer, and a reference
renderer that follows light as it bounces about. It reads glTF and USD, and
plays the shots of [Corrode](https://github.com/djynnius/corrode-3d) projects.

## Rust

```rust
use corrode_3d::{Camera, Renderer, Scene, Settings};

let mut scene = Scene::new();
scene.add_plane(10.0, 10.0, None);
let ball = scene.add_sphere(0.5, None);
scene.set_position(ball, [0.0, 0.5, 0.0])?;
let camera = Camera::new([2.0, 1.5, 4.0], [0.0, 0.5, 0.0]).with_lens(50.0);
let mut renderer = Renderer::open()?;
let picture = renderer.render(&scene, &camera, &Settings::default(), 1280, 720)?;
```

`Renderer::trace` takes the same and a number of samples. `Renderer::draw`
draws into a texture of yours.

## JavaScript

`scripts/build-js.sh` in the repository builds an ES module with TypeScript
types. The browser must have WebGPU.

```js
import init, { Camera, Renderer, Scene } from "./corrode_3d.js";

await init();
const scene = new Scene();
scene.addPlane(10, 10);
const ball = scene.addSphere(0.5, scene.addMaterial({ color: [0.8, 0.05, 0.05] }));
scene.setPosition(ball, 0, 0.5, 0);
const camera = new Camera(2, 1.5, 4, 0, 0.5, 0);
camera.setLens(50);
const renderer = await Renderer.open(document.querySelector("canvas"));
renderer.draw(scene, camera);          // the preview
renderer.refine(scene, camera);        // one more sample by the reference renderer
```

The methods are the Rust ones in JavaScript's spelling. The differences:
pictures go to a canvas, so `refine` is called again and again in place of
`trace`, and positions and colours of lights are given as plain numbers.

Distances are in metres, Y is up, lights are in lux and candela, and colours
are linear.


## Adding it to a program

It is not on crates.io yet. From Rust, take it from the repository:

```toml
[dependencies]
corrode-3d = { git = "https://github.com/djynnius/corrode-3d" }
```

`cargo run -p corrode-3d --example ball` in the repository writes a picture,
and `crates/corrode-3d/web/index.html` is a page that uses the JavaScript.

## Films

Both languages can open a project and draw its shots:

```js
const film = await Film.open("film.json");
renderer.drawShot(film, "1A", 30);
```
