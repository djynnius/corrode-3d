# Light a scene and finish a still

This carries on from the kitchen of [block a scene from
nothing](block-a-scene.md). Lights are in real units, so the numbers mean what
they would on a set.

## Read the meter

```sh
corrode shot kitchen.json 1B
```

The line `Light on ANNA` gives the light falling on her in lux, how many stops
that is over or under what the camera is set for, and the ratio of key to fill.

## Use a real lamp

Rather than a spot of so many candela, name a lamp. `corrode fixtures` lists
them, and so does [this page](../reference/lamps-and-formats.md). Replace the
`key` light with:

```json
{ "id": "key", "fixture": "fresnel-1k", "position": [1.5, 2.5, 2.4], "aim": [-1.1, 1.4, 0.1], "dim": 0.4 }
```

It brings its own strength, spread and colour. Read the meter again, and turn
`dim` up or down until the stops are where you want them.

## Let in the sun

For daylight, give the set's `surroundings` a place and a time instead of a
`sky` and `ground`:

```json
"surroundings": {
  "sun": { "latitude": 51.5, "longitude": -0.12, "date": "2026-06-10", "time": "17:30", "utc_offset": 1 }
}
```

The sun is then where it would be, as strong and as warm as under a clear sky.
To see the numbers alone:

```sh
corrode sun --latitude 51.5 --longitude=-0.12 --date 2026-06-10 --time 17:30 --utc-offset 1
```

That is far brighter than the lamp: nearly seven stops over, on the meter. Set `iso` and `t_stop` as you
would outdoors.

## Finish it

The quick preview leaves out bounced light and most shadows. The reference
renderer has them:

```sh
corrode shot kitchen.json 1B -o 1B.png --renderer reference --samples 512
```

For compositing, write scene light with its passes, and the picture each lamp
makes on its own:

```sh
corrode shot kitchen.json 1B -o 1B.exr --renderer reference --passes --light-passes
```

To see it as the show's monitor would, record it as the camera does and put it
through the show's LUT:

```sh
corrode shot kitchen.json 1B -o 1B-log.png --encoding logc3 --lut show.cube
```

More on each: [lamps and daylight](../topics/light-lenses-rigs.md),
[the colour pipeline](../topics/colour-pipeline.md) and
[the reference renderer](../topics/reference-renderer.md).
