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
Units are millimetres and degrees. Y is up. Say briefly what you are doing as you go, and finish with a one or two sentence summary including anything you were unsure about. Do not invent dimensions the person gave you; where they gave none, choose sensible ones and say which you chose.";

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
                        results.push(json!({"ok": false, "error": {"code": "bad_command", "message": e.to_string(), "hint": "Call `guide` for the command format."}}));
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
        // Only the app has anything the person attached.
        "attachments" => ToolResult::ok("The person attached no pictures."),
        other => ToolResult::failed(format!("There is no tool called `{other}`.")),
    }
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
