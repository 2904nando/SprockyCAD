# SprockyCAD

An open-source parametric 3D CAD, built to be fast on ordinary hardware and to
be driven by AI agents as easily as by people. GPL-3.0-or-later.

**Status: milestone 1.** The headless core works: sketch profiles, extrude,
extruded cut, incremental rebuild, undo/redo, save/open, STL and STEP export,
PNG snapshots. There is no window yet.

## Try it

```
cargo build --release
cd examples
../target/release/sprocky run bracket.json
```

This writes `bracket.stl`, `bracket.step`, `bracket.png` and
`bracket.sprocky.json`. The first build downloads a prebuilt Open CASCADE 8.0.2
(about 21 MB). Needs Rust and a C++17 compiler.

For an interactive session, run `sprocky serve` and send one JSON command per
line. See [docs/AGENTS.md](docs/AGENTS.md).

## Layout

| Crate | What it holds |
|---|---|
| `sprocky-core` | Document model, commands, validation, rebuild engine. No kernel or UI dependency. |
| `sprocky-occt` | The Open CASCADE backend, behind the `Kernel` trait. |
| `sprocky-cli` | The `sprocky` binary: `run` and `serve`. |

## Design rules

1. **One command layer.** Every change is a serializable `Command` applied by
   `Engine::apply`. The GUI will send the same commands the agents do.
2. **Atomic commands.** A command that fails leaves the model untouched and
   returns a structured error with a hint.
3. **Measured feedback.** Every response carries volume, area, centre of mass,
   bounding box and face count.
4. **Recompute only what changed.** Each feature's result is cached under a
   key covering it and everything before it.
5. **The kernel is replaceable.** Only `sprocky-occt` knows about OCCT.

## Roadmap

1. ~~Core, kernel, agent path, STL~~ (this milestone)
2. Window and viewport (wgpu + egui), selection
3. Sketch solver: constraints, dimensions, drag
4. More features: revolve, fillet, chamfer, up-to-surface, draft, thin
5. Stable face and edge references across edits
6. Assemblies and mates
7. MCP server on top of the command layer
