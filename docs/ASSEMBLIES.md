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
