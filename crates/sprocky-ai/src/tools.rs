//! The tools an agent has, and what each does to a part.

use serde_json::{json, Value};
use sprocky_core::{Command, Engine, Kernel};

/// The guide agents read before modelling: the command format, with examples.
pub const GUIDE: &str = include_str!("../../../docs/AGENTS.md");

/// What agents are told about how to work, whichever model they are.
pub const INSTRUCTIONS: &str = "You build and change parametric 3D parts in SprockyCAD by calling tools. \
Work the way a careful CAD user does:\n\
1. Call `guide` once before your first change, and `get_part` to see what is already there.\n\
2. Think of the part as building blocks: a base shape, then what is added to it, then what is cut from it, then details such as fillets. Call `plan` with those blocks before you build, and again if the plan changes.\n\
3. Build one block at a time with `apply`, saying which block it belongs to. Give features short names that say what they are (\"Base plate\", \"Mounting holes\"). Fully define sketches with dimensions; prefer a few simple features to one clever one.\n\
4. After each change read the result: the volume and size tell you whether it did what you meant. If a command fails, read the error and hint, fix that one thing and try again.\n\
5. The person watches the part change as you work and reviews everything before it is kept. They may edit the part or send notes while you work: follow the notes, and call `get_part` again before building on something they may have changed.\n\
6. When asked to make a part printable or to check it for 3D printing, call `print_check` first, change the part (chamfer instead of fillet under overhangs, flat base, no thin walls), and call it again to confirm the overhang went down.\n12. Work in what exists. Each message tells you what is on screen and which tabs are open. To change a part or an assembly, bring it on screen with `tabs` and change it there; never rebuild it under a new name or start a second assembly for a modification. Make something new only for a new thing, or when the person asks for another version. Close tabs you opened only to read. Leave the tab the person will want to see on screen when you finish.\n13. An assembly that is a mechanism is not done until it moves: give it a `drive`, add gear or screw mates where parts move each other by touching, then `sweep` it and fix what collides or binds before you say it works. Work out ratios from the parts themselves (tooth and lobe counts from `inspect_part`), not from memory.\n8. When a design is made of several parts (a box and its lid, a bracket and a pin), give each its own part: build the first, `save_part` it, then `new_part` for the next. Name them for what they are. When every part is saved, put them together with `assemble`: add the parts, then mate them (a shaft in a hole is concentric plus a coincident pair of faces), and check the result says every mate holds. Places are in each part's own coordinates, which you know from having built it.\n9. Understand before you ask. At the start you are given the project: its notes, its parts and assemblies, and its knowledge folder. Read what bears on the request (`inspect_part` for parts you did not build, `knowledge` for notes) and work out what the thing is and how it is meant to work from the part names, their shapes and what you know of such mechanisms. Ask the person only what cannot be found or reasonably inferred, and then one question at a time.
10. Judge the design as an engineer would. Say what a mechanism of this kind needs and compare it with what is there: missing parts or how many of each (a balanced cycloidal drive has two discs half a turn apart), counts that must agree (ring pins and disc lobes, bolt patterns on mating flanges), sizes that must agree (a shaft and its bore, an eccentric and the offset it drives), and parts that would collide. Give numbers from the parts, not impressions.
11. Keep what you learn. Formulas you used, figures from a datasheet, a decision and why it was made go into the `knowledge` folder as short notes with their sources, linked to each other, so the project carries its own reasoning.
14. A drawing is the 2D sheet a part or assembly is made from: use `drawing`, not `apply`. Start with `standard_views_of`, read the views and the corners and circles it returns, then dimension what someone needs to make the part: overall sizes, every hole's size and position, thicknesses. Put each dimension once, on the view that shows it best, clear of the outline. `look` shows the sheet; check nothing overlaps.\n\
7. When the person states something that should outlast this conversation (what the part is for, a fixed dimension, a material, how they like things done), call `remember` with it.\nUnits are millimetres and degrees. Y is up. Say briefly what you are doing as you go, and finish with a one or two sentence summary including anything you were unsure about. Do not invent dimensions the person gave you; where they gave none, choose sensible ones and say which you chose.";

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

/// The tools on offer. `look` is left out for models that cannot take pictures.
pub fn tools(with_look: bool) -> Vec<Tool> {
    let mut all = vec![
        Tool { name: "guide", description: "The SprockyCAD modelling guide: every feature and sketch command, as JSON, with examples. Read it once before making changes.", schema: json!({"type": "object", "properties": {}}) },
        Tool { name: "get_part", description: "The part as it is now: every feature in order with its full definition, plus the body's volume, size and centre of mass.", schema: json!({"type": "object", "properties": {}}) },
        Tool {
            name: "plan",
            description: "Say which building blocks you will make the part from, in the order you will build them. The person sees this as a checklist.",
            schema: json!({"type": "object", "required": ["blocks"], "properties": {"blocks": {"type": "array", "items": {"type": "object", "required": ["title"], "properties": {
                "title": {"type": "string", "description": "A few words, e.g. \"Base plate\""},
                "detail": {"type": "string", "description": "One line: shape and main dimensions"}}}}}}),
        },
        Tool {
            name: "apply",
            description: "Run modelling commands in order (add, update, delete, suppress; see the guide). Stops at the first that fails; a failed command changes nothing. Returns the result of each.",
            schema: json!({"type": "object", "required": ["commands"], "properties": {
                "block": {"type": "integer", "description": "Which block of the plan this belongs to, counting from 1"},
                "commands": {"type": "array", "items": {"type": "object", "description": "One command, e.g. {\"cmd\":\"add\",\"feature\":{...}}"}}}}),
        },
    ];
    all.push(Tool {
        name: "print_check",
        description: "How the part would 3D print (FDM) resting on each of its six sides: height, area touching the bed, and area of overhang steeper than 45° that would need support. Recommends the best way up. Use it before and after changing a part for printing.",
        schema: json!({"type": "object", "properties": {}}),
    });
    all.push(Tool {
        name: "new_project",
        description: "Create a project: a folder that holds the parts, assemblies, notes and knowledge of one design. Call it when there is no project folder yet and the work needs saving (always, for a design of several parts). Ask the person for a name first unless they have given one.",
        schema: json!({"type": "object", "required": ["name"], "properties": {"name": {"type": "string", "description": "The project's name, e.g. \"Cycloidal gearbox\""}}}),
    });
    all.push(Tool {
        name: "tabs",
        description: "What is open in the app, and control over it. With no arguments: every open tab (its name, whether it is a part or an assembly, unsaved changes, changes waiting for review, which one is on screen) and the project's files that are not open. `{\"open\":\"name\"}` brings an existing part or assembly on screen, opening its file if it has no tab. `{\"close\":\"name\"}` closes a tab that has nothing unsaved. ALWAYS open the existing part or assembly to change it; `apply`, `assemble` and `save_part` act on whatever is on screen. `{\"rename\":{\"from\":\"name\",\"to\":\"new name\"}}` renames a part or assembly of the project; write `folder/new name` to move it into a folder. Assemblies that use it are updated to find it, on disk and in open tabs.",
        schema: json!({"type": "object", "properties": {"open": {"type": "string"}, "close": {"type": "string"}, "rename": {"type": "object", "required": ["from", "to"], "properties": {"from": {"type": "string"}, "to": {"type": "string"}}}}}),
    });
    all.push(Tool {
        name: "new_part",
        description: "Start a new, empty part in its own tab, in the project folder. Use it when a design needs more than one part: one part per call, each built with `apply` and saved with `save_part`. The part you were working on stays open in its tab with its changes waiting for the person's review.",
        schema: json!({"type": "object", "required": ["name"], "properties": {"name": {"type": "string", "description": "A short name for the part, e.g. \"Base plate\". It becomes the file name."}}}),
    });
    all.push(Tool {
        name: "save_part",
        description: "Save the part on screen to the project folder. Give `name` to save it under a new name; leave it out to save where it already is.",
        schema: json!({"type": "object", "properties": {"name": {"type": "string"}}}),
    });
    all.push(Tool {
        name: "assemble",
        description: "Add parts and mates to an assembly. It works on the assembly on screen; if a part is on screen instead, it opens the project's assembly (name it with `assembly` when there are several) and only starts a new one when the project has none, or when `assembly` is a new name. To change an existing assembly, change it: do not make another. With no arguments it returns the assembly as it is. A mate joins a place on one part to a place on another, each in its own part's coordinates: {\"type\":\"point\",\"at\":[x,y,z]}, {\"type\":\"axis\",\"at\":[..],\"direction\":[..]} (a straight edge, or the centre line of a hole or shaft) or {\"type\":\"plane\",\"at\":[..],\"normal\":[..]} (a flat face; the normal points out of the material). Mate types: coincident (optional \"flip\":true for flush faces), concentric, parallel, perpendicular, distance (\"value\" mm), angle (\"value\" degrees). The first part added is fixed; the others move to satisfy the mates. The result says whether every mate holds and how many ways the parts can still move (0 = fully held). MECHANISMS: leave one way to move and say what moves it with `drive`; the other parts follow by their mates. Parts that move each other by touching need a coupling mate between the two axes they turn about: gear (\"ratio\": turns of b per turn of a, negative when they turn opposite ways as two meshed gears do; for gears it is teeth of a / teeth of b; for a cycloidal disc on its eccentric it is -1/lobes relative to the input) or screw (\"lead\": mm that b slides along its axis per turn of a; also a rack and pinion). Then check your work: `sweep` runs the whole motion and reports which parts collide and where, and whether it binds; `move_to` leaves the mechanism at one point of the motion so that `look` shows it; `explode` shows the parts pulled apart.",
        schema: json!({"type": "object", "properties": {
            "add_parts": {"type": "array", "items": {"type": "string"}, "description": "Names of saved parts in the project folder, e.g. [\"Base plate\", \"Pin\"]"},
            "mates": {"type": "array", "items": {"type": "object", "description": "{\"type\":\"concentric\",\"a\":{\"part\":\"Base plate\",\"place\":{...}},\"b\":{\"part\":\"Pin\",\"place\":{...}}}"}},
            "remove_mates": {"type": "array", "items": {"type": "string"}},
            "drive": {"type": ["object", "null"], "description": "What sets the mechanism in motion: {\"part\": name, \"at\": [x,y,z], \"direction\": [x,y,z]} is an axis in that part's own coordinates, turned about (degrees) unless \"slide\": true (mm along it). \"from\" and \"to\" give the range, counted from where the parts sit; default 0 to 360. null removes it. The driven part must not be the fixed one."},
            "move_to": {"type": "number", "description": "Leave the mechanism with its drive at this many degrees (or mm). The result gives every part's position and the collisions there."},
            "sweep": {"type": ["boolean", "integer"], "description": "true (72 positions) or a number of positions: run the drive through its whole range and report collisions and binding."},
            "explode": {"type": "number", "description": "0 (assembled) to 1: show the parts pulled apart along their mates. Only how it is shown and pictured; nothing is moved."},
            "assembly": {"type": "string", "description": "Which assembly to work on, when it is not the one on screen. A name that does not exist yet starts a new assembly of that name."},
            "save_as": {"type": "string", "description": "Save a copy under a new name. Not needed otherwise: a saved assembly is saved again after each change."}}}),
    });
    all.push(Tool {
        name: "drawing",
        description: "Make or change a 2D drawing: a sheet with views of a saved part or assembly, dimensions, notes and a title block, or lines drawn straight onto the sheet. It works on the drawing on screen; otherwise it opens the drawing named by `drawing`, or starts one of that name. With no arguments it returns the drawing as it is: every view with where it sits on the sheet, the corners (as points of the model) and circles that can be dimensioned, and anything wrong. Everything on the sheet is in mm from its bottom left corner. A drawing in a project is saved after each change.",
        schema: json!({"type": "object", "properties": {
            "drawing": {"type": "string", "description": "Which drawing, when it is not the one on screen. A new name starts a new drawing."},
            "sheet": {"type": "object", "description": "{\"size\": \"A4\"|\"A3\"|\"A2\"|\"A1\"|\"A0\"|\"letter\"|\"tabloid\", \"portrait\": false}"},
            "title": {"type": "object", "description": "The title block: {\"title\", \"number\", \"drawn_by\", \"date\", \"material\"}"},
            "standard_views_of": {"type": "string", "description": "A saved part or assembly: lays out its front, top, right and isometric views at the largest usual scale that fits."},
            "views": {"type": "array", "items": {"type": "object"}, "description": "Add a view, or change the one with the same id: {\"id\"?, \"of\": part name, \"look\": \"front\"|\"back\"|\"top\"|\"bottom\"|\"right\"|\"left\"|\"iso\", \"at\": [x, y] its middle on the sheet, \"scale\": 1, \"hidden\": true to show hidden edges dashed, \"cut\": depth in mm along the view direction for a section (null for none), \"exploded\": 0 to 1 for an assembly pulled apart, \"turn\": degrees to turn the view on the sheet, \"detail\": {\"at\": [x,y,z] a point of the part, \"radius\": mm} to show only that circle of it, at a larger scale, \"broken\": {\"across\": true, \"from\": mm, \"to\": mm} to leave out a stretch of a long part (measured in the model along the paper's across, or its up when across is false)}. For a view square to a slanted face, \"look\": {\"custom\": {\"toward\": [x,y,z] from the part to the eye, \"up\": [x,y,z]}}."},
            "remove_views": {"type": "array", "items": {"type": "string"}},
            "dimensions": {"type": "array", "items": {"type": "object"}, "description": "{\"view\": id, \"a\": [x,y,z], \"b\": [x,y,z], \"kind\": \"horizontal\"|\"vertical\"|\"aligned\"|\"diameter\"|\"radius\"|\"angle\", \"offset\": mm, and optionally \"plus\" and \"minus\" (a tolerance, both positive; equal ones read ±), \"fit\": \"H7\", \"prefix\": \"2×\"}. An angle is at `a`, between the directions to `b` and to `c`, and its offset is the radius of its arc. A point given at a corner or a circle of the part holds on to it and follows when the part changes. After a part changes shape, `dimensions_in_doubt` in the answer lists the ones to look at: \"check\" followed an edge that looks like the one it was on, \"lost\" has nothing left to measure and should be given again. The points are in the part's own coordinates: take them from the view's corners and circles. For a diameter or radius, `a` is the centre and `b` a point on the circle. The offset is how far the dimension line stands off: positive is above (horizontal) or to the right (vertical). Leave `view` out to measure between two points of the sheet itself, [x, y, 0]."},
            "clear_dimensions": {"type": "boolean", "description": "Remove the dimensions that were there; those given in the same call stay."},
            "notes": {"type": "array", "items": {"type": "object"}, "description": "{\"at\": [x, y], \"text\": \"…\", \"size\": 3.5}"},
            "draw": {"type": "array", "items": {"type": "object"}, "description": "Drawn straight onto the sheet: {\"type\":\"line\",\"a\":[x,y],\"b\":[x,y]}, {\"type\":\"circle\",\"center\":[x,y],\"radius\":r}, {\"type\":\"arc\",\"center\":[x,y],\"radius\":r,\"from\":degrees,\"to\":degrees}, {\"type\":\"text\",\"at\":[x,y],\"text\":\"…\"}. Each takes \"pen\": \"outline\"|\"thin\"|\"hidden\"|\"centre\"."},
            "relations": {"type": "array", "items": {"type": "object"}, "description": "What must stay true of what is drawn, by each thing's number `n` in `drawn_by_hand`: {\"type\": \"horizontal\"|\"vertical\", \"line\": n}, {\"type\": \"parallel\"|\"perpendicular\"|\"equal_length\", \"a\": n, \"b\": n}, {\"type\": \"equal_radius\", \"a\": n, \"b\": n}, {\"type\": \"tangent\", \"line\": n, \"circle\": n}, {\"type\": \"coincident\", \"a\": {\"entity\": n, \"spot\": \"a\"|\"b\"|\"centre\"}, \"b\": {…}}, {\"type\": \"point_on_line\"|\"midpoint\", \"point\": {…}, \"line\": n}, {\"type\": \"point_on_circle\", \"point\": {…}, \"circle\": n}, {\"type\": \"fixed\", \"point\": {…}}, {\"type\": \"length\", \"line\": n, \"value\": mm}, {\"type\": \"diameter\", \"circle\": n, \"value\": mm}. What is drawn is moved as little as possible to make them all true; ones that contradict each other are refused."},
            "clear_relations": {"type": "boolean"},
            "balloons": {"type": "array", "items": {"type": "object"}, "description": "On a view of an assembly: {\"view\": id, \"part\": index in the view's parts, \"at\": [x, y] where the number goes}"},
            "balloon_every_part_of": {"type": "string", "description": "A view of an assembly: numbers every part in it, with the balloons set around the view. Use with `parts_list`."},
            "parts_list": {"type": ["boolean", "array"], "description": "true puts the parts list of the assembly at the top right, [x, y] puts its top right corner there, false removes it."},
            "export": {"type": "string", "description": "Write the sheet into the project folder: a file name ending .pdf, .dxf, .svg or .png"}}}),
    });
    all.push(Tool {
        name: "inspect_part",
        description: "Everything about one saved part in the project, without opening it: its full feature definitions, its size, volume and centre of mass, every hole and shaft (as axes), its flat faces (as planes), hole patterns (how many holes of which size on which circle), and the peaks of its outline (lobes of a cam or cycloidal disc, teeth, corners). Use it to understand parts the person made before reasoning about a design.",
        schema: json!({"type": "object", "required": ["name"], "properties": {"name": {"type": "string", "description": "The part's name as listed in the project"}}}),
    });
    all.push(Tool {
        name: "knowledge",
        description: "The project's knowledge folder: research findings, datasheet figures, formulas, design decisions and their reasons, kept as Markdown notes that outlast the conversation. With no arguments, lists the notes. With `name`, reads one. With `name` and `content`, writes or replaces one. Link related notes by writing [[other note's name]]. Record where a fact came from (the URL or the datasheet). Write a note whenever you establish something a later session would otherwise have to work out again.",
        schema: json!({"type": "object", "properties": {"name": {"type": "string", "description": "A short title, e.g. \"Cycloidal drive geometry\" or \"NEMA 34 motor datasheet\""}, "content": {"type": "string", "description": "The note, in Markdown"}}}),
    });
    all.push(Tool {
        name: "remember",
        description: "Keep a fact about this project for future sessions: a decision, a dimension that matters, a material, a preference the person stated. One short sentence. Notes are shown to you at the start of every session.",
        schema: json!({"type": "object", "required": ["fact"], "properties": {"fact": {"type": "string"}}}),
    });
    if with_look {
        all.push(attachments());
        all.push(Tool {
            name: "look",
            description: "A picture of the part, to check that it looks right. `view` is the direction to look from, e.g. [1,1,1]; leave it out for the usual three-quarter view.",
            schema: json!({"type": "object", "properties": {"view": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}}}),
        });
    }
    all
}

/// A picture, base64 encoded, with its type (`image/png`…).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub mime: String,
    pub data: String,
}

impl Picture {
    pub fn png(bytes: &[u8]) -> Self {
        use base64::Engine as _;
        Self { mime: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(bytes) }
    }
}

/// For agents that cannot be sent pictures directly: the way to see what the person attached.
fn attachments() -> Tool {
    Tool { name: "attachments", description: "The drawings or photos the person attached to their latest message. Call it when they mention a picture, drawing, sketch or photo.", schema: json!({"type": "object", "properties": {}}) }
}

/// What a tool gave back: text for the model, and any pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolResult {
    pub ok: bool,
    pub text: String,
    pub pictures: Vec<Picture>,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into(), pictures: vec![] }
    }
    pub fn failed(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into(), pictures: vec![] }
    }
}

/// Something that can carry out tool calls: an engine, or a link to the app that has one.
pub trait Host {
    fn call(&mut self, tool: &str, args: &Value) -> ToolResult;
}

/// How much an agent may do beyond changing the model.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reach {
    /// Only the model: add, update, delete, suppress. For the chat in the app, where the person reviews changes.
    Model,
    /// Also undo and redo, clearing, and reading and writing files. For an agent the person runs themselves.
    Files,
}

/// Carry out one tool call on an engine.
pub fn run<K: Kernel>(engine: &mut Engine<K>, reach: Reach, tool: &str, args: &Value) -> ToolResult {
    match tool {
        "guide" => ToolResult::ok(GUIDE),
        "get_part" => ToolResult::ok(serde_json::to_string(&engine.apply(Command::State)).unwrap_or_default()),
        // The plan is for the person; there is nothing to do to the model.
        "plan" => ToolResult::ok("Plan noted."),
        "apply" => {
            let Some(commands) = args.get("commands").and_then(Value::as_array) else { return ToolResult::failed("`commands` must be a list of commands.") };
            let mut results = vec![];
            let mut ok = true;
            for value in commands {
                let command = match serde_json::from_value::<Command>(value.clone()) {
                    Ok(c) => c,
                    Err(e) => {
                        results.push(json!({"ok": false, "error": {"code": "bad_command", "message": e.to_string(), "hint": "The command is not in the right format; nothing was changed. The guide lists the exact fields of every feature, curve, relation and dimension: check the one this names."}}));
                        ok = false;
                        break;
                    }
                };
                let allowed = matches!(command, Command::Add { .. } | Command::Update { .. } | Command::Delete { .. } | Command::Suppress { .. } | Command::State) || reach == Reach::Files;
                if !allowed {
                    results.push(json!({"ok": false, "error": {"code": "not_allowed", "message": "Only add, update, delete and suppress are available here.", "hint": "The person saves, exports and undoes in the app."}}));
                    ok = false;
                    break;
                }
                let response = engine.apply(command);
                ok = response.ok;
                results.push(serde_json::to_value(&response).unwrap_or_default());
                if !ok {
                    break;
                }
            }
            ToolResult { ok, text: Value::Array(results).to_string(), pictures: vec![] }
        }
        "look" => {
            let view = args.get("view").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok());
            let path = std::env::temp_dir().join(format!("sprocky-look-{}-{:?}.png", std::process::id(), std::thread::current().id()));
            let response = engine.apply(Command::Snapshot { path: path.to_string_lossy().into_owned(), view, size: Some([640, 480]) });
            let image = std::fs::read(&path).ok();
            let _ = std::fs::remove_file(&path);
            match (response.error, image) {
                (None, Some(png)) => ToolResult { ok: true, text: "A picture of the part.".into(), pictures: vec![Picture::png(&png)] },
                (Some(e), _) => ToolResult::failed(format!("{} {}", e.message, e.hint.unwrap_or_default())),
                _ => ToolResult::failed("Could not draw the part."),
            }
        }
        "print_check" => match engine.render_mesh(0.05) {
            Some(Ok(mesh)) => ToolResult::ok(print_check(&mesh).to_string()),
            Some(Err(e)) => ToolResult::failed(e),
            None => ToolResult::failed("There is no solid body yet."),
        },
        // Tabs and the project folder belong to the app. On a file of its own, an agent saves with the `save` command.
        "tabs" | "new_project" | "new_part" | "save_part" | "assemble" | "drawing" | "inspect_part" | "knowledge" => ToolResult::failed("This works when the SprockyCAD window is open. Here, use the `save` command in `apply`."),
        // Notes live with the project, which only the app knows.
        "remember" => ToolResult::failed("Notes are kept by the SprockyCAD app; open the project there."),
        // Only the app has anything the person attached.
        "attachments" => ToolResult::ok("The person attached no pictures."),
        other => ToolResult::failed(format!("There is no tool called `{other}`.")),
    }
}

/// Judge each of the six ways up for printing without support.
pub fn print_check(mesh: &sprocky_core::RenderMesh) -> Value {
    // Each triangle: its area, outward direction and corners.
    let triangles: Vec<([f64; 3], f64, [[f64; 3]; 3])> = mesh
        .indices
        .chunks_exact(3)
        .filter_map(|t| {
            let p = [0, 1, 2].map(|k| mesh.positions[t[k] as usize].map(|v| v as f64));
            let (u, v) = ([0, 1, 2].map(|k| p[1][k] - p[0][k]), [0, 1, 2].map(|k| p[2][k] - p[0][k]));
            let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let length = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
            // The corner order can run either way; the surface's own normal says which side is out.
            let out = mesh.normals[t[0] as usize].map(|v| v as f64);
            let sign = if cross[0] * out[0] + cross[1] * out[1] + cross[2] * out[2] < 0.0 { -1.0 } else { 1.0 };
            (length > 1e-12).then(|| (cross.map(|c| sign * c / length), length / 2.0, p))
        })
        .collect();
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut ways: Vec<Value> = [("+x", [1.0, 0.0, 0.0]), ("-x", [-1.0, 0.0, 0.0]), ("+y", [0.0, 1.0, 0.0]), ("-y", [0.0, -1.0, 0.0]), ("+z", [0.0, 0.0, 1.0]), ("-z", [0.0, 0.0, -1.0])]
        .iter()
        .map(|(name, up)| {
            let along = |p: &[f64; 3]| p[0] * up[0] + p[1] * up[1] + p[2] * up[2];
            let heights = triangles.iter().flat_map(|t| t.2.iter().map(along));
            let (low, high) = heights.fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(h), b.max(h)));
            let (mut bed, mut overhang) = (0.0, 0.0);
            for (normal, area, corners) in &triangles {
                let facing_down = -(normal[0] * up[0] + normal[1] * up[1] + normal[2] * up[2]);
                let lowest = corners.iter().map(along).fold(f64::MAX, f64::min) - low;
                if facing_down > 0.999 && lowest < 0.05 {
                    bed += area; // lies on the bed
                } else if facing_down > std::f64::consts::FRAC_1_SQRT_2 + 1e-6 && lowest > 0.05 {
                    overhang += area; // steeper than 45° from upright, in mid-air
                }
            }
            json!({"up": name, "height_mm": round(high - low), "bed_contact_mm2": round(bed), "overhang_mm2": round(overhang)})
        })
        .collect();
    // Least support first; then the most contact with the bed; then the lowest.
    let key = |w: &Value| (w["overhang_mm2"].as_f64().unwrap_or(0.0), -w["bed_contact_mm2"].as_f64().unwrap_or(0.0), w["height_mm"].as_f64().unwrap_or(0.0));
    ways.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    let best = ways[0].clone();
    let verdict = if best["overhang_mm2"].as_f64() == Some(0.0) { "prints without support this way up" } else { "needs support whichever way up; this way needs the least" };
    json!({
        "recommended": best,
        "verdict": verdict,
        "all_ways_up": ways,
        "notes": "Overhang counts surfaces facing down more steeply than 45° from upright that are not on the bed. Chamfers of 45° print without support where a fillet or flat ceiling would not; holes with a horizontal axis count as overhang but small ones (under about 6 mm) usually bridge. Wall thickness and bridges are not checked: keep walls at least 1.2 mm.",
    })
}

/// An engine of its own, for an agent working on a file with no app open.
pub struct EngineHost<K: Kernel> {
    pub engine: Engine<K>,
}

impl<K: Kernel> Host for EngineHost<K> {
    fn call(&mut self, tool: &str, args: &Value) -> ToolResult {
        run(&mut self.engine, Reach::Files, tool, args)
    }
}
