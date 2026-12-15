# Corrode 3D

A light, fast, physically grounded 3D renderer in Rust, built for film
previsualisation and directed by AI agents rather than by clicking in an
editor. See [PRD.md](PRD.md) for what it is meant to become.

**Status: milestone 11, hardening.** Corrode takes a project file that
describes sets and shots in film terms ("medium close-up of MARA over JOE's
shoulder, push in 40 cm"), works out exact cameras, answers questions about
each shot without rendering it, and renders stills and an animatic. It
starts from what a production already has: storyboard sheets, a shot list
spreadsheet or an existing film become shot stubs with their references
attached, and any shot can be put next to its reference to see how close it
is. An agent can use all of it as tools over the Model Context Protocol and
sees the pictures directly. There are two renderers that share one camera,
one set of lights and one colour pipeline: a quick preview, and a
path-traced reference that also writes EXR files with render passes.
Rendering runs from the command line with no display needed. The viewer
plays a project shot by shot on desktop, Android and in the browser, with a
timeline, a camera to look around the set with, and each shot's reference
laid over the picture. Sets can be lit by the sun for a place, date and
time, and by lamps from their makers' IES files; lenses can be anamorphic;
shots can be held to what a tripod, dolly, crane, operator or drone can do;
a camera can be solved from marks on a photograph; and each shot comes out
as a sheet with its still, its numbers and a plan of the set. A project can
be changed a little at a time by patch, figures sit, kneel, walk and run,
cameras follow, crane and rack focus, and each scene is checked for whether
its shots will cut together. Models come from glTF or USD, and the engine can
be used from your own program in Rust or JavaScript.

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.ps1 | iex
```

Android: download the `.apk` from the
[latest release](https://github.com/djynnius/corrode-3d/releases/latest).

`corrode update` moves to a newer release later. With Rust, there is also
`cargo install --locked corrode-cli corrode-view`, and `cargo add corrode-3d` for
the library.

Then check that the machine can render:

```sh
corrode doctor
```

## Quick start

```sh
corrode example -o film.json                 # a small project to start from
corrode validate film.json                   # check it and list its shots
corrode shot film.json 1C -o 1C.png          # describe a shot and render it
corrode animatic film.json -o frames --video animatic.mp4
corrode-view film.json                       # watch it, and give notes
corrode mcp                                  # serve all this to an agent
```

![The six shots of the example](https://djynnius.github.io/corrode-3d/images/diner.jpg)

## Documentation

**<https://djynnius.github.io/corrode-3d/>**

- [Getting started](https://djynnius.github.io/corrode-3d/getting-started.html)
- [Projects and shots](https://djynnius.github.io/corrode-3d/topics/projects-and-shots.html)
- [Agents and the tool server](https://djynnius.github.io/corrode-3d/topics/agents.html)
- [The library for Rust and JavaScript](https://djynnius.github.io/corrode-3d/topics/library.html)
- [What it does, and does not do yet](https://djynnius.github.io/corrode-3d/topics/limits.html)

The pages are written in `docs/guides`; those for commands, tools and the
project format are made from the program itself.

## Build from source

Needs a stable Rust toolchain and a C linker.

```sh
cargo build --release          # corrode and corrode-view for this machine
cargo test --workspace          # render tests need a graphics adapter
scripts/build-web.sh           # browser viewer, into dist/web
scripts/build-js.sh            # JavaScript library, into dist/js
```

The Android APK is built with [cargo-apk](https://crates.io/crates/cargo-apk)
and needs the Android SDK and NDK:

```sh
cargo apk build -p corrode-view --lib
```

## Layout

| Crate | Purpose |
|---|---|
| `crates/corrode-core` | Engine: scene, glTF and USD import, preview and reference renderers, EXR writer, time. No windowing. |
| `crates/corrode-film` | Film layer: projects, sets and shots, the shot grammar and framing solver, queries, filmbacks, storyboard panels, shot lists, comparing with references. |
| `crates/corrode-cli` | The `corrode` command and its tool server. Every command accepts `--json`. |
| `crates/corrode-view` | Viewer and player for desktop, Android and the browser. |
| `crates/corrode-3d` | The library for other programs, in Rust and JavaScript. |

## Tests

Render tests draw small scenes on the real graphics device and compare pixels
with hand-calculated values and with stored pictures in
`crates/corrode-core/tests/golden`. Without a graphics adapter they are
skipped with a note; set `CORRODE_REQUIRE_GPU=1` to make that a failure. After
an intended change to how things look, rewrite the stored pictures with
`CORRODE_UPDATE_GOLDEN=1 cargo test` and check them by eye before committing.

## The documentation site

```sh
cargo run -p corrode-cli -- docs-site --output target/docs-site
mdbook build target/docs-site                # into target/docs-site/book
```

A change to the pages or the commands publishes it when it reaches `main`.
The tests check that every command line in the pages is one `corrode` takes.

## Releasing

1. Set `version` in `Cargo.toml` and commit.
2. Tag the commit `v<version>` and push the tag.

The release workflow builds every target, writes checksums and publishes a
GitHub release.

The crates go to crates.io with `cargo publish --workspace`; add `--dry-run` to
check them first. A version published there can never be replaced.

To sign the Android APK with your own key, add two repository secrets:

- `ANDROID_KEYSTORE_BASE64`: the keystore file, base64 encoded.
- `ANDROID_KEYSTORE_PASSWORD`: its password.

Without them the release carries a debug-signed APK named
`corrode-view-debug.apk`, which installs but cannot be updated in place by a
properly signed build later.

## Licence

[MIT](https://github.com/djynnius/corrode-3d/blob/main/LICENSE).
