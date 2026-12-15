# Projects and shots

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

![Shot 1C of the example: over JOE's shoulder to MARA](../images/1C.jpg)

`corrode shot` reports the camera's position and lens, the shot size
achieved, depth of field and whether the subject is inside it, the light
falling on the subject in lux with its key-to-fill ratio and how many stops
that is from what the camera is set for, and for every object how much of it
is in the picture and how much of that is hidden. If the shot cannot be
filmed as described (the camera would be inside a wall, something stands in
the way, the lens cannot give that size from there) it says why and exits
with an error. `corrode validate` does the same for the whole project.

Every field is on the [project format](../reference/project-format.md) page.

`corrode animatic` writes every frame in order with the shot, lens, timecode
and frame number on it. Shots where nothing moves are rendered once.
`--video` joins them into a film file and needs `ffmpeg`. `--motion-blur`
blurs what moves by the shutter angle.
