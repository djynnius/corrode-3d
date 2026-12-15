# The camera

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
