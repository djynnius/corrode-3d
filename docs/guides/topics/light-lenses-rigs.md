# Daylight, lamps, lenses and rigs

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
