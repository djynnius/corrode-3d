# Corrode 3D

A light, fast, physically grounded 3D renderer in Rust, built for film
previsualisation and directed by AI agents rather than by clicking in an
editor. See [PRD.md](PRD.md) for what it is meant to become.

**Status: milestone 4, reference renderer.** Corrode takes a project file
that describes sets and shots in film terms ("medium close-up of MARA over
JOE's shoulder, push in 40 cm"), works out exact cameras, answers questions
about each shot without rendering it, and renders stills and an animatic.
There are two renderers that share one camera, one set of lights and one
colour pipeline: a quick preview, and a path-traced reference for pictures
that must be right, which also writes EXR files with render passes.
Rendering runs from the command line with no display needed, through a real
camera: filmback, lens, depth of field, exposure from stop, shutter and ISO,
and ACES colour. The viewer shows a scene and switches between the two
renderers, but has no other controls yet.

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.ps1 | iex
```

Android: download `corrode-view.apk` from the
[latest release](https://github.com/djynnius/corrode-3d/releases/latest).

Then check that the machine can render:

```sh
corrode doctor
```

## Use

Render a still of a glTF file (`.glb` or `.gltf`):

```sh
corrode render scene.glb --output still.png
```

It looks through the first camera in the file, or frames the whole scene if
there is none, and adds a key light if the file has no lights. Anything it
assumed or left out is listed as a warning.

```sh
corrode inspect scene.glb                    # what the file holds
corrode render scene.glb -o still.png --camera "Shot 3" --width 2048 --height 858
corrode render scene.glb -o still.png --exposure 1.5 --no-shadows
corrode render --demo -o demo.png            # a small built-in scene
corrode-view scene.glb                       # look at it in a window
```

### Projects and shots

```sh
corrode example -o film.json                 # a small project to start from
corrode schema                               # the format, as JSON Schema
corrode validate film.json                   # check it and list its shots
corrode shot film.json 1C                    # describe a shot, no rendering
corrode shot film.json 1C -o 1C.png          # ...and render it
corrode animatic film.json -o frames --video animatic.mp4
```

A project holds **sets** (boxes, walls, floors, spheres, standing figures,
glTF models, and lights in lux, candela or lumens with a colour temperature)
and **sequences** of **scenes** of **shots**. Lengths are metres, Y is up,
and figures face +Z until turned.

A shot names its `subject` and says how to film it:

```json
{
  "id": "12B",
  "subject": "MARA",
  "foreground": "JOE",
  "size": "medium-close-up",
  "angle": "low",
  "thirds": "left",
  "lens_mm": 50,
  "t_stop": 2.8,
  "seconds": 4,
  "move": { "type": "push-in", "distance_m": 0.4 }
}
```

- `size`: extreme-wide, wide, full, cowboy, medium, medium-close-up,
  close-up, extreme-close-up, insert. Sizes are cut at parts of the body
  (waist, chest, shoulders) scaled to the figure's height.
- `angle` (eye-level, high, low, overhead) or `height` (eye, shoulder, hip,
  ground, or metres); `side` (front, profile-left, three-quarter-right and so
  on, as the subject's own left and right); `thirds`; `headroom`; `dutch_deg`.
- `with` makes a two-shot, `foreground` an over-the-shoulder, `from` a point
  of view. Over a shoulder, the lens is chosen for you unless you give one.
- `move`: push-in, pull-out, truck, pedestal, pan, tilt and arc, with a
  distance or angle, a start, a duration and an easing.
- `camera` places the camera by hand instead, and `action` moves objects of
  the set during the shot; both take keyframes with linear, step, smooth or
  bezier easing.

`corrode shot` reports the camera's position and lens, the shot size
achieved, depth of field and whether the subject is inside it, the light
falling on the subject in lux with its key-to-fill ratio and how many stops
that is from what the camera is set for, and for every object how much of it
is in the picture and how much of that is hidden. If the shot cannot be
filmed as described (the camera would be inside a wall, something stands in
the way, the lens cannot give that size from there) it says why and exits
with an error. `corrode validate` does the same for the whole project.

`corrode animatic` writes every frame in order with the shot, lens, timecode
and frame number on it. Shots where nothing moves are rendered once.
`--video` joins them into a film file and needs `ffmpeg`.

### The camera

```sh
corrode filmbacks                            # formats known by name
corrode render scene.glb -o still.png \
    --filmback super-35 --focal-length 35 \
    --t-stop 2.8 --focus-on "Hero" \
    --iso 800 --shutter-angle 180 --fps 24
```

- `--filmback` takes a name or a size in millimetres (`27.99x19.22`). The
  picture uses the largest area of its shape that fits on the filmback, so
  field of view matches a real lens on that camera.
- `--focal-length` replaces the field of view of the scene's camera.
- A stop (`--f-stop`, or `--t-stop`) with a focus (`--focus-distance` in
  metres, or `--focus-on` an object by name) turns on depth of field.
- `--iso` exposes the picture as a camera would, from the T-stop, shutter and
  ISO, for scenes lit in real units. Without it, scene values are used as
  they are, and `--exposure` adjusts in stops either way.
- `--display srgb|rec709` and `--tone-mapping aces|neutral|none` choose how
  the picture is encoded. The default is the ACES 1.3 SDR look for sRGB.

The JSON report gives the lens, field of view, depth of field limits and
exposure value that were used.

Add `--json` to any command for output that a program or agent can read. On
failure the JSON is `{"error": "..."}` and the exit code is 1.

### The reference renderer

```sh
corrode render scene.glb -o still.png --renderer reference --samples 512
corrode render scene.glb -o still.exr --renderer reference --passes
corrode shot film.json 1A -o 1A.png --renderer reference --motion-blur
```

`--renderer reference` path traces the picture. It shows what the preview
leaves out: light bouncing between surfaces, shadows from every light,
glowing surfaces lighting the scene as area lights do, and reflections of
the scene in itself. Depth of field comes from the same lens. On direct
light the two renderers agree to within a few percent, which is tested.

- `--samples` is the number of paths of light through each pixel (256 by
  default): more is less noisy and slower. `--max-seconds` stops early and
  keeps what there is; the report says how many samples were reached.
- `--bounces` limits how many times light bounces (8 by default; 0 is
  direct light only).
- `--seed`: the same scene, seed and sample count give the same picture,
  byte for byte, on the same graphics device.
- `--motion-blur`, for `shot`, blurs whatever moves while the shutter is
  open, camera included, using the project's shutter angle.
- An output ending in `.exr` holds scene light instead of a display picture:
  linear ACEScg, as exposed by the camera and before any tone curve, as
  16-bit floats (`--exr-bits 32` for 32-bit), with the colour space
  recorded in the file. `--passes` adds depth along the camera's axis in
  metres (`Z`, 1e10 where there is nothing), normals in the world (`N.X`,
  `N.Y`, `N.Z`), base colour (`albedo.R`, `.G`, `.B`) and the numbers of the
  object and material seen (`id.object`, `id.material`, -1 for nothing).

In the viewer, press R, click or tap to switch renderers; the reference
picture builds up while you watch.

It runs in an ordinary fragment shader with the scene held in textures, so
it needs nothing a browser or a phone does not have, and uses no ray tracing
hardware.

### What the renderers do today

Both:

- Metallic-roughness materials with base colour, metallic-roughness, normal
  and emissive textures; alpha masking and blending.
- Directional, point and spot lights in lux and candela, as glTF defines them.
- Lighting worked out in ACEScg; the full ACES 1.3 output transform (RRT and
  ODT) for sRGB and Rec.709 displays, checked against OpenColorIO to within
  one 8-bit step. Khronos PBR Neutral is there as an alternative.
- Depth of field from a thin lens; blur size is tested against the lens
  formula.
- Exposure by ISO 12232 saturation-based sensitivity.

Preview only: shadows from the brightest directional light alone, a soft sky
standing in for light from the surroundings, occlusion textures, 4x
multisampling.

Reference only: light bounced between surfaces, shadows from every light,
light from glowing surfaces (checked against the calculated light under a
glowing panel to within 1%), the sky and ground lighting the scene with
proper shadowing, motion blur, EXR output and passes.

Not yet: poses for figures (they only stand), following a moving subject
with the solver, white balance, shot sheets and plan views, named camera
models (give the sensor size instead), anamorphic lenses, focus breathing
and lens distortion, HDR (PQ) and P3 displays, auto-exposure, animation and
skinning (files show their rest pose), image-based lighting, shadows from
point and spot lights in the preview, and any glTF extension beyond
`KHR_lights_punctual` and `KHR_materials_emissive_strength`.

Known limits of the reference renderer: there is no denoiser, so bright
reflections off metal onto other surfaces stay grainy for a long time;
every surface is treated as two-sided; textures always repeat, and all of a
scene's images are resized to one size; passes are taken through the middle
of each pixel, without smoothing; motion blur is for `shot` only, and the
animatic uses the preview renderer; per-light passes and motion vectors are
not written. It has been timed only on a software graphics device (about
0.4 s a sample at 1920x1080), and the viewer's switch has not yet been tried
on a real screen.

## Build from source

Needs a stable Rust toolchain and a C linker.

```sh
cargo build --release          # corrode and corrode-view for this machine
cargo test --workspace          # render tests need a graphics adapter
scripts/build-web.sh           # browser viewer, into dist/web
```

The Android APK is built with [cargo-apk](https://crates.io/crates/cargo-apk)
and needs the Android SDK and NDK:

```sh
cargo apk build -p corrode-view --lib
```

## Layout

| Crate | Purpose |
|---|---|
| `crates/corrode-core` | Engine: scene, glTF import, preview and reference renderers, EXR writer, time. No windowing. |
| `crates/corrode-film` | Film layer: projects, sets and shots, the shot grammar and framing solver, queries, filmbacks. |
| `crates/corrode-cli` | The `corrode` command. Every command accepts `--json`. |
| `crates/corrode-view` | Viewer for desktop, Android and the browser. |

## Tests

Render tests draw small scenes on the real graphics device and compare pixels
with hand-calculated values and with stored pictures in
`crates/corrode-core/tests/golden`. Without a graphics adapter they are
skipped with a note; set `CORRODE_REQUIRE_GPU=1` to make that a failure. After
an intended change to how things look, rewrite the stored pictures with
`CORRODE_UPDATE_GOLDEN=1 cargo test` and check them by eye before committing.

## Releasing

1. Set `version` in `Cargo.toml` and commit.
2. Tag the commit `v<version>` and push the tag.

The release workflow builds every target, writes checksums and publishes a
GitHub release.

To sign the Android APK with your own key, add two repository secrets:

- `ANDROID_KEYSTORE_BASE64`: the keystore file, base64 encoded.
- `ANDROID_KEYSTORE_PASSWORD`: its password.

Without them the release carries a debug-signed APK named
`corrode-view-debug.apk`, which installs but cannot be updated in place by a
properly signed build later.

## Licence

[MIT](LICENSE).
