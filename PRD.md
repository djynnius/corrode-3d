# Corrode 3D: product requirements

Status: draft 1, 2026-12-14
Working name: Corrode 3D (binary `corrode`)

## 1. Summary

Corrode 3D is a Rust rendering engine and a thin application on top of it, built for film previsualisation. It is directed by AI agents rather than by a person clicking in an editor. An agent hands it a script breakdown, a shot list, storyboard images or reference footage, and gets back blocked shots, stills and animatics that predict what a real camera on a real set would see.

It sits where three.js sits (a small, scriptable scene and renderer) but it is native, physically grounded, and aware of film concepts: shots, lenses, filmbacks, frame rates, light units and colour pipelines.

## 2. Problem

- Blender can do previs, but it is a large general-purpose tool. It is slow to start, heavy to install, hard for an agent to drive reliably, and most of it is irrelevant to blocking a shot.
- three.js is light and scriptable, but it is a web graphics library. It has no film camera model, no physical light units by default, no reference renderer, no colour management beyond sRGB output transforms, and no notion of a shot or a cut.
- Neither gives an agent a way to check its own work without looking at pixels ("is the actor's face in frame? is the key light actually hitting them?").

## 3. Goals

1. **Light.** One static binary, no runtime dependencies, starts in well under a second.
2. **Fast.** Interactive preview on a phone-class GPU; batch renders that scale with the hardware.
3. **Accurate.** A previs frame should match the shoot in framing, depth of field, exposure, light falloff, colour and timing.
4. **Agent-first.** Every capability is reachable from a CLI, a scene file and an MCP server, with structured output. Nothing requires a GUI.
5. **Runs everywhere.** Desktop, Android, browser and headless servers from one codebase.

## 4. Non-goals

- Not a Blender clone. No mesh modelling, sculpting, UV editing, texture painting, node editors or video sequence editor.
- No authoring GUI. The app is a viewer and player; scenes are authored by agents through the API.
- No built-in AI model. Interpretation of images, video and prose is done by the driving agent. Corrode supplies the tools that make that interpretation precise and checkable (section 8).
- No final-pixel VFX rendering. The path tracer is a reference for lighting and look decisions, not a production renderer.
- No physics simulation, cloth, fluids or hair grooming in v1.

## 5. Users

- **Primary: an AI agent** (Claude Code or similar) acting for a filmmaker. It reads the script and references, writes the scene, renders, inspects and iterates.
- **Secondary: the filmmaker**, who reviews stills and animatics, opens the viewer to look around a set, and gives notes in plain language.
- **Tertiary: Rust developers** who use the engine crate on its own.

## 6. Product shape

| Piece | What it is |
|---|---|
| `corrode-core` | Engine crate: scene graph, assets, animation, cameras, lights, materials, both renderers, colour. No windowing, no I/O policy. |
| `corrode-film` | Film layer: projects, sequences, shots, the shot grammar and framing solver, camera and lens database, reference handling. |
| `corrode` (CLI) | Headless front end: render, query, validate, ingest, export. JSON in, JSON out. Also serves MCP (`corrode mcp`). |
| `corrode-view` | Viewer/player for desktop, Android and web: orbit, look through any camera, scrub the timeline, step through shots, overlay references. Read-only apart from notes. |

## 7. Requirements

Priority: **P0** needed for a first useful release, **P1** soon after, **P2** later.

### 7.1 Scene and assets

- P0 Scene graph with transforms in metres, right-handed, Y up. Units are fixed, not configurable.
- P0 Import glTF 2.0 / GLB: meshes, PBR materials, textures, skins, animations.
- P0 Built-in proxies: primitives, a posable mannequin with adjustable height and build, simple set pieces (walls, floors, doors, windows, tables, vehicles as boxes).
- P0 Text scene format: JSON with a published JSON Schema, stable IDs, diffable, safe to hand-edit and to generate.
- P1 USD import (read-only, geometry, transforms, cameras, lights).
- P1 HDRI environment lighting (EXR, HDR).
- P2 Alembic or USD animated geometry caches.

### 7.2 Cameras and lenses

- P0 Physical camera: sensor width and height in mm, focal length, focus distance, T-stop, ISO, shutter angle, frame rate.
- P0 Filmback database of real cameras and recording modes (for example full-frame, Super 35, open gate, 4:3 anamorphic), shipped as data and user-extendable.
- P0 Delivery aspect ratio with frame guides (1.33, 1.78, 1.85, 2.39 and custom).
- P0 Thin-lens depth of field that matches a depth-of-field calculator for the same lens, stop and sensor.
- P1 Anamorphic squeeze (1.3x, 1.5x, 1.8x, 2x) with oval bokeh and correct horizontal field of view.
- P1 Motion blur from shutter angle.
- P1 Camera rigs as constraints: tripod, dolly track, crane/jib, handheld noise, drone path, with physical limits (track length, arm reach, maximum speed).
- P2 Lens distortion and breathing profiles; lens sets (which focal lengths you actually own).

### 7.3 Lighting

- P0 Light types: point, spot, rectangular area, disc, sun, environment.
- P0 Photometric units: lumens, candela, lux at distance, nits; colour by Kelvin temperature and tint, or by chromaticity.
- P0 Exposure in real terms: EV from ISO, T-stop and shutter. A scene lit to a given lux reads as it would on a light meter.
- P1 IES profiles.
- P1 Sun and sky from location, date and time.
- P1 Fixture library: common film lights as presets with output and beam data.
- P2 Gels, diffusion and flags as modifiers.

### 7.4 Rendering

Two renderers share one scene, one material model and one colour pipeline.

- P0 **Preview renderer** (rasterised, real time): PBR, shadow maps, image-based lighting, depth of field, tone mapping.
- P0 **Reference renderer** (path traced, progressive): unbiased global illumination, area lights, true depth of field and motion blur. Runs in compute shaders over a software BVH so it works on every backend, including the browser.
- P0 Deterministic output: same scene, same seed, same sample count gives the same image on the same backend.
- P0 Outputs: PNG, EXR (16 and 32 bit float), image sequences.
- P1 Render passes: depth, normals, object and material IDs, motion vectors, per-light contributions.
- P1 Video output through an external `ffmpeg` if present (H.264, ProRes); no encoder is bundled.
- P1 Hardware ray tracing where the backend offers it.
- P2 Denoising for the reference renderer.

### 7.5 Colour

- P0 Scene-linear rendering in ACEScg.
- P0 Built-in ACES output transforms for Rec.709, sRGB, P3 and Rec.2020 PQ.
- P0 EXR written scene-linear with colour space metadata.
- P1 Camera log encodings for output and input (so plates and references in log can be compared correctly).
- P1 Load 3D LUTs (`.cube`) as a show look.
- P2 Read OpenColorIO configs by baking them to LUTs at load time, rather than linking the OCIO library.

### 7.6 Time and animation

- P0 Rational frame rates (24, 25, 30, 48, 60, 24000/1001, 30000/1001). No floating-point drift over long sequences.
- P0 Timecode in and out, including drop-frame.
- P0 Keyframe animation with bezier, linear and stepped interpolation on any animatable property.
- P0 Skeletal animation and skinning from glTF.
- P1 Path animation with speed in metres per second, ease in and out.
- P1 Pose library for the mannequin (standing, sitting, walking, running, seated at table and so on) and simple walk-along-path.
- P2 Retargeting imported motion onto the mannequin.

### 7.7 Film structure

- P0 Project → sequence → scene → shot. Each shot has a camera, an in and out frame, a set, and notes.
- P0 Shots reference a shared set so a change to the set updates every shot.
- P0 Animatic export: shots cut together in order at their durations, with burn-ins (shot name, lens, timecode, frame).
- P1 Shot sheet export: per shot, a still plus lens, stop, focus distance, camera height, tilt, distance to subject and a top-down diagram of camera and light positions.
- P1 Top-down and elevation plan views rendered as images or SVG.

## 8. Agent interface

This is the main product surface.

### 8.1 Ways in

- P0 **CLI** with subcommands, `--json` on everything, non-zero exit codes on failure, and errors that name the offending field and say how to fix it.
- P0 **Scene files** validated against the schema, with `corrode validate`.
- P0 **MCP server** exposing the same operations as tools, returning images as image content so a vision-capable agent sees the render directly.
- P1 **Incremental edits**: apply a JSON patch to a scene and re-render only what changed.
- P1 Rust API and a WebAssembly/JavaScript API with the same shape.

### 8.2 Shot grammar

Agents describe shots in film language. Corrode resolves the description to exact camera parameters, deterministically.

- P0 Shot sizes: extreme wide, wide, full, cowboy, medium, medium close-up, close-up, extreme close-up, insert, defined against the subject's actual proportions.
- P0 Angles and heights: eye level, high, low, overhead, dutch (degrees), shoulder, hip, ground.
- P0 Relations: single, two-shot, over-the-shoulder, point of view, profile, three-quarter, with a named subject and optional foreground subject.
- P0 Composition hints: rule-of-thirds position, headroom, lead room, screen direction.
- P0 Framing solver: given subject, shot size, lens and angle, place the camera; or given a camera position, report the shot size achieved. Reports when a request is impossible (camera would be inside a wall, lens too long for the room).
- P1 Moves: pan, tilt, dolly, truck, pedestal, push in, pull out, arc, crane, follow, rack focus, each with distance or angle, duration and easing.
- P1 180-degree line tracking per scene, with a warning when a shot crosses it.

Example input:

```json
{
  "shot": "12B",
  "subject": "MARA",
  "size": "medium-close-up",
  "angle": "low",
  "lens_mm": 35,
  "t_stop": 2.8,
  "move": { "type": "push-in", "distance_m": 1.2, "duration_s": 4 }
}
```

### 8.3 Queries (checking work without pixels)

- P0 What is in frame for a shot: each visible object, its screen-space bounds, how much of it is occluded or cropped.
- P0 Measurements: distance camera to subject, subject height in frame, depth-of-field near and far limits, whether the subject is within focus.
- P0 Exposure report: incident lux and resulting stops over or under at a point or on a subject; key-to-fill ratio.
- P1 Collision and feasibility: camera or rig intersecting geometry, track or crane limits exceeded, move speed too high.
- P1 Continuity checks between shots: screen direction, eyeline match, prop positions.

### 8.4 References and shot lists

Corrode does not interpret images itself. It makes the agent's interpretation exact and verifiable.

- P0 **Attach references** to a project, scene or shot: still images and video files, with notes.
- P0 **Shot list as images**: ingest storyboard sheets or photographed shot lists. Corrode detects and splits panel grids into individual panels, creates one shot stub per panel in reading order, and attaches each panel as that shot's reference. The agent reads any handwriting or table text and fills in the stub.
- P0 **Shot list as data**: import CSV or JSON shot lists (shot, size, angle, lens, move, description, duration).
- P0 **Compare**: render a shot and return it side by side with its reference, as an overlay at adjustable opacity, and as a difference image, so the agent can iterate towards a match.
- P1 **Video references**: extract frames at cuts or at a fixed interval (through external `ffmpeg`), detect cuts, and produce a contact sheet with timecodes. Shot durations can be taken from the reference.
- P1 **Camera match from a still**: given a reference image and a few point or line correspondences supplied by the agent (floor corners, a door frame, a known height), solve for camera position, orientation and focal length.
- P2 Camera tracking from video references.

## 9. Platforms and distribution

| Target | Backend | Notes |
|---|---|---|
| Linux, macOS, Windows | Vulkan, Metal, DX12 via `wgpu` | CLI and viewer. |
| Headless | Same, plus software Vulkan fallback | Runs with no display and, slowly, with no GPU. |
| Android | Vulkan, GLES fallback | Viewer as an APK; CLI usable under Termux. |
| Browser | WebAssembly + WebGPU | Viewer and JS API. WebGL2 fallback for the preview renderer only (P2). |

- P0 **Install script**: `curl -fsSL <url>/install.sh | sh` detects OS and architecture, downloads the matching prebuilt binary from GitHub Releases, verifies its checksum and installs to `~/.local/bin`. A PowerShell equivalent for Windows.
- P0 **GitHub Actions CI**: build and test on every push for Linux, macOS, Windows, Android and wasm; golden-image tests for both renderers.
- P0 **Android APK built in CI** and attached to each release, signed with a key held in repository secrets.
- P0 Tagged releases publish all binaries, the APK, the web build and checksums automatically.
- P1 `cargo install corrode-cli` and crates published to crates.io.

## 10. Quality targets

These are proposed targets, to be confirmed against real hardware once a prototype exists.

| Area | Target |
|---|---|
| Binary size | CLI under 25 MB; APK under 40 MB |
| Cold start | CLI to first pixel of a small scene in under 1 s on a laptop |
| Preview | 60 fps at 1080p for a 2-million-triangle set on a mid-range laptop GPU; 30 fps on a recent Android phone |
| Reference | Recognisable lighting at 1080p within 5 s on a desktop GPU; converged still within 2 minutes |
| Framing | Field of view within 0.1 degree of the filmback and lens calculation |
| Depth of field | Near and far limits within 2% of the standard thin-lens formula |
| Exposure | Within 0.1 stop of the photometric calculation for a point light on a diffuse grey card |
| Colour | Colour chart patches within Delta E 1 of the ACES reference transforms |
| Timing | Zero frame drift over a 3-hour timeline at 23.976 |
| Agreement | Preview and reference renders of a directly lit scene within 5% mean luminance |

## 11. Technical direction

- Rust, stable toolchain. `wgpu` for graphics so one renderer covers Vulkan, Metal, DX12, WebGPU and GLES.
- Shaders in WGSL.
- Minimal dependency policy: every dependency is justified; no C or C++ libraries in the default build so cross-compilation stays simple.
- Engine has no global state and no windowing dependency; the viewer is a separate crate.
- Golden-image tests and numeric tests against analytic results for every accuracy target in section 10.
- Scene format is versioned, with migrations.

## 12. Milestones

| # | Milestone | Outcome |
|---|---|---|
| M0 | Skeleton | Workspace, CI on all targets, release pipeline, install script, empty APK building in CI. |
| M1 | First frame | glTF import, preview renderer, headless still render from the CLI. |
| M2 | Physical camera and light | Filmbacks, lenses, depth of field, photometric lights, exposure, ACES output. Accuracy tests passing. Done, except named camera models, area lights and HDR displays, which wait on later milestones. |
| M3 | Shots | Project structure, shot grammar, framing solver, queries, keyframe animation, animatic export. Done, except figure poses, skeletal animation from glTF and continuity checks, which wait on later milestones. |
| M4 | Reference renderer | Path tracer on all backends, EXR, render passes. Done, except motion-vector and per-light passes, and it is not yet timed on a hardware GPU or tried in a browser or on a phone. |
| M5 | References | Reference attachment, shot list ingest from images and CSV, compare tools, video frame extraction, MCP server. Done. Camera match from a still came in M7; incremental edits by patch (P1) are not done. |
| M6 | Viewer | Desktop, Android and web viewer with timeline and reference overlay. Done, checked headless only. Notes from the viewer came in M11. |
| M7 | Depth | Rigs, anamorphic, motion blur, IES, sun and sky, shot sheets, camera match from stills. Done. The sky is clear-weather only, IES spreads are averaged round the axis, and anamorphic lenses have no distortion or flare. |
| M8 | Directing | Edit a project by JSON patch and say which shots changed; figure poses and walking along a path; follow, crane and rack-focus moves; the 180-degree line and continuity checks between shots. Done. Poses are eight fixed ones on a jointed box figure; eyelines are judged by camera side, not by where anyone looks. |
| M9 | Light and colour | HDRI environment lighting, a library of film fixtures, `.cube` show LUTs, camera log encodings, per-light and motion-vector passes. Done. Panoramas are `.hdr` only; fixtures are typical figures for classes of lamp and are point sources; motion vectors are rigid per object. |
| M10 | Pipeline and API | Read-only USD import, a public Rust API with a matching WebAssembly/JavaScript API, hardware ray tracing where the backend has it, crates ready for crates.io. Done. USD is read at its first moment, with preview materials only; the crates are packaged but not published; hardware ray tracing has not been timed on a graphics card. |
| M11 | Hardening | Notes from the viewer, video references and a file picker in the viewer, panel finding tested on photographed sheets, a first tagged release. Done but for the release. Film references need `ffmpeg`, so they show on desktop only. |

A useful first release is M0 to M3: an agent can turn a shot list into a rendered animatic.

## 13. Risks

- **Scope.** "What Blender does" is very large. Section 4 is the guard; anything added there needs to earn its place.
- **Path tracing in the browser and on phones.** Compute-shader path tracing works on WebGPU but is slow on mobile. Reference renders on those targets may need to be low resolution or delegated to a desktop or server.
- **Characters.** Previs lives on believable human blocking. A mannequin with a pose library is the v1 answer; richer character animation is the most likely pressure on scope.
- **Colour without OpenColorIO.** Built-in transforms cover the common cases; shows with custom OCIO configs need the LUT-baking path (P2).
- **Agent interpretation quality.** The shot grammar must be strict enough to be deterministic and loose enough to cover how people really describe shots. It needs testing against real shot lists early.

## 14. Decisions

- **Licence:** MIT, open source.
- **Assets at first:** built-in proxies plus imported glTF. Generated models are not in scope for now.

## 15. Open questions

1. Should the viewer allow light edits (nudging a camera) that write back to the scene file, or stay strictly read-only?
2. Is audio (dialogue or temp music on the animatic) needed in the first release?
3. Which real cameras and lens sets should the database ship with first?
