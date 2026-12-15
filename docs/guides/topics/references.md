# References and shot lists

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
