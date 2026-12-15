# What it does, and does not do yet

What works and how it was checked, what is missing, and what has not been tried.

## The renderers

Both:

- Metallic-roughness materials with base colour, metallic-roughness, normal
  and emissive textures; alpha masking and blending.
- Directional, point and spot lights in lux and candela, as glTF defines them.
- Lighting worked out in ACEScg; the full ACES 1.3 output transform (RRT and
  ODT) for sRGB and Rec.709 displays, checked against OpenColorIO to within
  one 8-bit step. Khronos PBR Neutral is there as an alternative.
- Depth of field from a thin lens; blur size is tested against the lens
  formula. Anamorphic lenses blur into ovals.
- Lights shaped by IES files, tested against the file's own figures.
- Motion blur by shutter angle.
- Exposure by ISO 12232 saturation-based sensitivity.

Preview only: shadows from the brightest directional light alone, a soft sky
standing in for light from the surroundings, occlusion textures, 4x
multisampling.

Reference only: light bounced between surfaces, shadows from every light,
light from glowing surfaces (checked against the calculated light under a
glowing panel to within 1%), the sky and ground lighting the scene with
proper shadowing, EXR output and passes.

## Not yet

White balance, named camera models (give the sensor size
instead), focus breathing and lens distortion (anamorphic lenses included:
no barrel distortion, flares or breathing), HDR (PQ) and P3 displays, auto-exposure, animation and
skinning (files show their rest pose), shadows from
point and spot lights in the preview, and any glTF extension beyond
`KHR_lights_punctual` and `KHR_materials_emissive_strength`.

## Known limits

### The viewer

It has been checked by drawing its window to a
picture on a software renderer, and its browser build by loading a project
in headless Chromium, which cannot show WebGPU pictures. It has not yet
been tried by hand on a desktop screen, a phone or a visible browser, so
how dragging and pinching feel is untested. A phone browser shows no
keyboard for notes, and the one on Android has not been tried on a device.
There is no WebGL2 fallback.

### Working from references

The panel finder was tried on
twenty pictures from Wikimedia Commons: scanned and photographed boards,
pencil and ink, contact sheets and walls of drawings. It found the frames
on every flat sheet that had them, but on some it also took margins or
caption boxes for panels, and photographs of drawings pinned to a wall came
out badly: parts of drawings, or other things in view, taken for panels. Look at the outlined sheet it
writes. Sides may slope by up to about 14 degrees; a sheet photographed
sideways must be turned first. The outline measure in `compare` says whether edges fall
in the same places; it does not know what the edges are of. Cut detection
is `ffmpeg`'s, and misses dissolves.

### Directing

Figures are jointed boxes in eight fixed poses,
with no hands, head turns or blends between poses, and a stride keeps step
only along a `path` (with `position` keys it is held mid-stride). A
following camera keeps its offset and does not re-aim. Continuity looks at
where cameras, things and poses are; it does not know where anyone is
looking, so an eyeline is judged by which side of the line the camera is
on, and it does not check heights of eyelines, costume or time of day.
`patch` reports a shot as touched when anything on its set changed,
whether or not that thing is in the picture.

### Daylight, lamps and rigs

The sky is a clear one only (no
cloud, haze or overcast), lit evenly from blue above to ground below
rather than brighter round the sun, and the sun is not drawn as a disc. An
IES lamp's spread is taken as the same all the way round its axis, so a
lamp that throws further one way than another is averaged; only type C
files are read; and a set can use four different files. Rig checks follow
the camera, not the whole machine: a dolly's track is straight and level,
a crane is an arm of one length from a pivot, and things on the set are
checked where they are at the start of the shot. The camera match assumes
square pixels and a lens with no distortion, centred on the picture.

### Light and colour

A panorama must be a Radiance `.hdr`
file (not EXR), is kept no wider than 2048 pixels, and can be turned but
not tipped. The preview lights from nine harmonics of it: no shadows from
it, sharp reflections of it are blurred, and a strong sun in it can leave
the far side of things a little too dark; the reference renderer has none
of these. Its backdrop is not blurred by depth of field. Fixtures are
points of light with typical figures: soft lamps do not yet throw soft
shadows. Log encodings are the published curves and primaries with no
camera noise or highlight clipping. Show LUTs are 3D tables only (no 1D
or shaper tables), blended between eight entries rather than four, and
motion-blurred previews average pictures after the LUT. Motion vectors
take each thing to move in one piece with its place on the set, so a
walking figure's limbs are not followed, and are for the first moment of
the shutter. Light passes cost a whole render each.

### The reference renderer

There is no denoiser, so bright
reflections off metal onto other surfaces stay grainy for a long time;
every surface is treated as two-sided; textures always repeat, and all of a
scene's images are resized to one size; passes are taken through the middle
of each pixel, without smoothing; the animatic uses the preview renderer. It has been timed only on a software
graphics device (about 0.4 s a sample at 1920x1080). Ray tracing by the device
has been tested there too, where it is slower and so left off; how much quicker
it is on a graphics card has not been measured. The viewer's switch has not yet
been tried on a real screen.
