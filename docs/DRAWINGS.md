# Drawings and drafting

A drawing is a sheet of paper in the computer: views of a part or an assembly,
dimensions, notes and a title block, or lines you draw on it yourself. It is a
file of its own in the project, `<name>.drawing.json`, beside the parts and
assemblies it shows.

## In the app

**File › New drawing**, or **+ Drawing** in the tab bar. With a saved part or
assembly on screen you get its standard views straight away; otherwise a blank
sheet.

The **Drawing** tab of the bar:

| Button | What it does |
|---|---|
| Views of | Which saved part or assembly the next views show |
| Standard | Front, top, right and isometric views, at the largest usual scale that fits the sheet |
| Front, Top, Right, Iso | One more view |
| Section | A view cut through the middle of the part; what it cuts is hatched. Which way it looks and how deep it cuts are set in the panel on the left |
| Select | Drag a view, a dimension, a note or a balloon to move it; Delete removes it |
| Dimension | Click two corners, then where the size goes: beside them for a level or upright size, along them for an aligned one. Click a circle for its diameter |
| Note | Click, type, Enter |
| Balloon | On a view of an assembly: click a part, then where its number goes |
| Detail | Click a spot in a view, move out to take in as much as you want, then click where the detail goes. It is drawn at twice the scale and lettered on the view it came from |
| Parts list | A table of the assembly's parts, numbered to match the balloons. Parts of the same name are one row, counted |
| PDF, DXF, SVG | Write the sheet out |

The panel on the left holds the sheet size (A4 to A0, letter, tabloid, upright
or not), the title block, and each view's direction, scale, hidden lines,
section depth and, for an assembly, how far it is pulled apart.

Views are laid out in **first angle** (ISO, as used in Brazil and Europe): the
top view goes below the front, the right view to its left. Switch **Views
laid** to third angle (ANSI) and Standard puts them the other way round.

When a part is saved again, every drawing of it that is open draws its views
again. Renaming or moving a file from the project list keeps drawings pointing
at it.

From a terminal, `sprocky drawing bracket.drawing.json bracket.pdf` writes a
saved drawing out (`.pdf`, `.dxf`, `.svg` or `.png`), with its views drawn from
the parts as they are now. That makes drawings something a build script can
keep up to date.

## Drafting

The **Draft** tab draws straight onto the sheet, with no 3D part behind it:
line, rectangle, circle, arc and text, in four line types (outline, thin,
hidden, centre). Points snap to the ends and middles of lines, the centres and
quadrants of circles, and a 5 mm grid. The Dimension tool measures between
points you drew the same way it measures a view. A drawing can mix both: views
of a part, and lines of your own on top.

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
3. `{"views": [{"of": "bracket", "look": "right", "at": [100, 100], "cut": 12}]}`
   adds a section; `"detail": {"at": [x,y,z], "radius": 7}` with a larger
   `scale` makes a detail.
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
`back`, `top`, `bottom`, `right`, `left`, `iso`.

## What it does not do yet

- **Dimensions do not follow the part.** A dimension remembers two points of
  the model. If the part changes so that a corner moves, the views are drawn
  again but the dimension still measures between the old points, and needs
  placing again. This is the main thing to fix next.
- No tolerances, surface finish or weld symbols; no angle dimensions.
- No broken, auxiliary or aligned-section views. A section is one flat cut,
  straight across.
- Hidden lines come from the display mesh, so a very fine feature on a very
  large part can lose a short piece of line. Circles are exported as short
  line segments in views (drafted circles are true circles in DXF and PDF).
- Drafting has snaps but no constraints: the sketcher's solver is not on the
  sheet yet. There is no trim, offset or mirror there either.
- Text in PDF uses the reader's Helvetica; in DXF it is a TEXT entity in the
  CAD program's standard font.
