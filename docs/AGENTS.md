# Driving SprockyCAD as an agent

SprockyCAD has one way to change a model: a **command**. The GUI, the CLI and agents
all use the same commands, so anything a person can do, an agent can do.

## Start a session

```
sprocky serve
```

Write one JSON command per line to stdin. Read one JSON response per line from
stdout. Units are millimetres.

To run a prepared list instead: `sprocky run script.json` (a JSON array of
commands; it stops at the first failure and exits non-zero).

## What comes back

```json
{"ok":true,"feature_count":4,
 "body":{"volume":11214.6,"area":3157.1,"center_of_mass":[20,15,5],
         "bbox_min":[0,0,0],"bbox_max":[40,30,10],"faces":7,"edges":15},
 "rebuild":{"recomputed":1,"reused":3,"micros":2100},
 "can_undo":true,"can_redo":false}
```

Check `body` after every step: volume, bounding box and face count tell you
whether the feature did what you meant, without rendering anything.

A failed command changes **nothing**. The response has `ok: false`, the
unchanged state, and an error:

```json
{"code":"no_effect","message":"this feature removes no material",
 "feature":"hole","hint":"check the sketch position, the extent, and 'reverse'"}
```

`code` is stable. Read `hint`, fix the command, send it again.

## Commands

| Command | Fields | Notes |
|---|---|---|
| `add` | `feature` | Appends a feature |
| `update` | `feature` | Replaces the feature with the same `id` |
| `delete` | `id` | Fails if another feature still uses it |
| `suppress` | `id`, `suppressed` | Turns a feature off or on |
| `undo`, `redo` | | |
| `state` | | Also returns every feature definition in `features` |
| `clear` | | Removes every feature |
| `open`, `save` | `path` | The native file is the feature list as JSON |
| `export` | `format` (`stl` or `step`), `path`, `tolerance` | `tolerance` is STL only, default 0.01 mm |
| `snapshot` | `path`, `view`, `size` | Writes a PNG; `view` is the direction to the camera, default `[1,-1,0.8]` |

## Features

Every feature has an `id` (leave it out to get `sketch1`, `extrude2`, ...) and
a `type`.

### `sketch`

```json
{"id":"s1","type":"sketch","plane":"xy",
 "profiles":[{"outer":{"type":"rect","min":[0,0],"max":[40,30]},
              "holes":[{"type":"circle","center":[20,15],"radius":5}]}]}
```

- `plane`: `"xy"` (Front), `"xz"` (Top), `"yz"` (Right),
  `{"offset":{"plane":"xy","distance":10}}`, or
  `{"custom":{"origin":[..],"x_axis":[..],"normal":[..]}}`.
- Plane normals: `xy` is +Z, `xz` is -Y, `yz` is +X.
- Each profile is one region: an `outer` loop and optional `holes`.
- Loop types:
  - `rect`: `min`, `max`
  - `circle`: `center`, `radius`
  - `polygon`: `points` (closes itself)
  - `spline`: `points` (smooth and closed; do not repeat the first point)
  - `path`: `start`, `segments`. Segments are `{"type":"line","to":[x,y]}`,
    `{"type":"arc","via":[x,y],"to":[x,y]}` and
    `{"type":"spline","through":[[x,y],...],"to":[x,y]}`. A path closes back
    to `start` with a straight line if it does not end there.

### `extrude`

```json
{"id":"hole","type":"extrude","sketch":"s2","op":"cut",
 "extent":{"type":"through_all"},"reverse":false}
```

- `op`: `add` (default; creates the body or joins it), `cut`, `intersect`.
- `extent`: `{"type":"blind","distance":d}`, `{"type":"symmetric","distance":d}`,
  `{"type":"through_all"}`, `{"type":"through_all_both"}`. The through-all
  extents are for `cut` and `intersect`.
- Direction is along the plane normal. Set `reverse` to go the other way.

## Current limits

- One body per part. Added material must touch the body, and a cut may not
  split it in two.
- Sketches are explicit coordinates. Constraints and dimensions arrive with
  the sketch solver.
