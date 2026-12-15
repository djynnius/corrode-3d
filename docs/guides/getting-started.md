# Getting started

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.ps1 | iex
```

That gives you `corrode`, the command, and `corrode-view`, the viewer. For
Android there is the viewer alone, as an `.apk` on the
[latest release](https://github.com/djynnius/corrode-3d/releases/latest).

To move to a newer release later, or only ask whether there is one:

```sh
corrode update
corrode update --check
```

To build it yourself instead, you need [Rust](https://rustup.rs) and a C linker:

```sh
cargo install --git https://github.com/djynnius/corrode-3d corrode-cli corrode-view
```

Check that the machine can render:

```sh
corrode doctor
```

It needs a Vulkan, Metal or Direct3D 12 driver. One that works in software is
enough, so a server with no graphics card will do. To join frames into a film
or read one, it also needs [`ffmpeg`](https://ffmpeg.org).

## Your first film

Write out a small project, and see what is in it:

```sh
corrode example -o film.json
corrode validate film.json
```

It has one set, a diner, and one scene of six shots. Ask about one of them.
Nothing is rendered:

```sh
corrode shot film.json 1C
```

```text
Shot 1C (scene 1, set diner), frame 0 of 60, 01:00:05:12
Camera at [1.50, 1.71, 0.74], tilt -6.9 deg, 45.2 mm, 30.8 deg across
MARA: medium-close-up at 2.22 m, in focus
Focus 2.21 m at f/2.8: sharp from 2.10 m to 2.35 m
Light on MARA: 210 lux, +0.8 stops from metered, key to fill 1.3:1
```

Now render it, first quickly and then with light traced as it bounces:

```sh
corrode shot film.json 1C -o 1C.png
corrode shot film.json 1C -o 1C-final.png --renderer reference --samples 256
```

![Shot 1C](images/1C.jpg)

## Change something

Open `film.json` in an editor, find shot `1C`, and change `"size"` from
`"medium-close-up"` to `"close-up"`. Or have it changed for you:

```sh
corrode patch film.json --ops '[{"op": "replace", "path": "/sequences/0/scenes/0/shots/@1C/size", "value": "close-up"}]'
corrode shot film.json 1C -o 1C.png
```

The camera is worked out again for the new size.

## Watch it

```sh
corrode animatic film.json -o frames --video film.mp4
corrode-view film.json
```

The first makes a film file. The second opens the [viewer](topics/viewer.md),
where you can play the film, look around the set and leave notes.

## Next

- [Block a scene from nothing](tutorials/block-a-scene.md)
- [From a storyboard to shots](tutorials/from-a-storyboard.md)
- [Give it to an agent](topics/agents.md)
