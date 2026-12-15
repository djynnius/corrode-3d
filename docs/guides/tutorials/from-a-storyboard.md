# From a storyboard to shots

Start from what a production already has: boards, a shot list, or a film.

## Split the boards

Photograph or scan the sheets, then:

```sh
corrode shotlist images board1.jpg board2.jpg --project film.json
```

Each panel is cut out, straightened, and becomes a shot with the panel as its
reference. If `film.json` is not there, it is made. Beside the panels, in
`references/`, is each sheet with what was found outlined and numbered, as
`board1-panels.png`. **Look at it.** If panels were missed, say how the sheet is
divided instead:

```sh
corrode shotlist images board1.jpg --project film.json --rows 3 --columns 2
```

A shot list in a spreadsheet comes in the same way, saved as CSV, and so do the
cuts of an existing film:

```sh
corrode shotlist data shots.csv --project film.json
corrode shotlist video reference.mp4 --project film.json --scene Reel
```

## See it cut together

The shots are stubs: they have a panel but no camera. They can be timed and
watched all the same, each held for its length:

```sh
corrode validate film.json
corrode animatic film.json -o frames --video boards.mp4
```

`validate` lists what each stub still needs.

## Block them one by one

Corrode does not read what is in a panel. You do, or an agent that can see
does, and writes it into the shot: who it is of, the size, the angle. Build the
set first, as in [block a scene from nothing](block-a-scene.md). Then fill the
stub in:

```json
{
  "id": "1",
  "subject": "ANNA",
  "size": "medium",
  "angle": "low",
  "thirds": "left",
  "references": [{ "file": "references/board1-01.png" }]
}
```

Put the shot next to its panel:

```sh
corrode compare film.json 1 -o compare
```

This writes the two side by side, one laid over the other, and where they
differ, with a number for how well their outlines line up. Change the shot,
compare again, and watch the number rise.

## Match a photograph

When the reference is a photograph of a real place whose sizes you know, mark a
few points on it and have the camera worked out:
see [matching a photograph](../topics/matching-plans-sheets.md).
