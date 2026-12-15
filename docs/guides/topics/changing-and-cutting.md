# Changing a project, and checking that it cuts

```sh
corrode patch film.json --ops '[{"op": "replace",
    "path": "/sets/diner/lights/@key/candela", "value": 900}]' --render stills/
corrode animatic film.json -o frames/ --shot 1C       # only that shot again
corrode continuity film.json                          # will the scenes cut?
```

- `patch` applies a JSON Patch (RFC 6902: add, remove, replace, move, copy,
  test) from `--ops`, a file, or standard input. A step into a list can be
  `@` and an id (`/sets/diner/objects/@cup`) as well as a number. All of
  it is applied or none; a project that would not be sound is left as it
  was. It reports which shots the change touches, which are new or gone,
  whether shots moved in time, and any shot that can no longer be filmed.
  `--render` makes a still of each touched shot; `--dry-run` writes
  nothing. `animatic --shot` then renders only those shots' frames again.
- `continuity` checks each scene. It finds the line of action between the
  two people a scene is about (the scene's `line`, or its first shot of
  two people), says which side each camera is on, and reports cameras
  that cross it, singles whose eyelines will not meet, things that cross
  the picture one way and then the other, and things or people that are
  not where, or in the pose, the shot before left them. `--strict` makes
  a finding a failure.
