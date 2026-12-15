# corrode 3D

![The six shots of the example film](images/diner.jpg)

**A light 3D renderer for planning films, directed by AI agents rather than by
clicking in an editor.** Describe a shot the way a film crew would ("medium
close-up of MARA over JOE's shoulder, push in 40 cm") and Corrode works out the
exact camera, says what is in the picture, in focus and lit, and renders it.

* **New here?** Start with [Getting started](getting-started.md), then
  [block a scene from nothing](tutorials/block-a-scene.md).
* **Have storyboards, a shot list or a film to work from?** See
  [from a storyboard to shots](tutorials/from-a-storyboard.md).
* **Building an agent?** Read [agents and the tool server](topics/agents.md)
  and the [tools](reference/tools.md), or give it
  [llms.txt](llms.txt).
* **Writing a program?** There is [a library](topics/library.md) for Rust and
  JavaScript.
* **Looking something up?** Each command has a page under *Commands*, and
  every field of a project is in the [project format](reference/project-format.md).

<a href="viewer/index.html">Try the viewer in your browser</a>: it plays the
film above. It needs WebGPU, which current Chrome and Edge have.

Corrode is one program with no editor, no AI model inside it and no account.
It runs without a display. It is young: read
[what it does, and does not do yet](topics/limits.md). It is open source under
the MIT licence, at [github.com/djynnius/corrode-3d](https://github.com/djynnius/corrode-3d).
