# Drawings and drafting

A drawing is a sheet of paper in the computer: views of a part or an assembly,
dimensions, notes and a title block, or lines you draw on it yourself. It is a
file of its own in the project, `<name>.drawing.json`, beside the parts and
assemblies it shows.

## In the app

**+ › New drawing** in the tab bar gives a sheet: with a saved part or assembly
on screen, its standard views; otherwise blank. Right-click a part in the
project list for **New drawing of this**.

### Putting parts on the sheet

- **Drag a part** from the project list onto the sheet. Its front view lands
  where you let go.
- Or **Add part** in the bar, choose the file, and click where the front view
  goes.
- The pointer then goes on to **project** more views from it: move away from
  the view across or up for a side view, lined up with it, or out on a diagonal
  for the isometric, and click. Esc when you have the ones you want.
  **Projected** starts the same thing later from any selected view.
- **Standard** lays out front, top, right and isometric in one go, at the
  largest usual scale that fits the sheet.

Views are laid out in **first angle** (ISO, as used in Brazil and Europe): the
view below the front is the top, the view to its right is the left side.
Switch **Views laid** in the panel to third angle (ANSI) and it is the other
way round.

Dragging a view moves it; when it is nearly level with another view, or
straight above or below one, it falls into line with it and a dashed line shows
which. Hold Alt to put it anywhere.

### The Drawing tab

| Button | What it does |
|---|---|
| Add part | Put a part or assembly of the project on the sheet |
| Projected | More views of the selected view's part, lined up with it |
| Standard | Front, top, right and isometric views in one go |
| Section | A view cut through the middle of the part; what it cuts is hatched. Which way it looks and how deep it cuts are set in the panel on the left |
| Detail | Click a spot in a view, move out to take in as much as you want, then click where the detail goes. It is drawn at twice the scale and lettered on the view it came from |
| Break | Leave out a stretch of a long part: click in a view where the stretch begins and where it ends. Dimensions across the break still read the full size. "Make whole again" is in the panel |
| Auxiliary | Look square at a slanted face: click its edge in a view, then how far out the new view goes. It is turned to line up with the view it came from |
| Select | Drag a view, a dimension, a note or a balloon to move it; Delete removes it |
| Dimension | Click two corners, then where the size goes: beside them for a level or upright size, along them for an aligned one. Click a circle for its diameter |
| Angle | Click the corner, a point on each side, then where the arc goes |
| Note | Click, type, Enter |
| Balloon | On a view of an assembly: click a part, then where its number goes |
| Parts list | A table of the assembly's parts, numbered to match the balloons. Parts of the same name are one row, counted |
| PDF, DXF, SVG | Write the sheet out |

The panel on the left holds the sheet size (A4 to A0, letter, upright or not),
the title block, and each view's direction, scale, hidden lines, section depth,
how far it is **turned** on the sheet and, for an assembly, how far it is
pulled apart.

### Dimensions that follow the part

A dimension placed on a corner, a circle or the outline of a round face holds
on to that piece of the part. When the part is saved again, with a new length
or a hole somewhere else, the views are drawn again and the dimension moves
and reads the new size. The panel says "Follows the part when it changes" for
a selected dimension that does.

Every time a part changes, each dimension is checked against it, so that none
is left quietly showing the wrong thing:

- If only sizes changed, each dimension stays on its own edge. Nothing to do.
- If the shape changed (a hole added, a fillet removed) but the edge a
  dimension was on is still exactly where it was, it stays on it. Nothing to do.
- If the shape changed **and** the edge moved, the dimension follows the edge
  that looks like the one it was on and gets an orange **?**. Select it: if it
  measures what you meant, press **It is right**; if not, delete it and place
  it again.
- If what it measured is gone, it gets a red **!** and stands where it last
  was.

The sheet says how many dimensions are in doubt, `sprocky drawing` prints the
same when it writes a file out, and the assistant is told which ones.

Select a dimension to give it words before the size (**2×**), a **tolerance**
above and below (equal ones read ±0.1, unequal +0.2/-0.1) and a **fit** or note
after it (H7).

From a terminal, `sprocky drawing bracket.drawing.json bracket.pdf` writes a
saved drawing out (`.pdf`, `.dxf`, `.svg` or `.png`), with its views drawn from
the parts as they are now. That makes drawings something a build script can
keep up to date.

## Drafting

The **Draft** tab draws straight onto the sheet, with no 3D part behind it:
line, rectangle, circle, arc and text, in four line types (outline, thin,
hidden, centre). Points snap to the ends and middles of lines, the centres and
quadrants of circles, and a 5 mm grid, and a line that is nearly level or
upright becomes exactly so.

- **Exact sizes.** While a line, circle or rectangle is being pulled out, type
  a number and press Enter: the length of the line, the diameter of the circle,
  or `40x25` for the rectangle. Select anything drawn to change its numbers in
  the panel: ends, length and angle of a line, centre and diameter of a circle.
- **Relations.** What you draw stays the way you drew it: ends put on ends
  stay joined, a line drawn level stays level, a rectangle stays a rectangle
  when you drag its corner. **Relate** adds more: level, upright, parallel,
  square, equal, tangent, join, on, middle, fix. Choose one, then click the
  thing or the two things it is about. From then on it holds while you drag
  and change things, the same solver as the 3D sketcher working on the sheet.
  Select something to see its relations in the panel, each with a × to let it
  go, and "keep as it is" to hold its length or size. A relation that cannot
  be true together with the others is refused, and says so.
- **Trim** cuts away the piece you click, back to where it meets the other
  lines and circles. A circle cut this way becomes an arc.
- **Offset** makes a copy of a line, circle or arc a set distance away, on the
  side you click.
- **Mirror**: click two points of the line to mirror about, then each thing to
  mirror.
- **Dimension** and **Angle** measure what you drew the same way they measure
  a view, and follow it when it moves.

A drawing can mix both: views of a part, and lines of your own on top.

## What is drawn

- **Hidden lines** are worked out from the part's surfaces: an edge behind a
  face is dashed, or left out when the view's hidden lines are off.
- **Outlines of round faces** (the sides of a cylinder, a fillet) are found for
  the direction of each view, as in the 3D view's wireframe.
- **Centre marks** go on every circle seen face on.
- **Sections** cut the model at a depth along the view's direction and hatch
  the cut at 45°. What is behind the cut face is hidden by it.
- **Scale** is one of the usual ones (1:1, 1:2, 1:5, 2:1, 5:1 and so on). The
  title block says the scale, or "as shown" when views differ, and then each
  view is captioned with its own.

## The assistant

The `drawing` tool does everything above. A typical exchange:

> Make a drawing of the bracket with the dimensions needed to make it.

1. `{"standard_views_of": "bracket"}` lays out the four views and answers with
   each view's place on the sheet, its corners as points of the model, and its
   circles (centre, radius, a point on the rim).
2. `{"dimensions": [{"view": "front", "a": [-30,0,0], "b": [30,0,0], "kind": "horizontal", "offset": -10}, ...]}`
   measures between those points. `a` and `b` are in the part's own
   coordinates, so the same two corners can be dimensioned in any view that
   shows them.
   A point given at a corner or a circle holds on to it, and follows the part.
   `"kind": "angle"` takes a third point `c`; `"plus"`, `"minus"`, `"fit"` and
   `"prefix"` add a tolerance, a fit and words before the size.
3. `{"views": [{"of": "bracket", "look": "right", "at": [100, 100], "cut": 12}]}`
   adds a section; `"detail": {"at": [x,y,z], "radius": 7}` with a larger
   `scale` makes a detail; `"broken": {"across": true, "from": 20, "to": 180}`
   leaves out a stretch of a long part.
4. `{"title": {...}, "notes": [...], "export": "bracket.pdf"}` finishes it.

For an assembly, `{"views": [{"of": "gearbox", "look": "iso", "at": [150,170], "exploded": 1}], "balloon_every_part_of": "iso", "parts_list": true}`.

Everything on the sheet is in mm from its bottom left corner. The border is
10 mm in, and the title block takes the bottom right 170 × 30 mm.

## The file

```json
{
  "sheet": {"size": "A3", "portrait": false},
  "title": {"title": "Bracket", "number": "SP-0001", "drawn_by": "", "date": "", "material": "PLA"},
  "views": [
    {"id": "front", "source": "bracket.sprocky.json", "look": "front", "at": [200, 180], "scale": 1, "hidden": true},
    {"id": "section", "source": "bracket.sprocky.json", "look": "right", "at": [100, 100], "scale": 1, "hidden": false, "cut": 12},
    {"id": "detail 1", "source": "bracket.sprocky.json", "look": "top", "at": [325, 105], "scale": 4, "hidden": true, "detail": {"at": [22, 0, -14], "radius": 7}}
  ],
  "dimensions": [{"view": "front", "a": [-30, 0, 0], "b": [30, 0, 0], "kind": "horizontal", "offset": -10}],
  "notes": [{"at": [20, 280], "text": "All dimensions in mm", "size": 3.5}],
  "draft": [{"type": "circle", "center": [210, 165], "radius": 60, "pen": "outline"}]
}
```

`source` is a path relative to the drawing's folder. `look` is one of `front`,
`back`, `top`, `bottom`, `right`, `left`, `iso`, or
`{"custom": {"toward": [x,y,z], "up": [x,y,z]}}` for any other direction, and a view can carry
`turn` (degrees on the sheet). A dimension also carries `hold`, what each of
its points follows, and `doubt` when a change of the part left it to be
checked; the program fills these in. `relations` lists what must stay true of
`draft`, by each drawn thing's place in that list:
`{"type": "parallel", "a": 0, "b": 2}`,
`{"type": "coincident", "a": {"entity": 0, "spot": "b"}, "b": {"entity": 1, "spot": "a"}}`.

## What it does not do yet

- Dimensions on the sheet measure; they do not drive. To set a drawn line to
  a length, type it while drawing or in the panel, and tick "keep as it is".
- Trimming a drawn thing lets go of its relations, and its pieces are free.
- A break is one stretch per view. Sections are one flat cut, straight across;
  no stepped or aligned sections.
- No surface finish, weld or geometric tolerance symbols.
- Hidden lines come from the display mesh, so a very fine feature on a very
  large part can lose a short piece of line. Circles in views are exported as
  short line segments (drafted circles are true circles in DXF and PDF).
- No fillet, chamfer or pattern tools on the drafting sheet.
- Text in PDF uses the reader's Helvetica; in DXF it is a TEXT entity in the
  CAD program's standard font.
