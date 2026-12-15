# Matching a photograph, plans and shot sheets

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
![The example set from above, with every shot's camera](../images/plan.png)

- `plan` draws a set to scale with its objects, lights and each shot's
  camera, what it takes in and where a move takes it, as SVG or PNG, from
  the top, the front or the side.
![A shot sheet](../images/sheet.jpg)

- `sheet` makes a page for each shot: the still, lens, stop, focus, camera
  height, tilt, distance to the subject, the move and rig, the light on the
  subject, any problems, and a plan. The same numbers come back as data.
