# Where SprockyCAD could go next

Two lists: what is known to be missing from what is already there, and what
could be built next. Nothing here is promised; it is a menu. Version 0.9.0.

## Known gaps

Things that exist and stop short. Each is small next to a new feature, and
they are the first thing someone using the program for real work will meet.

### Drawings

- **Sheet dimensions measure, they do not drive.** To set a drawn line to a
  length you type it while drawing, or in the panel, and tick "keep as it is".
  Double-clicking a dimension to type the size should do the same.
- **Trim lets go of relations.** The pieces of a trimmed line or circle are
  free; they should stay joined to what they were cut against.
- **Tangent moves both things.** The solver moves everything as little as
  possible, so a circle made tangent to a line changes size a little. Usually
  one of the two is meant to stay put; the tool should ask which, or hold the
  first one clicked.
- **Projected views from a turned view** do not carry the turn over.
- **One break per view**, and sections are one flat cut: no stepped, aligned
  or half sections, and the section line is not drawn on the parent view.
- **No symbols**: surface finish, welds, geometric tolerances, datum marks.
- **No fillet, chamfer or pattern** on the drafting sheet.
- **Circles in views are exported as short line segments** to DXF and PDF, so
  a laser cutter reading a view's DXF gets polylines. Drafted circles are true.
- **Several sheets** in one drawing; a revision table.
- **Dimension to an edge**, not only to its ends: the distance between two
  parallel edges, picked as edges.

### Assemblies and motion

- Parts are found in space by their mates only; there is no way to fix a part
  where it is other than making it the first.
- Collision during a motion is checked by overlap of the solids at each step;
  thin parts moving fast between steps can be missed.
- No limits on a mate (a slider that stops at each end) and no springs.
- An assembly cannot hold another assembly.

### Modelling

- **References by position.** A fillet names its edges by a point on them. It
  follows an edit where it is clear which edge was meant, and can still lose
  one. Naming edges by what made them is the real fix.
- No named parameters: "make the wall 8" is an edit per feature.
- No STEP or STL **import**. Export only.
- No draft or rib; sweeps follow lines and arcs only, not splines.
- Sketch trim and offset do not work on splines and ellipses; no text in
  sketches.

### The assistant

- It cannot see a motion play; it reads positions and collisions as numbers.
- Web research needs the provider to allow it, and is off until switched on.
- No review step for drawings: its changes to a sheet are saved as it goes
  (undo takes them back).

### The program

- **Side by side** shows one live tab and pictures of the others, and a
  drawing that is not the live one shows only a placeholder.
- **Unsigned builds.** macOS and Windows warn on first run until a signing
  certificate is added ([SIGNING.md](SIGNING.md)).
- No first-run tour or example parts to open.
- Only parts of the app have been driven by a real mouse in testing. The
  drawing tools that have not: Detail, Section, Balloon, the Add part menu.

## What could come next

In the order agreed so far.

1. **Materials and mass.** A material per part (a short built-in list:
   plastics for printing, aluminium, steel, brass, wood), giving density,
   colour and strength. Mass, centre of mass and moments of inertia for a part
   and for an assembly; the material and mass filled into a drawing's title
   block and parts list. The assistant can answer "how heavy is it" and "will
   it balance".
2. **Loads through a motion.** With masses known: the torque a drive needs
   through its travel, the force at each joint, as a plot against the drive's
   position. Gravity, and a load applied to a part.
3. **Stress analysis** as an optional add-on: fix some faces, load others, and
   see where a part is stressed and how far it bends, as colours on the part.
   Linear, static, one part at a time to begin with.
4. **The assistant improving parts.** Feed the analysis back: "make this
   bracket lighter without letting it bend more than 0.5 mm". It changes
   dimensions, runs the analysis again and shows the trade. Later, shapes it
   grows itself (topology optimization).

Smaller things that would fit between those:

- **Named parameters** (`wall = 6`) that features and drawings refer to.
- **STEP and STL import**, so the program is useful on day one with files
  people already have.
- **Stable references**, before the modelling tools multiply.
- **Driving dimensions and symbols on drawings** (the gaps above).
- **A first-run tour** and a few example projects.
- **3MF export** with units and material, for slicers.

## Done, from earlier versions of this list

Ghost preview of the assistant's changes, saved chats, print checks, the hole
tool, measure, section view, reference planes, assemblies with mates, motion
and exploded views, drawings, installers, error reports with recovery copies,
tabs and projects.
