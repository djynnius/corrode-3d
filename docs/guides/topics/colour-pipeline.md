# Panoramas, named lamps and the colour pipeline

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
