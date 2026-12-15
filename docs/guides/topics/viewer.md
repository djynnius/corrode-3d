# The viewer

```sh
corrode-view film.json                       # play a project
corrode-view film.json --shot 1C --overlay 0.5
corrode-view scene.glb                       # look at a single scene
corrode-view film.json --shot 1C --snapshot view.png   # no window needed
```

![The viewer on shot 1C of the example](../images/viewer.jpg)

[Try it in your browser](../viewer/index.html) with the example film. It needs
WebGPU.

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
- **Browser:** serve `dist/web` (see [Building](building.md)) with the project beside it
  and open `index.html?project=film.json`, or `?scene=set.glb`. Models must
  be `.glb` or `.usdz`. OPEN picks a project together with the files it
  names. Notes are kept in the browser, with a link to save them as a file.
  It needs a browser with WebGPU.
- **Android:** the app plays the example film. To play your own, put
  `project.json` with its models and references in
  `Android/data/dev.corrode.view/files/`.
