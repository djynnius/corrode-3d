# The reference renderer

```sh
corrode render scene.glb -o still.png --renderer reference --samples 512
corrode render scene.glb -o still.exr --renderer reference --passes
corrode shot film.json 1A -o 1A.png --renderer reference --motion-blur
```

`--renderer reference` path traces the picture. It shows what the preview
leaves out: light bouncing between surfaces, shadows from every light,
glowing surfaces lighting the scene as area lights do, and reflections of
the scene in itself. Depth of field comes from the same lens. On direct
light the two renderers agree to within a few percent, which is tested.

- `--samples` is the number of paths of light through each pixel (256 by
  default): more is less noisy and slower. `--max-seconds` stops early and
  keeps what there is; the report says how many samples were reached.
- `--bounces` limits how many times light bounces (8 by default; 0 is
  direct light only).
- `--seed`: the same scene, seed and sample count give the same picture,
  byte for byte, on the same graphics device.
- `--motion-blur`, for `shot`, blurs whatever moves while the shutter is
  open, camera included, using the project's shutter angle. The reference
  renderer averages the light itself; the preview averages finished
  pictures, which is the same except where something moving is bright
  enough to clip.
- An output ending in `.exr` holds scene light instead of a display picture:
  linear ACEScg, as exposed by the camera and before any tone curve, as
  16-bit floats (`--exr-bits 32` for 32-bit), with the colour space
  recorded in the file. `--passes` adds depth along the camera's axis in
  metres (`Z`, 1e10 where there is nothing), normals in the world (`N.X`,
  `N.Y`, `N.Z`), base colour (`albedo.R`, `.G`, `.B`) and the numbers of the
  object and material seen (`id.object`, `id.material`, -1 for nothing).

In the viewer, press R, click or tap to switch renderers; the reference
picture builds up while you watch.

It runs in an ordinary fragment shader with the scene held in textures, so
it needs nothing a browser or a phone does not have. Where the graphics
device has ray tracing of its own (through Vulkan, Direct3D 12 or Metal) that
finds what each ray hits instead, and the pictures agree; `corrode doctor`
says whether it is used, and `CORRODE_RAY_TRACING=off` does without.
