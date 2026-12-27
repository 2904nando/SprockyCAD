# Interface design

This is the reasoning behind the SprockyCAD window: what goes where, and the
rules new features have to follow. Read it before adding a button.

## What other CAD programs taught us

| Program | What works | What we do differently |
|---|---|---|
| SolidWorks | A calm, light window: hairline borders, no heavy fills, icon-over-name command buttons of one size, a compact tree where each feature holds its sketch, accept and cancel always at the top of the property panel, black for defined sketch geometry and blue for free | One row of commands instead of tabs, toolbars and a ribbon; only the tools for the current mode are shown. The property panel sits on the right so the tree never disappears. |
| Fusion 360 | One timeline of features, a clickable view cube | Settings sit in a fixed panel so they never cover the part. |
| Onshape | One top bar that changes with the mode; dialogs with a clear tick and cross | Same idea, kept. |
| Shapr3D | Very few visible controls; tools offered from what is selected | Relations are offered from the selection the same way. |
| Plasticity | Command search, small heads-up hints | Same idea, kept. |

## Layout

```
+------------------------------------------------------------------+
| menu name | icon-over-name tools for this mode   | undo redo find |  60 px
+-----------+----------------------------------------+-------------+
| planes    |                                  gizmo | side panel  |
| --------- |                                   fit  | title  ✓ ✗  |
| features  |              drawing area         iso  | (only while |
|  > sketch |                                normal  |  editing)   |
| 248 px    |                                  proj  | 292 px      |
+-----------+----------------------------------------+-------------+
| what the next click does                     size, volume, units |  24 px
+------------------------------------------------------------------+
```

- **Top bar.** Every button is the same size: an icon above a short name.
  Variants (centerline, centre rectangle, 3-point circle, the arcs, circular
  pattern) sit behind the small arrow beside a button, which remembers the
  last one used. Thin rules separate the groups: leave the sketch, select,
  draw, modify, dimension. On a narrow window the names are dropped.
- **Left panel.** The three origin planes, then the features in build order.
  A feature holds the sketch it was made from: the arrow opens it. Sketches
  not yet used by a feature are listed on their own. Click selects,
  double-click edits, right-click has the rest.
- **Side panel.** Appears only while something is being edited. Its first
  line is always the same: what is being edited, then a green tick to accept
  and a red cross to cancel. Groups below are separated by hairlines. The
  field you most likely came to type in already has the keyboard.
- **Drawing area.** Planes show while the part is empty, while a place for a
  sketch is being chosen, and when one is selected. Flat faces of the body
  light up under the pointer. View controls stay in the top-right corner.
- **Status bar.** Left: what the next click will do. Right: measurements of
  the part, or how well the sketch is defined.

## Rules

1. **The model gets the space.** Panels that are not in use are not shown.
2. **Show only what can be used now.** The top bar changes with the mode;
   relations and modify tools are enabled only when the selection allows them.
3. **Quiet chrome.** Light grey panels, one-pixel borders, 4 px corners, no
   shadows except on menus. The darkest things on screen are the model's
   edges and the sketch. Colour is reserved for meaning (rule 7).
4. **One size of button.** Toolbar buttons are 56 x 48, rows are 26 px,
   fields are 28 px. Nothing is sized to its text.
5. **Always say what happens next.** Every tool has a one-line hint.
6. **Everything is reachable three ways:** a visible control, a shortcut shown
   in its tooltip, and the command search (Ctrl/Cmd+K). All three read from
   one table in `app.rs`.
7. **Colour carries meaning.** Blue: can still move, selected in 3D, or the
   active tool. Black: fully defined sketch geometry. Orange: selected in a
   sketch. Green: relations, and accept. Red: errors, and cancel. Red, green
   and blue are also the X, Y and Z axes.
8. **Preview before commit.** Feature edits rebuild the model live; patterns
   show their copies before adding them. Cancel restores everything exactly.
   A command that fails changes nothing and says why in plain words.
9. **The keyboard is ready.** Opening a value box or a feature panel puts the
   cursor in the value, selected, so typing replaces it. Enter accepts.
10. **Draw only when something changed.** An idle window uses no GPU.
11. **Direct manipulation first.** Drag a point to move it, drag a dimension
    to move its value, double-click to edit, click the gizmo to turn the view.

## Sketching

A sketch goes on a plane or on a flat face of the body, or a set distance
off either ("Offset from plane" in the sketch panel). Double-click one, or
select it and press `S`. `N` looks straight at the sketch (or at a selected
face or plane); pressing it again looks from behind.

Draw tools: line, centerline, corner and centre rectangle, circle, 3-point
circle, ellipse, centerpoint, tangent and 3-point arc, polygon, slot, spline.

A spline passes through the points you click; double-click or right-click
finishes it, and clicking the first point again closes it. An ellipse is
three clicks: centre, the end of one axis, then the width. Both are shaped
afterwards by dragging their points, and can be dimensioned through them.

Clicks catch what is already there, and say so next to the pointer:

| Near | The new point |
|---|---|
| A point | Is that point |
| The middle of a line (every line shows a small marker there) | Stays at the middle |
| Anywhere else on a line, circle or arc | Stays on it |
| The right, top, left or bottom point of a circle or arc | Stays at that point of the circle |
| A corner of the part, the middle of a straight edge, the centre of a hole or round edge, or one of its four quadrant points | Is fixed there |
| Anywhere else on an edge of the part | Lands on it (but is not tied to it) |
| Level with, or straight above, another point | Lines up with it (a dashed guide shows which) |

Dragging a point onto another point merges them; dropping it on a midpoint
or a curve ties it there.

With the Select tool, dragging across empty space draws a selection box:
left to right takes what is wholly inside, right to left takes everything
the box touches.

Modify tools work on what is already drawn:

| Tool | How |
|---|---|
| Fillet | Click a corner where two lines meet (construction lines there do not count). The radius is in the side panel. The arc stays tangent and gets a radius dimension. |
| Chamfer | The same, with a straight cut. The two distances from the sharp corner become dimensions. |
| Trim (`T`) | Click the piece of a line, arc or circle to cut away. It is removed back to where it crosses other geometry, and the cut ends stay on what they were cut against. A piece that crosses nothing is deleted. |
| Mirror | Select what to mirror and a line to mirror across (a centerline in the selection is used; otherwise the last line selected). The copies stay mirrored. |
| Offset | Select curves, press Offset, type the distance; "Other side" flips it. Corners between lines stay sharp, and the copy stays that distance from the original. |
| Linear / circular pattern | Select curves, set count and spacing (or the angle to spread over) in the side panel, accept. Copies keep the size of the original. A point in the selection is the centre of a circular pattern; otherwise the origin is. |

## Features on the part

| Feature | How |
|---|---|
| Extrude, Cut | From a sketch: blind, mid plane, through all, or **up to face** (pick the flat face to stop at; the direction is found for you, and a tilted face gives a tilted end). Both open as blind with the distance box focused and its value selected; the distance starts at the last one used in the part, else 10 mm. |
| Revolve | Turns a sketch about its centerline: draw the outline and one centerline in the same sketch. Angle up to a full turn; adds or cuts. |
| Fillet, Chamfer | Click edges of the part (Shift-click adds), then the button. Type the size; click more edges to add or remove them while the panel is open. |
| Sweep | Moves the closed outline of one sketch along the chain of lines and arcs drawn in another. The outline should sit at the start of the path, square to it. The two newest sketches are used; the panel lets you swap them. |
| Loft | Joins the outlines of two or more sketches with a smooth skin, or flat sides. Draw them on planes at different heights with "Offset from plane" in the sketch panel. |
| Pattern, Mirror | Select an extrude, cut or revolve in the tree, then Pattern (linear, or circular under the arrow) or Mirror. Copies follow the original when it changes. |
| Hole | Click a flat face, then Hole. Plain, counterbored or countersunk; pick a screw size (M3 to M12) or type the diameter; right through or to a depth. Positions are X and Y on the face; "Another hole" adds more. |
| Shell | Click the face to open, then Shell. The part is hollowed, leaving walls of the thickness you type; the outside keeps its size. |

Edges light up under the pointer and take priority over the face behind
them. Edges hidden behind the part cannot be picked; turn the view.

## Dimensions

One tool does all of them. Click what to measure, move the pointer to where
the value should sit, click again, type the value.

| Picked | Gives |
|---|---|
| A line | Its length. With the pointer above or below a slanted line, the horizontal distance; beside it, the vertical distance. |
| Two points | The same three choices, between the points |
| A point and a line, or two parallel lines | The distance between them |
| Two lines that are not parallel | The angle between them |
| A circle / an arc | Diameter / radius |

They are drawn as on a drawing: extension lines, a dimension line with
arrowheads, and the value breaking the line. Values accept sums such as
`60/2`. A dimension that repeats what is already fixed is refused with an
explanation rather than added.

## Mouse and keys

| Input | Does |
|---|---|
| Drag | Orbit (in a sketch: select, or drag a point or a dimension) |
| Right-drag, middle-drag or Shift-drag | Pan |
| Wheel or pinch | Zoom toward the pointer |
| Two-finger scroll on a trackpad | Orbit, or pan with Shift. In a sketch it is the other way round. |
| `S` `E` `X` | Sketch, Extrude, Cut |
| `L` `R` `C` `A` `D` | Line, Rectangle, Circle, Arc, Dimension |
| `H` `V` `M` `T` | Horizontal, Vertical, Mirror, Trim |
| `1` `2` `3` `0` `N` | Front, Top, Right, Isometric, Normal to |
| `F` `P` `W` | Fit, switch perspective/orthographic, wireframe |
| `Esc` | Leave the tool, then clear the selection |
| `Delete` | Delete the selection |
| Ctrl/Cmd+`Enter` | Finish the sketch |
| Ctrl/Cmd+`Z`, +Shift+`Z` | Undo, redo |
| Ctrl/Cmd+`K` | Command search |

## Projects and tabs

Each open part, assembly or drawing has a tab under the toolbar; the dot
marks unsaved changes. A tab is one pill holding its name and its own ×, so it
is plain which tab a × closes. The single + after the last tab opens a short
menu: new part (Ctrl/Cmd+N), new assembly, new drawing. Opening a file uses
the current tab only if it is empty. Ctrl/Cmd+W closes a tab (asking first if
it has unsaved changes) and Ctrl+Tab moves to the next.

Drag a tab along the bar to reorder it. Drag it down into the view, or
right-click it and choose "Show side by side", to see the open tabs next to
each other. Right-click also has Close, Close others, Close all to the left
and Close all to the right; each tab with unsaved changes still asks.

A project is a folder that keeps one design together: its parts, its
assemblies, and a `.sprocky` folder with the assistant's notes, knowledge and
sessions. "New project…" (in the menu, or at the top of the left panel when
no project is open) creates one, by default under Documents/SprockyCAD; the
assistant can create one too.

"Open project folder…" in the menu shows that folder's parts above the
feature tree; clicking one opens it in a tab, and Open and Save start in that
folder. A project is just a folder of files.

"Side by side" at the right of the tab row shows up to four tabs next to
each other. The one being worked on is live and outlined; the others show how
they last looked, and a click on one makes it the live one.

A tab cannot be left while a sketch or feature panel is open, or while the
assistant is working or its changes are waiting for review.

## Measuring

There is no measure mode: whatever is selected is measured, and the result is
shown at the left of the status bar.

| Selected | Shown |
|---|---|
| A straight edge | Its length |
| A circular edge | Diameter, radius and circumference (radius and length for an arc) |
| Two straight edges | The distance between them if parallel; otherwise the angle and nearest approach |
| Two circular edges | Centre to centre |
| A face | Its area |

## References that follow the part

A fillet, chamfer or shell names its edges and faces by a point on each. When
an earlier feature changes and an edge or face moves, the feature finds it
again: the nearest one that runs (or faces) the same way, compared with the
part as it was. The stored point is updated. If two candidates are equally
near, nothing is guessed and the feature reports that its edge has gone.
Round edges that move are not followed yet, nor is "up to face".

## Section view

The section button under the view cube (or X) cuts the view open with a
plane, for parts and assemblies alike. The bar at the bottom of the view
chooses the axis the cut is square to, slides it along the part, and flips
which side is taken away. Cut material is shown in one flat colour. It only
changes what is drawn: the model is untouched, and what is hidden can still
be clicked.

## Display styles

The display button under the view cube shows the style in use. A click opens the four styles in a row to its left; the row stays until one is chosen or the button is clicked again.

There are four ways of drawing the part; the menu lists them by name too,
and `W` switches wireframe on and off.

| Style | Shows |
|---|---|
| Shaded with edges | The default |
| Shaded | Faces only |
| Hidden lines removed | Edges only, with those behind the part hidden |
| Wireframe | Edges only: those in view solid, those behind the part dashed. All of them can be picked. |

## Themes

Light is the default. The menu switches to a dark theme and the choice is
remembered. Both come from one palette table in `theme.rs`; nothing else in
the code names a colour.

## Known limits, and not designed yet

- A sketch on a face remembers where the face was. If an earlier feature
  later moves that face, the sketch stays where it is. Fixing this needs
  stable face references in the model.
- Pattern copies keep their size but their positions are not locked; add
  dimensions to pin them.
- Fillets, chamfers and up-to-face extents remember where their edges and
  faces were, in the same way.
- Not designed yet: sketching on curved faces or offset
  planes other than parallel ones, trimming splines and ellipses, and the
  assembly workspace.
- Between its points, a spline is drawn with a slightly different curve from
  the one the kernel builds; they agree at the points.
