# Block a scene from nothing

Two people in a kitchen: one finds a letter, the other watches. This writes the
project by hand, so you see all there is to it. Lengths are metres, Y is up, and
a figure faces +Z until it is turned.

## The set

Save this as `kitchen.json`:

```json
{
  "corrode": 1,
  "name": "Kitchen",
  "picture": { "width": 1920, "height": 1038 },
  "camera": { "filmback": "super-35", "lens_mm": 35, "t_stop": 2.8, "iso": 800 },
  "sets": {
    "kitchen": {
      "surroundings": { "sky": [8, 9, 11], "ground": [4, 3.6, 3], "background": [1, 1, 1.2] },
      "objects": [
        { "id": "floor", "type": "floor", "size": [6, 5], "color": [0.3, 0.24, 0.18] },
        { "id": "back wall", "type": "wall", "length": 6, "height": 2.7, "position": [0, 0, -2.5], "color": [0.6, 0.58, 0.5] },
        { "id": "table", "type": "box", "size": [1.6, 0.75, 0.8], "position": [0, 0, 0], "color": [0.4, 0.26, 0.15] },
        { "id": "letter", "type": "box", "size": [0.2, 0.01, 0.12], "position": [0.1, 0.75, 0.1], "color": [0.9, 0.88, 0.8] },
        { "id": "ANNA", "type": "figure", "height": 1.7, "position": [-1.1, 0, 0.1], "rotation_deg": [0, 90, 0], "color": [0.2, 0.35, 0.4] },
        { "id": "BEN", "type": "figure", "height": 1.82, "position": [1.3, 0, -0.3], "rotation_deg": [0, -90, 0], "color": [0.5, 0.35, 0.15] }
      ],
      "lights": [
        { "id": "key", "type": "spot", "position": [1.5, 2.5, 2.4], "aim": [-1.1, 1.4, 0.1], "candela": 2200, "cone_deg": 55, "kelvin": 5600 },
        { "id": "lamp", "type": "point", "position": [0, 1.9, 0], "lumens": 900, "kelvin": 3200 }
      ]
    }
  },
  "sequences": [
    { "name": "One", "scenes": [{ "name": "1", "set": "kitchen", "shots": [
      { "id": "1A", "subject": "ANNA", "with": "BEN", "size": "full", "seconds": 3 }
    ] }] }
  ]
}
```

See it from above, then through the one camera it has:

```sh
corrode plan kitchen.json -o plan.svg
corrode shot kitchen.json 1A -o 1A.png
```

You never said where the camera goes. `full` is a size, so Corrode finds a
place that takes both people in from head to foot.

## The coverage

Add three more shots after `1A`:

```json
{ "id": "1B", "subject": "ANNA", "foreground": "BEN", "size": "medium-close-up", "seconds": 2.5 },
{ "id": "1C", "subject": "BEN", "foreground": "ANNA", "size": "medium-close-up", "seconds": 2.5 },
{ "id": "1D", "subject": "letter", "size": "insert", "angle": "high", "seconds": 2,
  "move": { "type": "push-in", "distance_m": 0.1 } }
```

`foreground` makes `1B` and `1C` over-the-shoulder shots, and picks a lens that
gives the size from there.

## Check it

```sh
corrode validate kitchen.json
corrode continuity kitchen.json
```

`validate` says whether each shot can be filmed: a camera inside a wall or a
subject hidden behind something is a problem here, not a surprise later.
`continuity` says whether the cameras stay on one side of the line between the
two people, so that the shots cut together.

![The coverage: two-shot, both overs, and the insert](../images/kitchen.jpg)

## Make it move

Have ANNA come to the table in `1A`, by giving the shot an `action`:

```json
{ "id": "1A", "subject": "ANNA", "with": "BEN", "size": "full", "seconds": 3,
  "action": [{ "object": "ANNA",
    "path": { "points": [[-2.6, 0, 1.2], [-1.1, 0, 0.1]], "speed": 1.2 } }] }
```

She walks, with her feet in step with the ground. Make the animatic:

```sh
corrode animatic kitchen.json -o frames --video kitchen.mp4
```

Next, [light it and finish a still](light-a-scene.md).
