<h1 align="center">SprockyCAD</h1>

<p align="center">
  <b>Open-source parametric 3D CAD with an assistant built in.</b><br>
  Sketch, model, assemble, set mechanisms in motion and draw them up, or describe what you need and review what the assistant builds.
</p>

<p align="center">
  <a href="https://2904nando.github.io/SprockyCAD/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="docs/AI.md">Assistant</a> ·
  <a href="docs/ASSEMBLIES.md">Assemblies</a> ·
  <a href="docs/DRAWINGS.md">Drawings</a> ·
  <a href="docs/AGENTS.md">For agents</a> ·
  <a href="docs/IDEAS.md">What's next</a>
</p>

<p align="center">
  <a href="https://github.com/2904nando/SprockyCAD/actions/workflows/build.yml"><img alt="build" src="https://github.com/2904nando/SprockyCAD/actions/workflows/build.yml/badge.svg?branch=main"></a>
  <img alt="licence GPL-3.0-or-later" src="https://img.shields.io/badge/licence-GPL--3.0--or--later-blue">
  <img alt="Windows, macOS, Linux" src="https://img.shields.io/badge/runs%20on-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-informational">
</p>

![SprockyCAD with a bracket in the 3D view and the assistant beside it](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/assistant.png)

SprockyCAD is a small native program written in Rust on the Open CASCADE
kernel. It is built around two ideas: it should be quick on ordinary hardware,
and an AI agent should be able to model with it as easily as a person can.
Everything the window does goes through one JSON command layer, and the
assistant, outside agents and scripts use that same layer.

**Status: young and moving fast.** Parts, assemblies and mechanisms work today.
Simulation is not here yet.

## What it does

### An assistant you can watch, steer and overrule

Describe a part or a change. The assistant plans it in building blocks, builds
it feature by feature in front of you, and nothing is kept until you say so.
What it added shows green and what it cut away shows red; **Keep** makes the
whole run one undo step.

![Changes under review: added material in green, cuts in red](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/review.png)

- Works with Claude, DeepSeek, OpenAI, OpenRouter, a local model through Ollama, or the Claude Code already signed in on your computer.
- Works across a whole project: it opens parts in tabs, saves them, assembles them, and keeps notes and research in the project folder.
- Paste or drop pictures and set their scale, so it can measure off a photo or a datasheet.
- With research turned on it reads the web for datasheets and standards, with any provider, and lists every page it read.
- Every session is written to the project as it happens and comes back when you reopen it.

### Assemblies that move

Join parts by clicking a face, edge or corner on each, and drag a part to move
it as far as its mates allow. Then give the mechanism a drive and play it:
every other part follows by its mates. Gear and screw mates carry
motion between parts that push each other, and a collision check runs the
whole motion and says what hits what, and where.

![A crank, rod and slider playing through a full turn](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/motion.gif)

The exploded view pulls the parts apart along their mates to show how it goes
together. Drag a part while it is apart to place it by hand.

![The same assembly opening into an exploded view](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/explode.gif)

### Drawings, and a sheet to draw on

A drawing is a sheet made from a part or an assembly. Drag a part from the
project list onto the sheet and its front view lands there; move away from it
and click to project the top, the sides and the isometric, each lined up with
it. Hidden edges are dashed and every hole gets its centre marks. Add a
**section**, which hatches what it cuts, a **detail** that shows a small area
larger, a **break** that leaves out the middle of a long part, or an
**auxiliary** view square to a slanted face.

![A drawing of the bracket: four views, a section, a detail and a title block](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/drawing.png)

**Dimensions follow the part.** Click two corners, a circle for its diameter,
or three points for an angle. Each dimension holds on to the edges it was put
on, so when the part changes the sizes on the sheet change with it. After
every change each one is checked: any that could not be followed with
certainty is marked for you to look at, so none is left quietly wrong. Give one
a tolerance, a fit, or "4×" in front. Write the sheet out as PDF, DXF, SVG or
PNG.

A drawing of an assembly can show it pulled apart, with a numbered balloon on
every part and a parts list that counts them.

![An exploded assembly with numbered balloons and a parts list](https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/partslist.png)

The **Draft** tab turns the same sheet into a drawing board: lines, rectangles,
circles, arcs and text in four line types, with snaps, sizes typed as you draw,
trim, offset and mirror, and the sketcher's constraint solver: lines stay
joined, level, parallel or tangent while you drag them. A gasket or a laser-cut plate never needs a 3D
part.

The assistant can do all of it: ask for "a drawing of the bracket with the
dimensions someone needs to make it" and it lays out the views, reads their
corners and holes, and dimensions them. More in [docs/DRAWINGS.md](docs/DRAWINGS.md).

### The modelling you expect

| | |
|---|---|
| **Sketching** | Lines, arcs, circles, slots, polygons, splines and ellipses with relations and driving dimensions. Snaps to midpoints, quadrants, centres and the solid you are sketching on. Trim, offset, mirror, patterns, fillets and chamfers. |
| **Features** | Extrude and cut (blind, mid-plane, through all, up to a face), revolve, sweep, loft, shell, hole (plain, counterbore, countersink), fillet, chamfer, linear and circular patterns, mirror. |
| **Looking** | Shaded, shaded with edges, hidden lines removed, wireframe with true outlines. Section view on parts and assemblies. Side-by-side tabs. Light and dark themes. |
| **Measuring** | Select faces or edges to read lengths, distances, angles and diameters. Every change reports volume, area and bounding box. |
| **Files** | Parts and assemblies are plain JSON you can diff and version. Export STL and STEP. |

<p>
  <img width="49%" alt="A dimensioned sketch" src="https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/sketch.png">
  <img width="49%" alt="A section view cut through a bracket" src="https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/section.png">
</p>
<p>
  <img width="49%" alt="The hole tool with a counterbore" src="https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/hole.png">
  <img width="49%" alt="The dark theme" src="https://raw.githubusercontent.com/2904nando/SprockyCAD/gh-pages/img/dark.png">
</p>

### Tools in tabs, and errors that don't cost you work

The bar along the top holds the tools in tabs: **Solid**, **Sketch** and
**View** for a part; **Assembly**, **Motion** and **View** for an assembly;
**Drawing** and **Draft** for a drawing. The panel on the left is only the tree.

Open files are tabs you can drag into a new order, drag down into the view to
see side by side, and right-click to close one, the others, or everything to
one side. One **+** starts a new part, assembly or drawing.

If the program hits an error it did not expect, it stays open with your work
in it, saves a recovery copy, and shows a report you can open as a GitHub
issue. Nothing is sent unless you submit it yourself.

## Install

Download for your computer:

| | |
|---|---|
| macOS (Apple Silicon) | [SprockyCAD-macos-apple-silicon.dmg](https://github.com/2904nando/SprockyCAD/releases/download/channel-main/SprockyCAD-macos-apple-silicon.dmg) |
| macOS (Intel) | [SprockyCAD-macos-intel.dmg](https://github.com/2904nando/SprockyCAD/releases/download/channel-main/SprockyCAD-macos-intel.dmg) |
| Windows | [SprockyCAD-windows-x64-setup.exe](https://github.com/2904nando/SprockyCAD/releases/download/channel-main/SprockyCAD-windows-x64-setup.exe) |
| Linux (x86-64) | [SprockyCAD-linux-x86_64.AppImage](https://github.com/2904nando/SprockyCAD/releases/download/channel-main/SprockyCAD-linux-x86_64.AppImage) |
| Linux (ARM) | [SprockyCAD-linux-aarch64.AppImage](https://github.com/2904nando/SprockyCAD/releases/download/channel-main/SprockyCAD-linux-aarch64.AppImage) |

Or one command in a terminal. macOS and Linux:

```
curl -fsSL https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.sh | sh
```

Windows (PowerShell):

```
irm https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.ps1 | iex
```

Both install the newest build of the `main` channel and check its checksum.
The builds are not signed yet, so macOS and Windows will ask you to confirm
the first time you open it ([why, and what it takes](docs/SIGNING.md)).

## Try it

```
sprocky
```

opens the app. Double-click a plane (or a flat face of the part) to sketch on
it, draw a closed outline, finish it, then press `E` to extrude. Or open the
assistant and say what you want. The reasoning behind the interface is in
[docs/DESIGN.md](docs/DESIGN.md).

Without a window:

```
cd examples
sprocky run bracket.json
```

writes `bracket.stl`, `bracket.step`, `bracket.png` and `bracket.sprocky.json`.
`sprocky drawing bracket.drawing.json bracket.pdf` writes a saved drawing out as
PDF, DXF, SVG or PNG.

## For agents

The same commands the app uses are open to any agent.

| Client | How |
|---|---|
| Claude Code | `claude mcp add sprocky -- sprocky mcp` |
| Claude Desktop and others | add `{"command": "sprocky", "args": ["mcp"]}` to the client's MCP servers |
| Scripts | `sprocky run part.json`, or `sprocky serve` for one JSON command per line |

With the app open, an outside agent works on what is on screen and you review
its changes the same way. See [docs/AI.md](docs/AI.md) and
[docs/AGENTS.md](docs/AGENTS.md).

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
| `main` | every push to `main` | the latest merged work |
| `preview/<name>` | every push to the branch `preview/<name>` | trying one feature before it merges |
| `stable` | a version tag is pushed | everyday use (no stable release yet) |

Builds are ready about 10 minutes after a push.

## How it got here

SprockyCAD is written by an AI (Claude) working with its maintainer, who asks
for features, tries each one on a preview channel and decides what ships.
Every feature goes out on a `preview/<name>` branch first, with its docs and
its part of the website, and is promoted to `main` once it has been tried.
The working rules are in [CLAUDE.md](CLAUDE.md).

| Version | Date | What arrived |
|---|---|---|
| first commit | 24 Dec 2026 | The core: document model, Open CASCADE kernel, JSON command layer, installers and channels |
| 0.1 – 0.2 | 24 – 25 Dec | The desktop app, the sketch constraint solver, sketch-on-face, revolve, shell, sweep, loft, patterns, splines, display styles |
| 0.3.0 | 25 Dec | The assistant: live preview, review with Keep and Discard, several providers |
| 0.4.0 | 25 Dec | Hole tool, measuring, references that follow the part when it changes |
| 0.5.0 | 25 Dec | Installers for macOS, Windows and Linux; scale for pictures |
| 0.6.0 | 26 Dec | Projects, tabs, assemblies and mates, the assistant across parts, section view |
| 0.6.1 – 0.6.3 | 26 – 27 Dec | True wireframe outlines; sessions that are never lost |
| 0.7.0 | 27 Dec | Mechanisms in motion, gear and screw mates, collision check, exploded views, tools in tabs, errors that do not close the program |
| 0.8.0 – 0.8.1 | 27 Dec | Polish: drag parts, mate by corners, place the exploded view by hand, a colour per part, rename and move files, tables in replies, web research with every provider |
| 0.9.0 | 27 Dec | Drawings: views placed by dragging and projecting, sections, details, broken and auxiliary views, dimensions that follow the part, angles and tolerances, balloons and parts lists, PDF and DXF; a 2D drafting sheet with relations, trim, offset and mirror; the assistant draws and dimensions |

## What's next

- Materials and mass properties
- Loads through a motion, then stress analysis as an optional add-on
- The assistant improving a part against that analysis
- The known gaps listed in [docs/IDEAS.md](docs/IDEAS.md)
- Signed builds: the build signs itself once a certificate is added ([docs/SIGNING.md](docs/SIGNING.md))

More in [docs/IDEAS.md](docs/IDEAS.md).

## Build from source

```
cargo build --release
```

Needs Rust and a C++17 compiler. The first build downloads a prebuilt Open
CASCADE 8.0.2 (about 21 MB).

| Crate | What it holds |
|---|---|
| `sprocky-core` | Document model, commands, sketch solver, rebuild engine, assembly solver. No kernel or UI dependency. |
| `sprocky-occt` | The Open CASCADE backend, behind the `Kernel` trait. |
| `sprocky-ai` | The tools every agent gets, the providers, and the MCP server. |
| `sprocky-app` | The window: viewport, sketch tools, feature tree, assemblies, the assistant. |
| `sprocky-cli` | The `sprocky` binary: the app, `run`, `serve`, `mcp`, and self-update. |

### Design rules

1. **One command layer.** Every change is a serializable `Command` applied by `Engine::apply`. The app sends the same commands the agents do.
2. **Atomic commands.** A command that fails leaves the model untouched and returns a structured error with a hint.
3. **Measured feedback.** Every response carries volume, area, centre of mass, bounding box and face count.
4. **Recompute only what changed.** Each feature's result is cached under a key covering it and everything before it.
5. **The kernel is replaceable.** Only `sprocky-occt` knows about Open CASCADE.

## Bugs and ideas

[Open an issue](https://github.com/2904nando/SprockyCAD/issues). If the app
shows its "Something went wrong" window, the button there fills the issue in
for you.

## Licence

GPL-3.0-or-later. Built on [Open CASCADE Technology](https://dev.opencascade.org/).
