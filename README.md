# Corrode 3D

A light, fast, physically grounded 3D renderer in Rust, built for film
previsualisation and directed by AI agents rather than by clicking in an
editor. See [PRD.md](PRD.md) for what it is meant to become.

**Status: milestone 1, first frame.** Corrode reads glTF files and renders
stills of them from the command line, with no display needed. The viewer
shows a scene but has no controls yet. Film cameras, physical light units and
colour management come next.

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

Add `--json` to any command for output that a program or agent can read. On
failure the JSON is `{"error": "..."}` and the exit code is 1.

### What the renderer does today

- Metallic-roughness materials with base colour, metallic-roughness, normal,
  occlusion and emissive textures; alpha masking and blending.
- Directional, point and spot lights in lux and candela, as glTF defines them.
- Shadows from the brightest directional light.
- A soft sky standing in for image-based lighting.
- 4x multisampling, and the Khronos PBR Neutral tone curve.

Not yet: animation and skinning (files show their rest pose), image-based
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
| `crates/corrode-film` | Film layer: filmbacks and lenses, and later shots and the shot grammar. |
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
