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

Android: download `corrode-view.apk` from the
[latest release](https://github.com/djynnius/corrode-3d/releases/latest).

Then check that the machine can render:

```sh
corrode doctor
```

## Use

Render a still of a glTF file (`.glb` or `.gltf`) or a USD file (`.usd`,
`.usda`, `.usdc` or `.usdz`):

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

### USD files

USD files are read without the USD library, wherever a glTF file is: by
`render`, `inspect` and the viewer, and as an object's `file` on a set.

- Sublayers, references, payloads, inherits, specializes and variants are put
  together as USD says, across text, binary and zipped files.
- Meshes (with face groups, holes and dented faces), the simple shapes, point
  instancers, transforms of every kind, cameras, lights and dome lights come
  across, at the scene's first moment, with its units and up axis.
- `UsdPreviewSurface` materials come with their PNG and JPEG textures.

Not read: animation, skeletons, curves and points, volumes, MaterialX and
other shader networks, tiled (UDIM) textures, and value clips.
Subdivision surfaces are shown as their cage. Lights with a size become
points of the same strength, taking USD's unit of brightness to be the
candela per square metre, so lights set by eye in another program may need
their exposure changed. Files are never written. Each thing left out is
listed as a warning.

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
- `move`: push-in, pull-out, truck, pedestal, pan, tilt, arc and crane,
  with a distance or angle, a start, a duration and an easing; `follow`,
  which travels with the subject; and `rack-focus`, which shifts focus
  `to` another object.
- `camera` places the camera by hand instead, and `action` moves objects of
  the set during the shot; both take keyframes with linear, step, smooth or
  bezier easing.
- An `action` may give a `path` instead: points to pass through at a
  `speed` in metres a second, setting off at `start_s` and taking `ease_s`
  to get going and to stop. The object faces the way it goes.
- A figure has a `pose`, on the set or in a shot's `action`: standing,
  sitting, seated-at-table, walking, running, crouching, kneeling or lying.
  On a path a figure walks, or runs above 2.5 m/s, with its legs in step
  with the ground. Shot sizes follow the body: a medium close-up of someone
  sitting still cuts at the chest.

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
`--video` joins them into a film file and needs `ffmpeg`. `--motion-blur`
blurs what moves by the shutter angle.

### Changing a project, and checking that it cuts

```sh
corrode patch film.json --ops '[{"op": "replace",
    "path": "/sets/diner/lights/@key/candela", "value": 900}]' --render stills/
corrode animatic film.json -o frames/ --shot 1C       # only that shot again
corrode continuity film.json                          # will the scenes cut?
```

- `patch` applies a JSON Patch (RFC 6902: add, remove, replace, move, copy,
  test) from `--ops`, a file, or standard input. A step into a list can be
  `@` and an id (`/sets/diner/objects/@cup`) as well as a number. All of
  it is applied or none; a project that would not be sound is left as it
  was. It reports which shots the change touches, which are new or gone,
  whether shots moved in time, and any shot that can no longer be filmed.
  `--render` makes a still of each touched shot; `--dry-run` writes
  nothing. `animatic --shot` then renders only those shots' frames again.
- `continuity` checks each scene. It finds the line of action between the
  two people a scene is about (the scene's `line`, or its first shot of
  two people), says which side each camera is on, and reports cameras
  that cross it, singles whose eyelines will not meet, things that cross
  the picture one way and then the other, and things or people that are
  not where, or in the pose, the shot before left them. `--strict` makes
  a finding a failure.

### Daylight, lamps, lenses and rigs

```sh
corrode sun --latitude 34.05 --longitude=-118.25 \
    --date 2026-09-15 --time 17:40 --utc-offset=-7
```

- **Sun and sky.** A set's `surroundings` may have a `sun` with a
  `latitude`, `longitude`, `date`, `time` and `utc_offset` (or an
  `azimuth_deg` and `elevation_deg` outright), and `north_deg` to say which
  way north is on the set. Corrode puts a sun where it would be, as strong
  and as warm as it would be under a clear sky, with sky and ground light
  to match. The position is good to a few hundredths of a degree and is
  tested against almanac values. It is in real units, so the camera needs
  an `iso` and a `t_stop`. `corrode sun` gives the same numbers without a
  project.
- **IES lamps.** A point or spot light may name an `ies` file from its
  maker. It then shines towards `aim` (straight down with none) with the
  spread and strength the file gives; `candela` sets its peak or `lumens`
  its whole output instead. Both renderers and the light meter use it.
- **Anamorphic lenses.** `camera.squeeze` (1.3, 1.5, 1.8 or 2) makes the
  lenses anamorphic: for the same focal length the picture takes in that
  many times more across, from a taller piece of the sensor, and
  out-of-focus lights are upright ovals.
- **Motion blur.** `--motion-blur` on `shot` and `animatic` blurs what
  moves while the shutter is open, camera included, by the project's
  `shutter_angle`.
- **Rigs.** A shot may have a `rig`: `tripod`, `dolly` (`track_m`), `crane`
  (`arm_m`, `base`), `handheld` (`shake`) or `drone`, each with a
  `max_speed`, `min_height` and `max_height`. The shot is then a problem
  if the rig could not do it: a tripod that travels, more track than there
  is, a move that bends or rises on a dolly, a camera beyond the crane's
  arm, a move too fast, a camera that passes through something on the way,
  or sticks standing where a table is. A handheld camera is given a small,
  repeatable unsteadiness.

### Panoramas, named lamps and the colour pipeline

```sh
corrode fixtures                                   # the lamps known by name
corrode shot film.json 1B -o 1B.png --encoding logc3 --lut show.cube
corrode shot film.json 1B -o 1B.exr --renderer reference --passes --light-passes
corrode render room.glb -o room.png --hdri studio.hdr --hdri-turn 90
```

- **HDRI lighting.** A set's `surroundings` may have an `hdri`: a Radiance
  `.hdr` panorama (`file`), twice as wide as high with the horizon along
  its middle and its middle facing -Z, with `turn_deg` to turn it,
  `strength` to scale it or `lux` to scale it so that level ground in the
  open gets that many lux, and `backdrop` to say whether the camera sees
  it. It lights the set in place of the sky and ground. The reference
  renderer picks directions for their brightness, so a sun or a soft box
  in the panorama throws shadows; the preview lights by its smooth part
  and draws it behind the set; the light meter reads it. `render --hdri`
  does the same for a glTF file.
- **Fixtures.** A light may name a `fixture` from `corrode fixtures`
  (`fresnel-1k`, `hmi-1200`, `led-panel-1x1`, `bulb-60` and others) in
  place of a `type`: it gives the type, the output, the spread and the
  colour. `cone_deg` spots or floods it (a narrower beam is stronger),
  `kelvin` gels it, `candela` or `lumens` override its output, and `dim`
  (0 to 1) turns it down. The figures are typical for each class of lamp,
  not any maker's.
- **Log encodings.** `--encoding` (or the project's `look.encoding`)
  writes pictures as a camera would record them, with no tone curve:
  `acescct`, `logc3` (ARRI LogC3 at EI 800 on Wide Gamut 3), `logc4`,
  `slog3` (on S-Gamut3.Cine) or `log3g10` (on REDWideGamutRGB). A grey
  card lands on each maker's published value.
- **Show LUTs.** `--lut` (or `look.lut`) puts every picture through a 3D
  `.cube` table after its encoding, in the CLI and the viewer: log
  encoding plus the show's LUT gives the picture the monitor on set would
  show.
- **Light and motion passes.** With the reference renderer and an `.exr`
  output, `--light-passes` adds the picture each light makes on its own
  (`light.NAME.R/G/B`) and one for the surroundings and glowing surfaces
  (`light.surroundings`); together they add up to the picture. `--passes`
  on a shot adds `motion.X` and `motion.Y`: how far each pixel's surface
  moves by the next frame, in pixels, to the right and down.

### Matching a photograph, plans and shot sheets

```sh
corrode match film.json marks.json --shot 1A --apply   # camera from a still
corrode plan film.json -o plan.svg                     # the set from above
corrode plan film.json --view front -o front.png       # or in elevation
corrode sheet film.json -o sheets/                     # a page for each shot
```

- `match` solves where a camera stood, how it was turned and its focal
  length from a few places marked on a photograph whose positions on the
  set are known: points (a floor corner, the top of a door) and lines (an
  edge of a wall). It reports how far each mark lands from where it was
  put, in pixels, and how sure the position is. `--apply` writes the
  camera into a shot; `-o` draws the marks over the picture to check.
- `plan` draws a set to scale with its objects, lights and each shot's
  camera, what it takes in and where a move takes it, as SVG or PNG, from
  the top, the front or the side.
- `sheet` makes a page for each shot: the still, lens, stop, focus, camera
  height, tilt, distance to the subject, the move and rig, the light on the
  subject, any problems, and a plan. The same numbers come back as data.

### References and shot lists

Corrode does not read meaning into pictures. It splits, attaches, measures
and compares, so that an agent's reading of them can be exact and checked.

```sh
corrode shotlist images board1.jpg board2.jpg --project film.json
corrode shotlist data shots.csv --project film.json
corrode shotlist video reference.mp4 --project film.json --scene Reel
corrode attach film.json mood.jpg --shot 1C --notes "the light"
corrode compare film.json 1C -o compare/
corrode frames reference.mp4 -o stills/ --cuts
```

- `shotlist images` finds the panels on storyboard sheets or photographed
  shot lists (PNG or JPEG): drawn frames, pasted pictures or a ruled table,
  in reading order. Drawings may run across the frames, and the sheet may
  be askew or seen at a slant: each panel is cut out, straightened, and
  becomes a shot stub with the panel as its reference. It also writes each sheet with the panels outlined
  and numbered, to check by eye. If panels are missed, `--rows` and
  `--columns` divide the sheet evenly instead.
- `shotlist data` reads a CSV or JSON table with headings such as shot,
  scene, size, angle, lens, move, description, duration and subject. Usual
  film wording is understood (MCU, WS, dolly in, crane up, 0:04). What is
  not is kept in the shot's notes and listed as a warning, never dropped
  and never guessed.
- `shotlist video` finds the cuts of a film with `ffmpeg` and makes a stub
  for each shot, as long as it runs, with a frame from its middle attached.
- A stub is a shot with no subject and no camera yet. A project may hold
  stubs: `validate` lists what each still needs, and `animatic` holds on
  the stub's panel for its length, so a storyboard cuts together before
  anything is blocked.
- `attach` adds a picture or a film (with `--time`) to a shot, a scene or
  the project. References are plain entries in the project file.
- `compare` renders a shot and writes it side by side with its reference,
  the reference laid over it (`--opacity`), and where they differ. It
  reports how well outlines line up, from about 0 to 1, which is the
  number to watch when matching a drawing. `--with` picks another of the
  shot's references or any file; `--fit contain|cover|stretch` says how a
  reference of another shape is fitted.
- `frames` takes stills from a film at `--every` so many seconds or one
  from each shot between `--cuts`, with a contact sheet carrying timecodes.

### For agents: the tool server

```sh
corrode mcp                                  # serve the commands as tools
```

`corrode mcp` speaks the Model Context Protocol over standard input and
output. Each tool is one of the commands above and returns the same JSON
report; pictures it makes come back as images, so an agent that can see
looks at its render, its comparison or the split storyboard directly. To
add it to a client that reads an `mcpServers` list:

```json
{ "mcpServers": { "corrode": { "command": "corrode", "args": ["mcp"] } } }
```

### The viewer

```sh
corrode-view film.json                       # play a project
corrode-view film.json --shot 1C --overlay 0.5
corrode-view scene.glb                       # look at a single scene
corrode-view film.json --shot 1C --snapshot view.png   # no window needed
```

The viewer plays a project through each shot's camera, in the project's
picture shape, with the shots laid out along a timeline. It never changes
the project; notes written in it are kept beside it.

| Do this | With |
|---|---|
| Play and stop | Space, or PLAY |
| Step a frame | Left and right |
| Step a shot | Up and down, or PREV and NEXT |
| Go anywhere | Click or drag on the timeline |
| Look around the set | Drag in the picture; right-drag or two fingers to slide; wheel or pinch to come closer |
| Back to the shot's camera | C, or CAM |
| Lay the shot's reference over the picture | O, or REF; `[` and `]` for how strongly |
| Preview or reference renderer | R, or RENDER |
| Write a note on this frame | N, or NOTE; Enter keeps it, Esc drops it |
| Open another project or scene | F, or OPEN; or drop a file on the window |
| Hide the bars | H |

- Notes on `film.json` are kept in `film.notes.json` and marked on the
  timeline until they are dealt with. An agent reads them with `corrode
  notes film.json` (or the `corrode_notes` tool) and marks them with
  `--done 3`. `--add "text" --shot 1C --frame 12` writes one.
- A film attached to a shot plays along with it, in the overlay or in place
  of a shot that is not blocked yet. The film's `time_s` goes with the
  middle of the shot; without one the two start together. This needs
  `ffmpeg`; without it, and in the browser and on Android, a shot's still
  references are shown instead.

- A shot that is not blocked yet shows its storyboard panel, and is brown
  on the timeline.
- The reference renderer builds its picture up while a frame is held;
  playing always uses the preview.
- `--snapshot` writes exactly what the window would show, without opening
  one, so an agent can see what a person reviewing will see.
- **Browser:** serve `dist/web` (see Building) with the project beside it
  and open `index.html?project=film.json`, or `?scene=set.glb`. Models must
  be `.glb` or `.usdz`. OPEN picks a project together with the files it
  names. Notes are kept in the browser, with a link to save them as a file.
  It needs a browser with WebGPU.
- **Android:** the app plays the example film. To play your own, put
  `project.json` with its models and references in
  `Android/data/dev.corrode.view/files/`.

### From your own program

`crates/corrode-3d` is the engine as a library, with the same scenes,
cameras, renderers and films in Rust and in JavaScript (on WebGPU, with
TypeScript types). See [its README](crates/corrode-3d/README.md).

```js
const scene = new Scene();
const ball = scene.addSphere(0.5, scene.addMaterial({ color: [0.8, 0.05, 0.05] }));
const renderer = await Renderer.open(canvas);
renderer.draw(scene, new Camera(2, 1.5, 4, 0, 0, 0));

const film = await Film.open("film.json");
renderer.drawShot(film, "1A", 30);
```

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
  open, camera included, using the project's shutter angle. The reference
  renderer averages the light itself; the preview averages finished
  pictures, which is the same except where something moving is bright
  enough to clip.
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
it needs nothing a browser or a phone does not have. Where the graphics
device has ray tracing of its own (through Vulkan, Direct3D 12 or Metal) that
finds what each ray hits instead, and the pictures agree; `corrode doctor`
says whether it is used, and `CORRODE_RAY_TRACING=off` does without.

### What the renderers do today

Both:

- Metallic-roughness materials with base colour, metallic-roughness, normal
  and emissive textures; alpha masking and blending.
- Directional, point and spot lights in lux and candela, as glTF defines them.
- Lighting worked out in ACEScg; the full ACES 1.3 output transform (RRT and
  ODT) for sRGB and Rec.709 displays, checked against OpenColorIO to within
  one 8-bit step. Khronos PBR Neutral is there as an alternative.
- Depth of field from a thin lens; blur size is tested against the lens
  formula. Anamorphic lenses blur into ovals.
- Lights shaped by IES files, tested against the file's own figures.
- Motion blur by shutter angle.
- Exposure by ISO 12232 saturation-based sensitivity.

Preview only: shadows from the brightest directional light alone, a soft sky
standing in for light from the surroundings, occlusion textures, 4x
multisampling.

Reference only: light bounced between surfaces, shadows from every light,
light from glowing surfaces (checked against the calculated light under a
glowing panel to within 1%), the sky and ground lighting the scene with
proper shadowing, EXR output and passes.

Not yet: white balance, named camera models (give the sensor size
instead), focus breathing and lens distortion (anamorphic lenses included:
no barrel distortion, flares or breathing), HDR (PQ) and P3 displays, auto-exposure, animation and
skinning (files show their rest pose), shadows from
point and spot lights in the preview, and any glTF extension beyond
`KHR_lights_punctual` and `KHR_materials_emissive_strength`.

Known limits of the viewer: it has been checked by drawing its window to a
picture on a software renderer, and its browser build by loading a project
in headless Chromium, which cannot show WebGPU pictures. It has not yet
been tried by hand on a desktop screen, a phone or a visible browser, so
how dragging and pinching feel is untested. A phone browser shows no
keyboard for notes, and the one on Android has not been tried on a device.
There is no WebGL2 fallback.

Known limits of working from references: the panel finder was tried on
twenty pictures from Wikimedia Commons: scanned and photographed boards,
pencil and ink, contact sheets and walls of drawings. It found the frames
on every flat sheet that had them, but on some it also took margins or
caption boxes for panels, and photographs of drawings pinned to a wall came
out badly: parts of drawings, or other things in view, taken for panels. Look at the outlined sheet it
writes. Sides may slope by up to about 14 degrees; a sheet photographed
sideways must be turned first. The outline measure in `compare` says whether edges fall
in the same places; it does not know what the edges are of. Cut detection
is `ffmpeg`'s, and misses dissolves.

Known limits of directing: figures are jointed boxes in eight fixed poses,
with no hands, head turns or blends between poses, and a stride keeps step
only along a `path` (with `position` keys it is held mid-stride). A
following camera keeps its offset and does not re-aim. Continuity looks at
where cameras, things and poses are; it does not know where anyone is
looking, so an eyeline is judged by which side of the line the camera is
on, and it does not check heights of eyelines, costume or time of day.
`patch` reports a shot as touched when anything on its set changed,
whether or not that thing is in the picture.

Known limits of daylight, lamps and rigs: the sky is a clear one only (no
cloud, haze or overcast), lit evenly from blue above to ground below
rather than brighter round the sun, and the sun is not drawn as a disc. An
IES lamp's spread is taken as the same all the way round its axis, so a
lamp that throws further one way than another is averaged; only type C
files are read; and a set can use four different files. Rig checks follow
the camera, not the whole machine: a dolly's track is straight and level,
a crane is an arm of one length from a pivot, and things on the set are
checked where they are at the start of the shot. The camera match assumes
square pixels and a lens with no distortion, centred on the picture.

Known limits of light and colour: a panorama must be a Radiance `.hdr`
file (not EXR), is kept no wider than 2048 pixels, and can be turned but
not tipped. The preview lights from nine harmonics of it: no shadows from
it, sharp reflections of it are blurred, and a strong sun in it can leave
the far side of things a little too dark; the reference renderer has none
of these. Its backdrop is not blurred by depth of field. Fixtures are
points of light with typical figures: soft lamps do not yet throw soft
shadows. Log encodings are the published curves and primaries with no
camera noise or highlight clipping. Show LUTs are 3D tables only (no 1D
or shaper tables), blended between eight entries rather than four, and
motion-blurred previews average pictures after the LUT. Motion vectors
take each thing to move in one piece with its place on the set, so a
walking figure's limbs are not followed, and are for the first moment of
the shutter. Light passes cost a whole render each.

Known limits of the reference renderer: there is no denoiser, so bright
reflections off metal onto other surfaces stay grainy for a long time;
every surface is treated as two-sided; textures always repeat, and all of a
scene's images are resized to one size; passes are taken through the middle
of each pixel, without smoothing; the animatic uses the preview renderer. It has been timed only on a software
graphics device (about 0.4 s a sample at 1920x1080). Ray tracing by the device
has been tested there too, where it is slower and so left off; how much quicker
it is on a graphics card has not been measured. The viewer's switch has not yet
been tried on a real screen.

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
| `crates/corrode-cli` | Package `corrode`: the `corrode` command and its tool server. Every command accepts `--json`. |
| `crates/corrode-view` | Viewer and player for desktop, Android and the browser. |
| `crates/corrode-3d` | The library for other programs, in Rust and JavaScript. |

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

The crates are ready for crates.io but are not on it yet. `cargo package
--workspace` checks them all; `cargo publish --workspace` would publish them.

To sign the Android APK with your own key, add two repository secrets:

- `ANDROID_KEYSTORE_BASE64`: the keystore file, base64 encoded.
- `ANDROID_KEYSTORE_PASSWORD`: its password.

Without them the release carries a debug-signed APK named
`corrode-view-debug.apk`, which installs but cannot be updated in place by a
properly signed build later.

## Licence

[MIT](LICENSE).
