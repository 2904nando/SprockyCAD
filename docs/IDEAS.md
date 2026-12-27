# Where SprockyCAD could go next

Ideas, ordered inside each group by how much they would change the experience
for the effort. Nothing here is promised; it is a menu.

## What makes it shine: the assistant

The assistant is what no other small CAD has. These make it something people
show each other.

1. **Ghost preview.** Draw what is under review in a tint (added material
   green, removed red) over the part as it was, so a change is judged at a
   glance instead of by reading steps.
2. **Print-ready in one message.** `print_check` already measures overhang and
   bed contact for each way up. Next: wall-thickness and bridge checks, and a
   "Make printable" button that runs check → fix → check and reports the
   before and after numbers.
3. **From a photo or drawing to a part.** Pictures already reach the model.
   Add a "set the scale" step (click two points, type the distance) so
   dimensions read off a photo are real.
4. **Explain and tidy.** "Explain this part" walks the tree in plain words;
   "Tidy" renames `Extrude7` to what it is and fully defines loose sketches.
5. **Variations.** "Three versions of this bracket" built side by side as
   switchable alternatives, keep one.
6. **Parameters by name.** Named dimensions (`wall = 6`) that features refer
   to, so "make the wall 8" is one edit, by you or the assistant, and a part
   becomes a family of parts.
7. **Saved chats and a recipe.** Keep the conversation with the part; export
   the steps that were kept as a script that rebuilds it.
8. **Voice.** Hold a key, say the change. The plumbing (notes mid-build) is
   already there.

## What makes it a real CAD

1. **Stable references.** Fillets and "up to face" name edges and faces by a
   point today; an earlier edit can leave them pointing at nothing. Naming
   them by what made them is the single biggest robustness gain.
2. **Hole tool.** Counterbore, countersink and tapped-size holes from a point,
   with standard sizes.
3. **Measure.** Click two things: distance, angle, radius. Small, and used
   constantly.
4. **Section view.** Cut the view with a plane to see inside.
5. **Reference geometry.** Planes through three points or at an angle, axes,
   and patterns about any axis.
6. **Sketch depth.** Trim and offset for splines and ellipses, text, and
   projecting solid edges into the sketch as live geometry.
7. **Assemblies.** Parts as files, mates, and an exploded view. The big one;
   it wants stable references first.
8. **Drawings.** Done in 0.9.0 ([DRAWINGS.md](DRAWINGS.md)). Still to come:
   dimensions that follow the part, tolerances, broken and auxiliary views,
   and the constraint solver on the drafting sheet.

## What makes it easy to hand to people

1. **Real installers.** A signed `.app`/`.dmg` on macOS, an installer on
   Windows, an AppImage on Linux, so nobody needs a terminal.
2. **First-run tour.** Three clicks to a first part, and example parts to open.
3. **Open what people have.** STEP and STL import, so it is useful on day one.
4. **3MF export** with units, for slicers.
5. **Crash safety.** Autosave and recovery; an error report the user can read
   and choose to send.
6. **A gallery.** Parts people made, each with the prompt or steps that made
   it, opening straight in the app.

## Suggested order

Ghost preview, measure and the hole tool are each small and make every
session better. Stable references comes next because assemblies and reliable
AI edits both stand on it. Real installers before telling many people.

## Later: simulation beyond motion

Motion today is kinematic: parts go where their mates and couplings say. The steps after it, in order:

1. **Materials and mass**: a material per part (density first), giving mass, centre of gravity and inertia. Needed by everything below.
2. **Forces along the motion**: with masses and a driving torque or speed, the loads at each joint through the cycle.
3. **Stress analysis (FEA)**: a volume mesher and a linear solver as an optional add-on, not in the core build, showing stress and deflection as a heatmap on the part.
4. **The assistant in the loop**: parts are lists of commands, so the assistant can read a stress result, change a wall or add a rib, and run it again until it meets a target.
5. **Organic shapes (topology optimisation)**: the result is a mesh, not sketches and extrudes, so it needs a mesh-body feature or a way to rebuild smooth surfaces from it.
