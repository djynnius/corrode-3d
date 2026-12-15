# Models: glTF and USD

Render a still of a glTF file (`.glb` or `.gltf`) or a USD file (`.usd`,
`.usda`, `.usdc` or `.usdz`):

```sh
corrode render scene.glb --output still.png
```

It looks through the first camera in the file, or frames the whole scene if
there is none, and adds a key light if the file has no lights. Anything it
assumed or left out is listed as a warning.

```sh
corrode inspect scene.glb                    # what the file holds
corrode render scene.glb -o still.png --camera "Shot 3" --width 2048 --height 858
corrode render scene.glb -o still.png --exposure 1.5 --no-shadows
corrode render --demo -o demo.png            # a small built-in scene
corrode-view scene.glb                       # look at it in a window
```

Of glTF, the extensions `KHR_lights_punctual` and
`KHR_materials_emissive_strength` are read, and files show their rest pose.

## USD

USD files are read without the USD library, wherever a glTF file is: by
`render`, `inspect` and the viewer, and as an object's `file` on a set.

- Sublayers, references, payloads, inherits, specializes and variants are put
  together as USD says, across text, binary and zipped files.
- Meshes (with face groups, holes and dented faces), the simple shapes, point
  instancers, transforms of every kind, cameras, lights and dome lights come
  across, at the scene's first moment, with its units and up axis.
- `UsdPreviewSurface` materials come with their PNG and JPEG textures.

Not read: animation, skeletons, curves and points, volumes, MaterialX and
other shader networks, tiled (UDIM) textures, and value clips.
Subdivision surfaces are shown as their cage. Lights with a size become
points of the same strength, taking USD's unit of brightness to be the
candela per square metre, so lights set by eye in another program may need
their exposure changed. Files are never written. Each thing left out is
listed as a warning.
