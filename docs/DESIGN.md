# Interface design

This is the reasoning behind the SprockyCAD window: what goes where, and the
rules new features have to follow. Read it before adding a button.

## What other CAD programs taught us

| Program | What works | What we do differently |
|---|---|---|
| SolidWorks | Feature tree on the left, sketch colours that show what is defined (blue free, black fixed), confirm/cancel in the corner of the viewport, one key for the dimension tool | Its ribbon shows every command at once and its dialogs stack up. We show only the tools for the current mode. |
| Fusion 360 | One timeline of features, a clickable view cube, tool settings in a floating panel next to the model | Settings sit in a fixed right-hand panel so they never cover the part. |
| Onshape | Sketch and feature tools share one top bar that changes with the mode; dialogs have a clear tick and cross | Same idea, kept. |
| Shapr3D | Very few visible controls; the tools offered depend on what is selected | Relations are offered from the selection the same way. |
| Plasticity | Command search (one shortcut reaches everything), dark neutral canvas, small heads-up hints | Same idea, kept. |

## Layout

```
+------------------------------------------------------------------+
| menu  name |  tools for the current mode      undo redo | search |   48 px
+-----------+----------------------------------------+-------------+
| MODEL     |                                    gizmo | inspector |
| feature   |            [ mode banner ]          fit  | (only when|
| tree      |                                     iso  | editing)  |
| 256 px    |              viewport               proj | 288 px    |
+-----------+----------------------------------------+-------------+
| hint for what to do next                     size, volume, units |   26 px
+------------------------------------------------------------------+
```

- **Top bar** holds the tools for the mode you are in: Sketch, Extrude, Cut in
  the part; Select, Line, Rectangle, Circle, Arc, Polygon, Slot, Dimension in
  a sketch. Variants of a tool (centerline, centre rectangle, 3-point circle,
  tangent and 3-point arc) sit behind the small arrow next to it, and the
  button remembers the last one used. Names are dropped for icons when the
  window is narrow; there is never a second row.
- **Left panel** lists the three origin planes, then the feature tree, which
  is the history of the part. Click selects, double-click edits (or starts a
  sketch on a plane), right-click has the rest.
- **Origin planes** are drawn in the viewport while the part is empty, while
  a plane is being chosen for a sketch, and when one is selected or pointed
  at in the list. Sketch (`S`) uses the selected plane, or asks for one.
- **Inspector** appears only while something is being edited, so the viewport
  is as wide as possible the rest of the time. In a sketch it lists every
  dimension and relation: pointing at a row lights up what it refers to,
  values can be changed in place, and the cross removes it. With geometry
  selected it shows only what touches the selection.
- **Mode banner** at the top centre of the viewport says what is being edited
  and carries Cancel and the single primary action (Finish or Done).
- **Status bar**: the left side always says what the next click will do; the
  right side shows measurements of the part or the state of the sketch.
- **View controls** stay in the top-right corner of the viewport.

## Rules

1. **The model gets the space.** Chrome takes at most 48 + 26 px of height.
   Panels that are not in use are not shown.
2. **Show only what can be used now.** The top bar changes with the mode.
   Relations are enabled only when the selection makes them possible.
3. **One primary action.** At most one filled blue button is on screen, and it
   is the one that finishes the current job.
4. **Always say what happens next.** Every tool has a one-line hint in the
   status bar.
5. **Everything is reachable three ways:** a visible control, a shortcut shown
   in its tooltip, and the command search (Ctrl/Cmd+K). All three read from
   one table in `app.rs`, so they cannot drift apart.
6. **Preview before commit.** Edits to a feature rebuild the model live;
   Cancel restores it exactly. A command that fails changes nothing and says
   why in plain words.
7. **Colour carries meaning, not decoration.** Blue: can still move, or the
   primary action. Black points (with a light ring) and white lines: fully
   defined. Amber: selected. Green: relations. Red: an error. Red, green and
   blue are also the X, Y and Z axes. (Fully defined lines would be black as
   well, as in SolidWorks, on a light background; that comes with the light
   theme.)
8. **Targets are at least 30 px tall**, with 6 px corner radius and 8 px
   spacing steps.
9. **Draw only when something changed.** The 3D scene is rendered again only
   after a camera move or a model change, so an idle window uses no GPU.
10. **Direct manipulation first.** Drag a point to move it, drag a dimension
    to put its value somewhere clearer, double-click it to type a value,
    click the gizmo to turn the view.

## Dimensions

One tool does all of them, as in SolidWorks. Click what to measure, move the
pointer to where the value should sit, click again, type the value.

| Picked | Gives |
|---|---|
| A line | Its length. With the pointer above or below a slanted line, the horizontal distance; beside it, the vertical distance. |
| Two points | The same three choices, between the points |
| A point and a line, or two parallel lines | The distance between them |
| Two lines that are not parallel | The angle between them |
| A circle / an arc | Diameter / radius |

They are drawn as on a drawing: extension lines, a dimension line with
arrowheads, and the value breaking the line. The value box accepts sums such
as `60/2` or `(40-8)*2`. A dimension that repeats what is already fixed is
refused with an explanation rather than added.

## Mouse and keys

| Input | Does |
|---|---|
| Drag | Orbit (in a sketch: select or drag a point) |
| Right-drag or middle-drag | Pan |
| Wheel or pinch | Zoom toward the pointer |
| Shift-drag | Pan |
| Two-finger scroll on a trackpad | Orbit, or pan with Shift. In a sketch it is the other way round. |
| `S` `E` `X` | Sketch, Extrude, Cut |
| `L` `R` `C` `A` `D` | Line, Rectangle, Circle, Arc, Dimension |
| `H` `V` | Horizontal, Vertical relation |
| `1` `2` `3` `0` | Front, Top, Right, Isometric |
| `F` `P` | Fit, switch perspective/orthographic |
| `Esc` | Leave the tool, then clear the selection |
| `Delete` | Delete the selection |
| Ctrl/Cmd+`Enter` | Finish the sketch |
| Ctrl/Cmd+`Z`, +Shift+`Z` | Undo, redo |
| Ctrl/Cmd+`K` | Command search |

## Not designed yet

Selecting faces and edges in 3D, sketching on a face or an offset plane,
splines, ellipses, trim, offset, mirror and fillet in sketches, a light
theme, and the assembly workspace. Each needs a section here before it is built.
