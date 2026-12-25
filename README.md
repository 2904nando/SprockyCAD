# SprockyCAD

An open-source parametric 3D CAD, built to be fast on ordinary hardware and to
be driven by AI agents as easily as by people. GPL-3.0-or-later.

**Status: early, and moving fast.** A desktop app with constraint sketching,
extrude, cut, revolve, sweep, loft, shell, fillet, chamfer and patterns, four
display styles, STL and STEP export, and a built-in AI assistant (on the
`preview/ai` channel) that builds parts while you watch and review. No
assemblies, drawings or simulation yet. See [docs/IDEAS.md](docs/IDEAS.md) for
where it could go next.

![SprockyCAD with the assistant panel](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/assistant.png)

## Install

macOS and Linux:

```
curl -fsSL https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.sh | sh
```

Windows (PowerShell):

```
irm https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.ps1 | iex
```

Both install the newest build of the `main` channel and check its checksum.

## AI

A built-in assistant (Claude, DeepSeek, OpenAI, OpenRouter, Ollama, or your own Claude Code) builds and changes parts while you watch, and nothing is kept until you approve it. Outside agents connect with `sprocky mcp`. See [docs/AI.md](docs/AI.md).

## Update and channels

```
sprocky update                     # newest build on your channel
sprocky channel                    # which channel you follow
sprocky channel preview/some-name  # follow a feature branch, and update to it
sprocky channel main               # back to main
sprocky version
```

| Channel | Rebuilt when | Use it for |
|---|---|---|
| `stable` | a version tag like `v0.2.0` is pushed | everyday use (no stable release yet) |
| `main` | every push to `main` | the latest merged work |
| `preview/<name>` | every push to the branch `preview/<name>` | trying one feature before it merges |

Builds are ready about 5 minutes after a push. `sprocky serve` looks for a
newer build at most once a day and says so on stderr; set
`SPROCKY_NO_UPDATE_CHECK=1` to turn that off.

## Try it

```
sprocky
```

opens the app. Double-click a plane (or, later, a flat face of the part) to
sketch on it, draw a closed outline, finish it, then press `E` to extrude. The reasoning behind the interface is in
[docs/DESIGN.md](docs/DESIGN.md).

Without a window:

```
cd examples
sprocky run bracket.json
```

This writes `bracket.stl`, `bracket.step`, `bracket.png` and
`bracket.sprocky.json`. For an interactive session, run `sprocky serve` and
send one JSON command per line. See [docs/AGENTS.md](docs/AGENTS.md).

## Build from source

```
cargo build --release
```

Needs Rust and a C++17 compiler. The first build downloads a prebuilt Open
CASCADE 8.0.2 (about 21 MB).

## Layout

| Crate | What it holds |
|---|---|
| `sprocky-core` | Document model, commands, sketch solver, rebuild engine. No kernel or UI dependency. |
| `sprocky-occt` | The Open CASCADE backend, behind the `Kernel` trait. |
| `sprocky-app` | The window: viewport, sketch tools, feature tree. |
| `sprocky-cli` | The `sprocky` binary: the app, `run`, `serve`, and self-update. |

## Design rules

1. **One command layer.** Every change is a serializable `Command` applied by
   `Engine::apply`. The app sends the same commands the agents do.
2. **Atomic commands.** A command that fails leaves the model untouched and
   returns a structured error with a hint.
3. **Measured feedback.** Every response carries volume, area, centre of mass,
   bounding box and face count.
4. **Recompute only what changed.** Each feature's result is cached under a
   key covering it and everything before it.
5. **The kernel is replaceable.** Only `sprocky-occt` knows about OCCT.

## Roadmap

1. ~~Core, kernel, agent path, STL~~
2. ~~Window and viewport~~
3. ~~Sketch solver: relations, dimensions, drag~~
4. Stable face and edge references; a hole tool; curved-face sketching
5. More features: revolve, fillet, chamfer, up-to-surface, draft, thin
6. Stable face and edge references across edits
7. Assemblies and mates
8. MCP server on top of the command layer
