# Assemblies

An assembly is a file beside its parts (`gearbox.assembly.json`) that lists
the parts and the mates holding them together.

## In the app

- **Start one** with "Assembly" in the tab row (or "New assembly" in the
  menu). It opens in its own tab; saved assemblies open like parts.
- **Add parts** with "Add part…". The first is fixed in place (the pin icon);
  each further one is set down beside the others.
- **Mate two parts** by clicking a face or edge on one, then on the other. A
  card offers the mates that make sense, best guess first: two round edges
  give Concentric, two flat faces give Face to face, Flush or a Distance, and
  so on. A round edge stands for the centre line of its hole or shaft.
- **The panel** lists parts and mates, each removable, and says whether the
  assembly is fully held or how many ways it can still move. Mates that
  cannot be met are shown in red and nothing is forced.
- Undo steps back through added parts and mates. Parts are read from their
  files when the assembly opens; edit a part in its own tab, save it, and
  reopen the assembly to see the change.

Not there yet: dragging parts by hand, picking corners as points, editing a
mate's value after making it, an interference check, and the assistant
working in assemblies.

## The file

```json
{
  "parts": [
    {"id": "plate", "file": "plate.sprocky.json", "fixed": true},
    {"id": "pin", "file": "pin.sprocky.json", "position": [0, 0, 30]}
  ],
  "mates": [
    {"id": "in the hole", "type": "concentric",
     "a": {"part": 0, "place": {"type": "axis", "at": [20, 15, 0], "direction": [0, 0, 1]}},
     "b": {"part": 1, "place": {"type": "axis", "at": [0, 0, 0], "direction": [0, 0, 1]}}},
    {"id": "shoulder down", "type": "coincident",
     "a": {"part": 0, "place": {"type": "plane", "at": [0, 0, 10], "normal": [0, 0, 1]}},
     "b": {"part": 1, "place": {"type": "plane", "at": [0, 0, 0], "normal": [0, 0, -1]}}}
  ]
}
```

## Parts

Each has an `id`, the part `file` (relative to the assembly), a `position`
and a `rotation` (a quaternion `[w, x, y, z]`). A `fixed` part stays put and
the others are moved to it; with none marked, the first is treated as fixed.
The same file can appear more than once.

## Places

A mate joins a place on one part to a place on another, each given in its
own part's coordinates. `part` is the part's position in the list.

| `type` | Fields | What it is |
|---|---|---|
| `point` | `at` | A corner, or the centre of a hole's rim |
| `axis` | `at`, `direction` | A straight edge, or the centre line of a hole or shaft |
| `plane` | `at`, `normal` | A flat face; the normal points out of the material |

## Mates

| `type` | Between | Effect |
|---|---|---|
| `coincident` | point–point, point–axis, point–plane, axis–axis, axis–plane, plane–plane | They meet. Two faces meet face to face; `"flip": true` makes them flush instead. |
| `concentric` | axis–axis | One line: a shaft in a hole |
| `parallel` | any two with a direction | Same direction (an edge and a face: the edge lies along the face) |
| `perpendicular` | any two with a direction | At right angles |
| `distance` | any two | `value` mm apart; two faces or two axes are also kept parallel |
| `angle` | any two with a direction | `value` degrees between their directions |

## Solving

`sprocky assemble gearbox.assembly.json` moves the free parts, as little as it
can, until every mate holds, writes their new places back, and prints:

```json
{"solved": true, "freedom": 1, "unmet": [], "invalid": []}
```

`freedom` counts the ways parts can still move (0 = fully held; a pin in a
hole with its shoulder seated has 1, because it can spin). `unmet` lists mates
that could not be satisfied with how far off each is; `invalid` lists mates
that make no sense for the places they join. When mates conflict, nothing is
forced and the file is left unchanged.

## Mechanisms

An assembly that can still move is a mechanism. A **drive** says what sets it in
motion, and playing it moves that part a little at a time while every other
part follows by its mates.

```json
"drive": {"part": 1, "at": [0, 0, 0], "direction": [0, 0, 1], "from": 0, "to": 360}
```

`part` is the part that is moved; `at` and `direction` are an axis in that
part's own coordinates. It is turned about the axis (degrees), or slid along it
(mm) with `"slide": true`. `from` and `to` are counted from where the parts are
saved, which is where the motion starts. The file always keeps that starting
position, wherever the motion has been played to.

In the app: click a round edge (or a straight one) on the part that drives the
mechanism and choose **Turn** or **Slide** on the *Motion* tab of the bar. Then play it, drag
the slider, or set the range. A range of whole turns loops; any other range
runs there and back. Where the mechanism binds it turns back, and if it cannot
move at all it says which mate holds it.

### Parts that move each other by touching

Mates place parts; they do not know that gear teeth push each other. Two mates
carry motion across instead. Both join the two axes the parts turn about (or
slide along), and hold only while the mechanism moves:

| Mate | Fields | Meaning |
|---|---|---|
| `gear` | `ratio` | For each turn of `a`, `b` makes `ratio` turns about its own axis. Negative when they turn opposite ways, as two gears in mesh do. For gears: teeth of `a` / teeth of `b`. Also belts and chains (positive). |
| `screw` | `lead` | For each turn of `a` (relative to `b`), `b` slides `lead` mm along its axis. Also a rack and pinion: `lead` is then the pinion's pitch circumference. |

Turns are counted about each part's own axis, wherever that axis is carried, so
a planet on a carrier or a cycloidal disc on its eccentric is a `gear` mate
too: a disc with N lobes in N + 1 ring pins turns -1/N for each turn of the
input shaft.

The motion is what the mates say, not what the shapes would do: a 10:1 gear
mate turns 10:1 even between gears whose teeth would not mesh. **Check for
collisions** runs the whole motion and lists the parts that run into each other
and where, which is what catches that.

### Exploded view

The exploded view pulls the parts apart to show how the assembly goes together.
Each part leaves the one it is mated to along the mate between them: off the
face it sits on, or out along a shared axis, and parts further down the chain
go further. It is a way of looking, with a slider and a button that plays it;
nothing in the file changes.

### For agents

`assemble` takes `drive`, gear and screw mates, `move_to` (leave it at one
point of the motion, so that `look` shows it), `sweep` (run the whole motion,
report collisions and binding) and `explode`.
