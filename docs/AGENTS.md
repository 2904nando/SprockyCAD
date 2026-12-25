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

#### Constrained sketches

Instead of `profiles`, a sketch can carry `geometry`: rough points and curves
plus the relations and dimensions that pin them down. The solver moves the
points to satisfy them, and the closed regions become the profiles.

```json
{"id":"s","type":"sketch","plane":"xy","geometry":{
 "points":[{"id":1,"at":[1,-1]},{"id":2,"at":[37,2]},{"id":3,"at":[42,28]},{"id":4,"at":[-2,33]}],
 "curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},
           {"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":1}],
 "constraints":[{"id":1,"type":"coincident","a":1,"b":0},
                {"id":2,"type":"horizontal","line":1},{"id":3,"type":"vertical","line":2},
                {"id":4,"type":"horizontal","line":3},{"id":5,"type":"vertical","line":4},
                {"id":6,"type":"distance","a":1,"b":2,"value":40},
                {"id":7,"type":"distance","a":2,"b":3,"value":30}]}}
```

- Point `0` is the origin and always exists. Do not define it.
- Curves: `line` (`a`, `b`), `circle` (`center`, `radius`), `arc` (`center`,
  `start`, `end`, counter-clockwise), `spline` (`points`: ids it passes
  through, in order; repeat the first at the end to close it), `ellipse`
  (`center`, `major`, `minor`: the ends of its two half-axes). Add `"construction":true` for a helper
  curve that is not part of the outline.
- Relations and dimensions, with exactly the fields each takes (besides `id`
  and `type`). `a`, `b` and `point` are point ids unless noted; `line` is a
  line's curve id; `circle` is the curve id of a circle or an arc.

  | `type` | Fields |
  |---|---|
  | `coincident`, `horizontal_points`, `vertical_points` | `a`, `b` |
  | `fixed` | `point` |
  | `horizontal`, `vertical` | `line` |
  | `parallel`, `perpendicular`, `equal_length` | `a`, `b` (both lines) |
  | `equal_radius` | `a`, `b` (both circles or arcs) |
  | `point_on_line`, `midpoint` | `point`, `line` |
  | `point_on_circle` | `point`, `circle` |
  | `tangent` | `line`, `circle` |
  | `symmetric` | `a`, `b`, `line` (the points mirror each other across it) |
  | `distance`, `horizontal_distance`, `vertical_distance` | `a`, `b`, `value` |
  | `point_line_distance` | `point`, `line`, `value` |
  | `radius`, `diameter` | `circle`, `value` |
  | `angle` | `a`, `b` (both lines), `value` in degrees |

  Example: `{"id":8,"type":"diameter","circle":5,"value":12}`.
- A `tangent` between a line and an arc that share an end point makes them
  meet smoothly there, which is how slots and rounded corners are built.
- Any constraint may carry `"label":[dx,dy]`: where the app draws a
  dimension's value, relative to the middle of what it measures. The solver
  ignores it and agents can leave it out.

The response to adding or updating such a sketch includes a `sketch` report:
`status` (`fully_defined`, `under_defined`, `over_defined`), `dof` (how many
degrees of freedom are left; aim for 0) and the points still free to move.
Conflicting constraints are refused with the error `sketch_over_defined`.
Extruding a sketch with no closed outline fails with `no_profile`.

### `extrude`

```json
{"id":"hole","type":"extrude","sketch":"s2","op":"cut",
 "extent":{"type":"through_all"},"reverse":false}
```

- `op`: `add` (default; creates the body or joins it), `cut`, `intersect`.
- `extent` may also be `{"type":"up_to","point":[x,y,z],"normal":[x,y,z]}`: stop at
  that plane (a flat face, say). The direction is found automatically.
- `extent`: `{"type":"blind","distance":d}`, `{"type":"symmetric","distance":d}`,
  `{"type":"through_all"}`, `{"type":"through_all_both"}`. The through-all
  extents are for `cut` and `intersect`.
- Direction is along the plane normal. Set `reverse` to go the other way.

### `revolve` and `shell`

```json
{"id":"tube","type":"revolve","sketch":"s","angle":360}
{"id":"tray","type":"shell","thickness":2,"open":[[20,15,20]]}
```

`revolve` turns the sketch about its one centerline (a construction line),
or about `"axis":[[x1,y1],[x2,y2]]` in sketch coordinates. `angle` is in
degrees; `op` and `reverse` work as for `extrude`. `shell` hollows the body;
each entry of `open` is a point on a face to remove.

### Patterns, mirror, sweep and loft

```json
{"id":"row","type":"linear_pattern","feature":"hole","direction":[1,0,0],"spacing":20,"count":5}
{"id":"ring","type":"circular_pattern","feature":"boss","origin":[0,0,0],"axis":[0,0,1],"count":4,"angle":360}
{"id":"far","type":"mirror","feature":"hole","point":[0,0,0],"normal":[0,1,0]}
{"id":"rail","type":"sweep","profile":"shape","path":"path"}
{"id":"horn","type":"loft","sketches":["a","b"],"ruled":false}
```

Patterns and mirrors repeat what an earlier `extrude` or `revolve` did
(`count` includes the original) and follow it when it changes. A sweep's
`path` sketch must be given as `geometry`: one chain of lines and arcs. Each
loft sketch holds exactly one outline; put them on different planes, for
example `"plane":{"offset":{"plane":"xy","distance":30}}`.

### `hole`

```json
{"id":"mount","type":"hole","plane":{"offset":{"plane":"xy","distance":12}},
 "centers":[[10,10],[50,10]],"diameter":5.5,"counterbore":{"diameter":10,"depth":5.7}}
{"id":"flat head","type":"hole","plane":"xy","centers":[[30,20]],"diameter":4.5,
 "depth":8,"countersink":{"diameter":9.4,"angle":90},"reverse":true}
```

Drills one hole at each of `centers` (in the plane's coordinates), going
against the plane's normal; `"reverse":true` drills along it instead. Put the
plane on the face being drilled. Without `depth` the hole goes right through.
`counterbore` (`diameter`, `depth`) or `countersink` (`diameter`, `angle`,
90 if left out) shapes the top; use one or neither. Prefer this to sketching
circles and cutting them when the holes are for screws.

### `fillet` and `chamfer`

```json
{"id":"round","type":"fillet","radius":5,"edges":[[0,0,6],[60,0,6]]}
{"id":"bevel","type":"chamfer","distance":1,"edges":[[20,10,12]]}
```

Each entry of `edges` is any point lying on the edge meant (its middle, for
a straight edge). A point on no edge fails with `edge_not_found`; a size the
geometry cannot take fails with `fillet_failed` or `chamfer_failed`.

If an earlier feature is changed later and an edge moves, the fillet or
chamfer follows it where it is clear which edge was meant, and the stored
point is updated (the response's `rebuild.reattached` counts these). The same
holds for a shell's open faces.

## Current limits

- One body per part. Added material must touch the body, and a cut may not
  split it in two.
- Volumes of bodies with spline or ellipse outlines, sweeps or lofts are
  checked against a fine triangulation and are good to about one part in a
  thousand; everything else is exact.
