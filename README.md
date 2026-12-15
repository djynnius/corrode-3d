# Corrode 3D

A light, fast, physically grounded 3D renderer in Rust, built for film
previsualisation and directed by AI agents rather than by clicking in an
editor. See [PRD.md](PRD.md) for what it is meant to become.

**Status: milestone 3, shots.** Corrode takes a project file that describes
sets and shots in film terms ("medium close-up of MARA over JOE's shoulder,
push in 40 cm"), works out exact cameras, answers questions about each shot
without rendering it, and renders stills and an animatic. Rendering runs from
the command line with no display needed, through a real camera: filmback,
lens, depth of field, exposure from stop, shutter and ISO, and ACES colour.
The viewer shows a scene but has no controls yet.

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

### What the renderer does today

- Metallic-roughness materials with base colour, metallic-roughness, normal,
  occlusion and emissive textures; alpha masking and blending.
- Directional, point and spot lights in lux and candela, as glTF defines them.
- Shadows from the brightest directional light.
- A soft sky standing in for image-based lighting.
- Lighting worked out in ACEScg; the full ACES 1.3 output transform (RRT and
  ODT) for sRGB and Rec.709 displays, checked against OpenColorIO to within
  one 8-bit step. Khronos PBR Neutral is there as an alternative.
- Depth of field from a thin lens, rendered by averaging views from across
  the lens opening; blur size is tested against the lens formula.
- Exposure by ISO 12232 saturation-based sensitivity.
- 4x multisampling.

Not yet: poses for figures (they only stand), following a moving subject
with the solver, white balance, shot sheets and plan views, named camera models (give the sensor size instead), anamorphic
lenses, focus breathing and lens distortion, motion blur, area lights, HDR
(PQ) and P3 displays, auto-exposure, animation and skinning (files show their rest pose), image-based
lighting, shadows from point and spot lights, and any glTF extension beyond
`KHR_lights_punctual` and `KHR_materials_emissive_strength`.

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
| `crates/corrode-core` | Engine: scene, glTF import, preview renderer, time. No windowing. |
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
