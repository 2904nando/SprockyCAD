//! The assistant: a chat panel where a model builds or changes the part while
//! the person watches.
//!
//! Whatever the model does goes through the same few tools every agent gets
//! (`sprocky_ai::tools`), and arrives here as requests: from the chat's own
//! worker, from the person's Claude Code, or from an agent they started
//! elsewhere. Each change shows in the view at once and as a step in the chat;
//! nothing is kept until the person says so.

use crate::picture::{Picture, Scale};
use crate::theme;
use eframe::egui::{self, Align, Color32, Key, Layout, RichText, Stroke};
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sprocky_ai::provider::{self, Kind, Msg, Part, Provider, Turn};
use sprocky_ai::tools::{self, Reach, ToolResult};
use sprocky_ai::{link, secrets};
use sprocky_core::{Engine, Kernel};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub const WIDTH: f32 = 348.0;
const CLAUDE_CODE: &str = "Claude Code";

#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    providers: Vec<Provider>,
    current: usize,
    /// The model last used with each provider.
    models: BTreeMap<String, String>,
    /// The model can take pictures: let it look at the part, and send it attached images.
    vision: bool,
    /// The assistant may search and read the web (through Claude Code).
    #[serde(default)]
    research: bool,
    /// The panel is showing. It starts open.
    #[serde(default = "yes")]
    open: bool,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self { providers: provider::presets(), current: 0, models: BTreeMap::new(), vision: false, research: false, open: true }
    }
}

fn settings_file() -> Option<std::path::PathBuf> {
    Some(sprocky_ai::config_dir()?.join("assistant.json"))
}

/// One change (or look) an agent made, shown as a card.
struct Step {
    title: String,
    detail: String,
    ok: bool,
    /// The feature it made or changed, to select when the card is clicked.
    feature: Option<String>,
    /// The model as it was just before, for stepping back to. `None` for steps that change nothing.
    checkpoint: Option<usize>,
    undone: bool,
    /// Who did it, when it was not the chat itself.
    from: Option<String>,
    /// Which open document it was done in.
    doc: u64,
}

enum Item {
    User { text: String, images: usize, history_at: usize },
    Assistant(String),
    Step(Step),
    /// The building blocks the agent said it would make.
    Plan,
    Note { text: String, delivered: bool },
    Error(String),
    Info(String),
}

struct Block {
    title: String,
    detail: String,
}

enum FromWorker {
    Event(provider::Event),
    End(Result<provider::Outcome, String>),
}

struct Running {
    stop: Arc<AtomicBool>,
    notes: Sender<String>,
    events: Receiver<FromWorker>,
}

/// Something only the app can do for an agent: it owns the tabs and the files.
pub enum Ask {
    /// List the tabs, or open or close one.
    Tabs(Value),
    NewProject(String),
    NewPart(String),
    SavePart(Option<String>),
    /// Add parts and mates to the assembly (starting one if need be), or just read it.
    Assemble(Value),
    /// A picture of the assembly on screen.
    LookAtAssembly(Value),
    /// Make or change a drawing, or just read it.
    Drawing(Value),
    /// A picture of the drawing on screen.
    LookAtDrawing,
}

/// Changes waiting for the person's verdict.
pub struct Review {
    checkpoint: usize,
    changes: usize,
}

/// What the app should do after the panel was drawn.
#[derive(Default)]
pub struct Outcome {
    /// The model changed: redraw it.
    pub changed: bool,
    pub select: Option<String>,
    /// Part files dropped on the window, to open in tabs.
    pub open: Vec<std::path::PathBuf>,
    /// Keep the changes waiting for review in the other tabs too.
    pub keep_all: bool,
}

impl Review {
    pub fn changes(&self) -> usize {
        self.changes
    }

    /// Keep these changes in the part they were made to: from now on one undo takes them all back.
    pub fn keep<K: Kernel>(self, engine: &mut Engine<K>) -> usize {
        engine.squash_undo(self.checkpoint);
        self.changes
    }
}

pub struct Chat {
    pub open: bool,
    /// The document on screen, so steps and reviews stay with the one they belong to.
    pub active_doc: u64,
    /// Requests waiting for the app, each with the way to answer the agent.
    pub asks: Vec<(Ask, Sender<ToolResult>)>,
    /// How many other tabs have changes waiting for review.
    pub other_reviews: usize,
    /// How many changes those tabs hold between them.
    pub other_changes: usize,
    /// What is on screen and which tabs are open, in words, for the agent.
    pub workspace: String,
    /// The tab on screen is an assembly: part tools do not apply to it.
    pub in_assembly: bool,
    /// The tab on screen is a drawing.
    pub in_drawing: bool,
    /// The folder of the project being worked on. Its `.sprocky` folder keeps the notes and past sessions.
    pub project: Option<std::path::PathBuf>,
    /// The file this session is saved to, once it has something in it.
    session_file: Option<std::path::PathBuf>,
    /// What the session looked like when it was last written, and when: it is written again whenever it differs.
    saved_mark: (usize, usize, usize),
    saved_at: Option<std::time::Instant>,
    /// Where notes and sessions were kept a moment ago, to notice the project changing.
    memory_at: Option<std::path::PathBuf>,
    show_history: bool,
    /// Tint what the changes under review added and cut away.
    pub show_changes: bool,
    /// What the person has selected in the app, as a short label and as a description for the agent.
    pub selection: Option<(String, String)>,
    /// Send the selection along with the next message.
    with_selection: bool,
    ctx: egui::Context,
    settings: Settings,
    keys: BTreeMap<String, Option<String>>,
    items: Vec<Item>,
    input: String,
    attached: Vec<Picture>,
    /// Text files to send along: their names and what they say.
    files: Vec<(String, String)>,
    /// The pictures that went with the latest message, to attach again if it is retried.
    last_attached: Vec<Picture>,
    /// The attached picture whose scale is being set, and the first point if one has been clicked.
    scaling: Option<(usize, Option<[f32; 2]>)>,
    /// The pictures that went with the latest message, for agents that fetch them with a tool.
    sent_pictures: Vec<tools::Picture>,
    history: Vec<Msg>,
    session: Option<String>,
    /// Things to tell the agent with the next message (what the person undid, say).
    carry: Vec<String>,
    running: Option<Running>,
    requests: Receiver<link::Request>,
    request_sender: Sender<link::Request>,
    review: Option<Review>,
    plan: Vec<Block>,
    /// The block being built, counting from 1; past the end when all are done.
    active_block: usize,
    models: Vec<String>,
    models_for: String,
    model_list: Option<Receiver<Result<Vec<String>, String>>>,
    model_error: Option<String>,
    show_settings: bool,
    key_input: String,
    focus_input: bool,
    link_error: Option<String>,
}

impl Chat {
    pub fn new(ctx: &egui::Context) -> Self {
        let settings: Settings = settings_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let mut settings = settings;
        for provider in settings.providers.iter_mut().filter(|p| p.kind == Kind::ClaudeCode) {
            provider.name = CLAUDE_CODE.into();
        }
        let (request_sender, requests) = channel();
        // Agents started elsewhere (and Claude Code, which the chat starts) reach the part through this.
        let wake = ctx.clone();
        let link_error = link::listen(request_sender.clone(), move || wake.request_repaint()).err().map(|e| e.to_string());
        Self {
            // Pictures of the app taken for its documentation start without the panel.
            open: settings.open && std::env::var_os("SPROCKY_DEMO").is_none(),
            show_changes: true,
            active_doc: 0,
            asks: vec![],
            other_reviews: 0,
            other_changes: 0,
            workspace: String::new(),
            in_assembly: false,
            in_drawing: false,
            project: None,
            session_file: None,
            saved_mark: (0, 0, 0),
            saved_at: None,
            memory_at: None,
            show_history: false,
            selection: None,
            with_selection: true,
            ctx: ctx.clone(),
            settings,
            keys: BTreeMap::new(),
            items: vec![],
            input: String::new(),
            attached: vec![],
            files: vec![],
            last_attached: vec![],
            scaling: None,
            sent_pictures: vec![],
            history: vec![],
            session: None,
            carry: vec![],
            running: None,
            requests,
            request_sender,
            review: None,
            plan: vec![],
            active_block: 0,
            models: vec![],
            models_for: String::new(),
            model_list: None,
            model_error: None,
            show_settings: false,
            key_input: String::new(),
            focus_input: false,
            link_error,
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.focus_input = self.open;
        self.remember_open();
    }

    fn remember_open(&mut self) {
        if std::env::var_os("SPROCKY_DEMO").is_none() && self.settings.open != self.open {
            self.settings.open = self.open;
            self.save_settings();
        }
    }

    pub fn close(&mut self) {
        if self.mark() != self.saved_mark {
            self.save_session(false);
        }
        if let Some(run) = &self.running {
            run.stop.store(true, Ordering::Relaxed);
        }
        link::close();
    }

    /// This feature was made or changed by an agent and has not been kept yet.
    pub fn under_review(&self, feature: &str) -> bool {
        self.review.is_some() && self.items.iter().any(|i| matches!(i, Item::Step(s) if !s.undone && s.doc == self.active_doc && s.checkpoint.is_some() && s.feature.as_deref() == Some(feature)))
    }

    /// The review of the document on screen, to keep with it while another is shown.
    pub fn take_review(&mut self) -> Option<Review> {
        self.review.take()
    }

    pub fn put_review(&mut self, review: Option<Review>) {
        self.review = review;
    }

    /// A model is at work.
    pub fn working(&self) -> bool {
        self.running.is_some()
    }

    /// What the person last asked for, if the assistant is at work on it or has just been.
    pub fn last_request(&self) -> Option<String> {
        self.items.iter().rev().find_map(|i| if let Item::User { text, .. } = i { Some(short(text, 400)) } else { None })
    }

    /// The name of the assistant in use, for saying which was at work.
    pub fn assistant_name(&self) -> String {
        self.provider().name
    }

    /// Changes are waiting for a verdict.
    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    fn save_settings(&self) {
        if let (Some(path), Ok(text)) = (settings_file(), serde_json::to_string_pretty(&self.settings)) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }

    fn provider(&self) -> Provider {
        self.settings.providers.get(self.settings.current).or(self.settings.providers.first()).cloned().unwrap_or_else(|| provider::presets().remove(0))
    }

    fn model(&self) -> String {
        self.settings.models.get(&self.provider().name).cloned().unwrap_or_default()
    }

    /// The provider's key: the saved one, else the usual environment variable.
    fn key(&mut self, provider: &Provider) -> Option<String> {
        if provider.kind == Kind::ClaudeCode {
            return None;
        }
        let saved = self.keys.entry(provider.name.clone()).or_insert_with(|| secrets::get(&provider.name)).clone();
        saved.or_else(|| {
            let name: String = provider.name.split_whitespace().next().unwrap_or_default().to_uppercase();
            let variable = if provider.kind == Kind::Anthropic { "ANTHROPIC_API_KEY".to_string() } else { format!("{name}_API_KEY") };
            std::env::var(variable).ok().filter(|k| !k.is_empty())
        })
    }

    fn needs_key(&mut self, provider: &Provider) -> bool {
        provider.kind != Kind::ClaudeCode && !provider.base_url.contains("localhost") && !provider.base_url.contains("127.0.0.1") && self.key(provider).is_none()
    }

    fn fetch_models(&mut self) {
        let provider = self.provider();
        let key = self.key(&provider);
        let (send, receive) = channel();
        let wake = self.ctx.clone();
        self.models_for = provider.name.clone();
        self.models.clear();
        self.model_error = None;
        self.model_list = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(provider::models(&provider, key.as_deref()));
            wake.request_repaint();
        });
    }

    fn tell_agent(&mut self, text: String) {
        match &self.running {
            Some(run) => drop(run.notes.send(text)),
            None => self.carry.push(text),
        }
    }

    // --- memory -----------------------------------------------------------------

    /// Where this project's notes and sessions are kept: `.sprocky` in its folder, or the settings folder when no folder is known.
    fn memory_dir(&self) -> Option<std::path::PathBuf> {
        match &self.project {
            Some(folder) if !folder.as_os_str().is_empty() => Some(folder.join(".sprocky")),
            _ => Some(sprocky_ai::config_dir()?.join("unfiled")),
        }
    }

    fn notes(&self) -> String {
        self.memory_dir().and_then(|d| std::fs::read_to_string(d.join("notes.md")).ok()).unwrap_or_default()
    }

    fn remember(&mut self, fact: &str) -> Result<(), String> {
        use std::io::Write;
        let dir = self.memory_dir().ok_or("there is nowhere to keep notes")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("notes.md")).map_err(|e| e.to_string())?;
        writeln!(file, "- {}", fact.trim().replace('\n', " ")).map_err(|e| e.to_string())
    }

    fn knowledge_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.memory_dir()?.join("knowledge"))
    }

    /// The knowledge notes: (file, title, first line).
    fn knowledge_notes(&self) -> Vec<(std::path::PathBuf, String, String)> {
        let Some(dir) = self.knowledge_dir() else { return vec![] };
        let mut notes: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
            .map(|e| {
                let text = std::fs::read_to_string(e.path()).unwrap_or_default();
                let first = text.lines().map(|l| l.trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or_default().chars().take(120).collect();
                (e.path(), e.path().file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), first)
            })
            .collect();
        notes.sort();
        notes
    }

    /// What a new session is told before the person's first message: what is in the project and what is known about it.
    fn project_overview(&self) -> Option<String> {
        let mut text = String::new();
        if let Some(folder) = self.project.as_ref().filter(|f| !f.as_os_str().is_empty()) {
            let mut files: Vec<String> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".json")).collect();
            files.sort();
            let (assemblies, parts): (Vec<_>, Vec<_>) = files.iter().partition(|n| n.ends_with(".assembly.json"));
            let names = |list: &[&String], end: &str| list.iter().map(|n| n.trim_end_matches(end).trim_end_matches(".json").to_string()).collect::<Vec<_>>().join(", ");
            text.push_str(&format!("Project folder: \"{}\".\n", folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            if !parts.is_empty() {
                text.push_str(&format!("Parts in it ({}): {}. Use `inspect_part` to learn any of them in full.\n", parts.len(), names(&parts, ".sprocky.json")));
            }
            if !assemblies.is_empty() {
                text.push_str(&format!("Assemblies: {}.\n", names(&assemblies, ".assembly.json")));
            }
        }
        let notes = self.notes();
        if !notes.trim().is_empty() {
            text.push_str(&format!("Notes kept from earlier sessions:\n{}\n", notes.trim()));
        }
        let knowledge = self.knowledge_notes();
        if !knowledge.is_empty() {
            text.push_str("Knowledge notes (read with `knowledge`):\n");
            for (_, title, first) in &knowledge {
                text.push_str(&format!("- {title}: {first}\n"));
            }
        }
        (!text.is_empty()).then(|| format!("(About this project, before the person's message. Review what bears on the request before asking them anything.\n{text})"))
    }

    /// A fingerprint of the conversation: it changes with every message, step and streamed word.
    fn mark(&self) -> (usize, usize, usize) {
        let last = match self.items.last() {
            Some(Item::User { text, .. } | Item::Assistant(text) | Item::Error(text) | Item::Info(text) | Item::Note { text, .. }) => text.len(),
            Some(Item::Step(step)) => step.title.len() + step.detail.len() + step.ok as usize,
            _ => 0,
        };
        (self.items.len(), self.history.len(), last)
    }

    /// Keep the session's file in step with the conversation while it goes on, so that nothing
    /// depends on a turn ending well or on the app being closed properly.
    fn keep_session(&mut self) {
        if self.mark() == self.saved_mark {
            return;
        }
        // While words stream in, about once a second is enough.
        if self.running.is_some() && self.saved_at.is_some_and(|at| at.elapsed().as_millis() < 1000) {
            return;
        }
        self.save_session(false);
    }

    /// Write the conversation so far to the project, so it can be read or carried on later.
    /// `closed` marks it finished: it stays in the history, but is not the one brought back when the project is opened.
    fn save_session(&mut self, closed: bool) {
        self.saved_mark = self.mark();
        self.saved_at = Some(std::time::Instant::now());
        if !self.items.iter().any(|i| matches!(i, Item::User { .. })) || std::env::var_os("SPROCKY_DEMO").is_some() {
            return;
        }
        let Some(dir) = self.memory_dir().map(|d| d.join("sessions")) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let file = self.session_file.get_or_insert_with(|| dir.join(format!("{now}.json"))).clone();
        let log: Vec<(&str, String)> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::User { text, .. } => Some(("user", text.clone())),
                Item::Assistant(text) => Some(("assistant", text.clone())),
                Item::Step(step) if step.checkpoint.is_some() || !step.ok => Some(("step", format!("{}{}{}", if step.ok { "" } else { "Failed: " }, step.title, if step.detail.is_empty() { String::new() } else { format!(" · {}", step.detail) }))),
                Item::Note { text, .. } => Some(("note", text.clone())),
                Item::Error(text) => Some(("error", text.clone())),
                // Steps of a session that was brought back.
                Item::Info(text) if text.starts_with(icon::CHECK) => Some(("step", text.trim_start_matches(icon::CHECK).trim().to_string())),
                _ => None,
            })
            .collect();
        // Pictures are left out: they are large, and the files they came from are still on disk.
        let history: Vec<Msg> = self.history.iter().map(|m| Msg { assistant: m.assistant, parts: m.parts.iter().map(|p| if matches!(p, Part::Image { .. }) { Part::Text("(a picture was attached here)".into()) } else { p.clone() }).collect() }).collect();
        let title = self.items.iter().find_map(|i| if let Item::User { text, .. } = i { Some(short(text, 70)) } else { None }).unwrap_or_else(|| "Session".into());
        let saved = json!({"title": title, "updated": now, "closed": closed, "provider": self.provider().name, "model": self.model(), "claude_session": self.session, "log": log, "history": history});
        write_whole(&file, &serde_json::to_string(&saved).unwrap_or_default());
        // The same conversation as plain text beside it, for reading outside the app.
        let mut page = format!("# {title}\n");
        for (who, text) in &log {
            page.push_str(&match *who {
                "user" => format!("\n## You\n\n{text}\n"),
                "assistant" => format!("\n## Assistant\n\n{text}\n"),
                "step" => format!("- {text}\n"),
                "note" => format!("\n> Note from you: {text}\n"),
                _ => format!("\n> Problem: {text}\n"),
            });
        }
        write_whole(&file.with_extension("md"), &page);
    }

    /// Sessions of this project, newest first: (file, title, when, closed).
    fn sessions(&self) -> Vec<(std::path::PathBuf, String, u64, bool)> {
        let Some(dir) = self.memory_dir().map(|d| d.join("sessions")) else { return vec![] };
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|entry| {
                let saved: Value = serde_json::from_str(&std::fs::read_to_string(entry.path()).ok()?).ok()?;
                Some((entry.path(), saved["title"].as_str()?.to_string(), saved["updated"].as_u64().unwrap_or(0), saved["closed"].as_bool().unwrap_or(false)))
            })
            .collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.2));
        all
    }

    /// Bring a past session back, to read or to carry on from.
    fn load_session(&mut self, file: &std::path::Path) {
        self.read_session(file, "This is an earlier session. Send a message to carry on from it.");
    }

    fn read_session(&mut self, file: &std::path::Path, say: &str) {
        let Some(saved) = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
        // What is on screen is already in its own file.
        self.save_session(false);
        self.new_chat();
        self.items = saved["log"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| {
                let text = line[1].as_str()?.to_string();
                Some(match line[0].as_str()? {
                    "user" => Item::User { text, images: 0, history_at: usize::MAX },
                    "assistant" => Item::Assistant(text),
                    "note" => Item::Note { text, delivered: true },
                    "error" => Item::Error(text),
                    _ => Item::Info(format!("{}  {text}", icon::CHECK)),
                })
            })
            .collect();
        self.history = serde_json::from_value(saved["history"].clone()).unwrap_or_default();
        // Cut off mid-answer (the app was closed, or it crashed): say what had been done, so the
        // assistant knows where things stand and the exchange can go on.
        if self.history.last().is_some_and(|m| !m.assistant) {
            let since = self.items.iter().rposition(|i| matches!(i, Item::User { .. })).map_or(0, |i| i + 1);
            let done: Vec<String> = self.items[since..].iter().filter_map(|i| if let Item::Assistant(t) | Item::Info(t) = i { Some(t.clone()) } else { None }).collect();
            self.history.push(Msg { assistant: true, parts: vec![Part::Text(format!("(This answer was interrupted before it finished. Check the state of the files before relying on it. Up to then:\n{})", if done.is_empty() { "nothing had been done.".into() } else { done.join("\n") }))] });
        }
        self.session = saved["claude_session"].as_str().map(str::to_string);
        self.session_file = Some(file.to_path_buf());
        self.items.push(Item::Info(say.into()));
        self.show_history = false;
        // Reading a session is not a change to it.
        self.saved_mark = self.mark();
    }

    /// Finish this session and start an empty one. Nothing is thrown away: it stays in the project's history.
    fn start_new_session(&mut self) {
        self.save_session(true);
        self.new_chat();
    }

    /// Notice the project changing, so that the conversation is always kept with the project it is about,
    /// and opening a project brings back the conversation that was going on in it.
    fn follow_project(&mut self) {
        let here = self.memory_dir();
        if here == self.memory_at || std::env::var_os("SPROCKY_DEMO").is_some() {
            return;
        }
        let was = std::mem::replace(&mut self.memory_at, here.clone());
        let talking = self.items.iter().any(|i| matches!(i, Item::User { .. }));
        let in_project = self.project.as_ref().is_some_and(|f| !f.as_os_str().is_empty());
        let waiting = self.sessions().into_iter().find(|s| !s.3);
        // The assistant is at work (it may have made this project itself), or the talk so far belongs to
        // no project yet and none is waiting here: the conversation comes along.
        if talking && (self.running.is_some() || (in_project && waiting.is_none() && was.is_some_and(|w| !w.ends_with(".sprocky")))) {
            if let (Some(old), Some(dir)) = (self.session_file.take(), here) {
                self.session_file = old.file_name().map(|name| dir.join("sessions").join(name));
                self.save_session(false);
                if self.session_file.as_ref().is_some_and(|new| new.exists() && *new != old) {
                    let _ = std::fs::remove_file(old.with_extension("md"));
                    let _ = std::fs::remove_file(old);
                }
            }
            return;
        }
        // Otherwise what was on screen stays with where it was written, and this project's own conversation comes back.
        self.save_session(false);
        self.new_chat();
        if let (true, Some((file, ..))) = (in_project, waiting) {
            self.read_session(&file, "Your last session in this project. Send a message to carry on, or press + for a new one.");
        }
    }

    fn history_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Project notes").size(12.0).color(theme::muted()));
        let notes = self.notes();
        if notes.trim().is_empty() {
            ui.label(RichText::new("Nothing yet. The assistant adds facts worth keeping as you work; you can also tell it “remember that…”.").size(12.5).color(theme::faint()));
        } else {
            egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::markdown::show(ui, &notes);
            });
            if let Some(dir) = self.memory_dir() {
                ui.label(RichText::new(format!("Kept in {}; edit it like any text file.", dir.join("notes.md").display())).size(11.0).color(theme::faint()));
            }
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Knowledge").size(12.0).color(theme::muted()));
        let knowledge = self.knowledge_notes();
        if knowledge.is_empty() {
            ui.label(RichText::new("Nothing yet. Research findings, datasheet figures and design decisions the assistant writes down appear here.").size(12.5).color(theme::faint()));
        }
        for (file, title, first) in &knowledge {
            ui.label(RichText::new(format!("{}  {title}", icon::FILE_TEXT)).color(theme::text())).on_hover_text(format!("{first}\n{}", file.display()));
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Sessions").size(12.0).color(theme::muted()));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let sessions = self.sessions();
        if sessions.is_empty() {
            ui.label(RichText::new("None yet for this project.").size(12.5).color(theme::faint()));
        }
        let mut open = None;
        for (file, title, when, _) in &sessions {
            let ago = match now.saturating_sub(*when) {
                s if s < 3600 => format!("{} min ago", (s / 60).max(1)),
                s if s < 86_400 => format!("{} h ago", s / 3600),
                s => format!("{} days ago", s / 86_400),
            };
            let here = self.session_file.as_ref() == Some(file);
            let ago = if here { format!("{ago} · on screen") } else { ago };
            let row = ui.add(egui::Button::new(RichText::new(format!("{title}\n{ago}")).size(12.5).color(if here { theme::accent() } else { theme::text() })).wrap().min_size(egui::vec2(ui.available_width(), theme::HIT)));
            if row.clicked() && self.running.is_none() {
                open = Some(file.clone());
            }
        }
        if let Some(file) = open {
            self.load_session(&file);
        }
        if let Some(dir) = self.memory_dir().filter(|_| !sessions.is_empty()) {
            ui.label(RichText::new(format!("Written as you go to {}, each also as a text file you can read.", dir.join("sessions").display())).size(11.0).color(theme::faint()));
        }
        ui.add_space(8.0);
    }

    // --- requests from agents ---------------------------------------------------

    /// Take what arrived since the last frame: text from the model, and tool calls
    /// to carry out. `busy` holds the tool calls back while the person is in the
    /// middle of an edit of their own.
    pub fn pump<K: Kernel>(&mut self, engine: &mut Engine<K>, busy: bool) -> Outcome {
        let mut outcome = Outcome::default();
        if let Some(list) = &self.model_list {
            if let Ok(result) = list.try_recv() {
                match result {
                    Ok(models) => self.models = models,
                    Err(e) => self.model_error = Some(e),
                }
                self.model_list = None;
            }
        }
        self.follow_project();
        let mut ended = None;
        let mut save = false;
        if let Some(run) = &self.running {
            for message in run.events.try_iter() {
                match message {
                    FromWorker::Event(provider::Event::Text(more)) => match self.items.last_mut() {
                        Some(Item::Assistant(text)) => text.push_str(&more),
                        _ => self.items.push(Item::Assistant(more.trim_start().to_string())),
                    },
                    FromWorker::Event(provider::Event::NoteDelivered(note)) => {
                        if let Some(Item::Note { delivered, .. }) = self.items.iter_mut().find(|i| matches!(i, Item::Note { text, delivered: false } if *text == note)) {
                            *delivered = true;
                        }
                    }
                    // What is read from the web is said in the conversation, so it is never done unseen.
                    FromWorker::Event(provider::Event::Reading(url)) => self.items.push(Item::Info(format!("{}  Read {}", icon::GLOBE, short(&url, 90)))),
                    FromWorker::End(result) => ended = Some(result),
                }
            }
        }
        if !busy {
            while let Ok(request) = self.requests.try_recv() {
                outcome.changed |= self.handle(engine, request);
            }
        }
        if let Some(result) = ended {
            self.running = None;
            match result {
                Ok(done) => {
                    save = true;
                    self.history = done.history;
                    self.session = done.session.or(self.session.take());
                    self.active_block = self.plan.len() + 1;
                }
                Err(error) => {
                    // Nothing came of the last message: take it back so it can be sent again.
                    let nothing_since = !matches!(self.items.last(), Some(Item::Assistant(_) | Item::Step(_)));
                    if let (true, Some(Item::User { text, history_at, .. })) = (nothing_since, self.items.iter().rev().find(|i| matches!(i, Item::User { .. }))) {
                        self.history.truncate(*history_at);
                        if self.input.is_empty() {
                            self.input = text.clone();
                        }
                    }
                    self.items.push(Item::Error(error));
                }
            }
        }
        if save {
            self.save_session(false);
        } else {
            self.keep_session();
        }
        outcome
    }

    fn handle<K: Kernel>(&mut self, engine: &mut Engine<K>, request: link::Request) -> bool {
        let from = (request.from != "chat").then(|| request.from.clone());
        if from.is_some() && !self.open {
            // An agent started elsewhere is at work: show what it does.
            self.open = true;
        }
        let quiet = |title: &str, result: &ToolResult| Step { title: title.into(), detail: if result.ok { String::new() } else { result.text.clone() }, ok: result.ok, feature: None, checkpoint: None, undone: false, from: None, doc: 0 };
        let mut changed = false;
        if self.in_assembly && request.tool == "look" {
            self.items.push(Item::Step(Step { title: "Looked at the assembly".into(), detail: String::new(), ok: true, feature: None, checkpoint: None, undone: false, from: from.clone(), doc: self.active_doc }));
            self.asks.push((Ask::LookAtAssembly(request.args.clone()), request.reply));
            return false;
        }
        if self.in_drawing && request.tool == "look" {
            self.items.push(Item::Step(Step { title: "Looked at the drawing".into(), detail: String::new(), ok: true, feature: None, checkpoint: None, undone: false, from: from.clone(), doc: self.active_doc.clone() }));
            self.asks.push((Ask::LookAtDrawing, request.reply));
            return false;
        }
        if self.in_drawing && matches!(request.tool.as_str(), "apply" | "print_check" | "save_part") {
            let _ = request.reply.send(ToolResult::failed("The tab on screen is a drawing, which has no features of its own. Use `drawing` to change it (it is saved as you go), or `tabs` to bring the part on screen first."));
            return false;
        }
        if self.in_assembly && matches!(request.tool.as_str(), "apply" | "print_check" | "save_part") {
            let _ = request.reply.send(ToolResult::failed("The tab on screen is an assembly, which has no features of its own. Use `assemble` to add parts and mates (and `save_as` there to save it), or `new_part` to start another part."));
            return false;
        }
        let result = match request.tool.as_str() {
            "plan" => {
                self.plan = request.args["blocks"].as_array().into_iter().flatten().map(|b| Block { title: b["title"].as_str().unwrap_or("Block").to_string(), detail: b["detail"].as_str().unwrap_or_default().to_string() }).collect();
                self.active_block = self.active_block.clamp(1, self.plan.len().max(1));
                self.items.retain(|i| !matches!(i, Item::Plan));
                self.items.push(Item::Plan);
                ToolResult::ok("Plan noted.")
            }
            "apply" => {
                if let Some(block) = request.args["block"].as_u64() {
                    self.active_block = block as usize;
                }
                let mut results = vec![];
                let mut ok = true;
                for command in request.args["commands"].as_array().cloned().unwrap_or_default() {
                    let checkpoint = engine.checkpoint();
                    let result = tools::run(engine, Reach::Model, "apply", &json!({"commands": [command]}));
                    let response = serde_json::from_str::<Value>(&result.text).ok().and_then(|v| v.get(0).cloned()).unwrap_or(Value::Null);
                    let reads = command["cmd"] == "state";
                    if result.ok && !reads {
                        changed = true;
                        self.review.get_or_insert(Review { checkpoint, changes: 0 }).changes += 1;
                    }
                    let (title, feature) = describe(&command);
                    // A sketch adds no material, so the body's size says nothing about it.
                    let silent = result.ok && command["feature"]["type"] == "sketch" && response["sketch"].is_null();
                    self.items.push(Item::Step(Step { title, detail: if silent { String::new() } else { summarize(&response) }, ok: result.ok, feature, checkpoint: (result.ok && !reads).then_some(checkpoint), undone: false, from: from.clone(), doc: self.active_doc }));
                    results.push(response);
                    ok = result.ok;
                    if !ok {
                        break;
                    }
                }
                ToolResult { ok, text: Value::Array(results).to_string(), pictures: vec![] }
            }
            "assemble" => {
                let did = if request.args.as_object().is_none_or(|o| o.is_empty()) { "Read the assembly".to_string() } else { format!("Assembled: {} added, {} mated", count(request.args["add_parts"].as_array().map_or(0, Vec::len), "part"), count(request.args["mates"].as_array().map_or(0, Vec::len), "pair")) };
                self.items.push(Item::Info(format!("{}  {did}", icon::STACK)));
                self.asks.push((Ask::Assemble(request.args.clone()), request.reply));
                return false;
            }
            "drawing" => {
                let count = |key: &str| request.args[key].as_array().map_or(0, Vec::len);
                let did = if request.args.as_object().is_none_or(|o| o.is_empty()) {
                    "Read the drawing".to_string()
                } else if let Some(of) = request.args["standard_views_of"].as_str() {
                    format!("Drew the views of {of}")
                } else if let Some(file) = request.args["export"].as_str() {
                    format!("Wrote the drawing to {file}")
                } else {
                    let parts: Vec<String> = [("views", "views"), ("dimensions", "dimensions"), ("notes", "notes"), ("draw", "lines"), ("balloons", "balloons")].iter().filter(|(k, _)| count(k) > 0).map(|(k, n)| format!("{} {n}", count(k))).collect();
                    if parts.is_empty() { "Changed the drawing".to_string() } else { format!("Drawing: {} added", parts.join(", ")) }
                };
                self.items.push(Item::Info(format!("{}  {did}", icon::FILE_TEXT)));
                self.asks.push((Ask::Drawing(request.args.clone()), request.reply));
                return false;
            }
            "get_part" if self.in_drawing => {
                self.asks.push((Ask::Drawing(json!({})), request.reply));
                return false;
            }
            "get_part" if self.in_assembly => {
                self.asks.push((Ask::Assemble(json!({})), request.reply));
                return false;
            }
            "new_part" | "save_part" => {
                // The app does these: it answers once the tab or file exists.
                let name = request.args["name"].as_str().map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
                let (ask, title) = match (request.tool.as_str(), name) {
                    ("new_part", Some(name)) => (Ask::NewPart(name.clone()), format!("Started a new part “{name}”")),
                    ("new_part", None) => {
                        let _ = request.reply.send(ToolResult::failed("Give the new part a name."));
                        return false;
                    }
                    (_, name) => (Ask::SavePart(name.clone()), match name {
                        Some(name) => format!("Saved the part as “{name}”"),
                        None => "Saved the part".into(),
                    }),
                };
                self.items.push(Item::Info(format!("{}  {title}", icon::FLOPPY_DISK)));
                self.asks.push((ask, request.reply));
                return false;
            }
            "tabs" => {
                if let Some(name) = request.args["open"].as_str().or(request.args["close"].as_str()) {
                    self.items.push(Item::Info(format!("{}  {} “{}”", icon::STACK, if request.args["open"].is_string() { "Opened" } else { "Closed" }, name.trim())));
                }
                self.asks.push((Ask::Tabs(request.args.clone()), request.reply));
                return false;
            }
            "new_project" => {
                let name = request.args["name"].as_str().unwrap_or_default().trim().to_string();
                self.items.push(Item::Info(format!("{}  Started the project “{name}”", icon::FOLDER)));
                self.asks.push((Ask::NewProject(name), request.reply));
                return false;
            }
            "inspect_part" => {
                let name = request.args["name"].as_str().unwrap_or_default().trim().trim_end_matches(".json").trim_end_matches(".sprocky").to_string();
                let result = match self.project.as_ref().filter(|f| !f.as_os_str().is_empty()) {
                    None => ToolResult::failed("There is no project folder open, so there are no saved parts to inspect."),
                    Some(folder) => match crate::assembly_ui::inspect(&folder.join(format!("{name}.sprocky.json"))) {
                        Ok(all) => ToolResult::ok(all.to_string()),
                        Err(why) => ToolResult::failed(format!("“{name}” could not be read: {why}. The parts in the project are listed at the start of the session.")),
                    },
                };
                self.items.push(Item::Step(quiet(&format!("Studied the part “{name}”"), &result)));
                result
            }
            "knowledge" => {
                let name: String = request.args["name"].as_str().unwrap_or_default().trim().trim_end_matches(".md").chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect();
                let content = request.args["content"].as_str();
                let result = match (self.knowledge_dir(), name.is_empty(), content) {
                    (None, ..) => ToolResult::failed("There is nowhere to keep knowledge notes."),
                    (Some(_), true, _) => {
                        let notes = self.knowledge_notes();
                        ToolResult::ok(if notes.is_empty() { "The knowledge folder is empty.".to_string() } else { notes.iter().map(|(_, title, first)| format!("- {title}: {first}")).collect::<Vec<_>>().join("\n") })
                    }
                    (Some(dir), false, None) => match std::fs::read_to_string(dir.join(format!("{name}.md"))) {
                        Ok(text) => {
                            self.items.push(Item::Step(quiet(&format!("Read the note “{name}”"), &ToolResult::ok(""))));
                            ToolResult::ok(text)
                        }
                        Err(_) => ToolResult::failed(format!("There is no note called “{name}”. Call `knowledge` with no arguments to list them.")),
                    },
                    (Some(dir), false, Some(content)) => match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(format!("{name}.md")), content)) {
                        Ok(()) => {
                            self.items.push(Item::Info(format!("{}  Wrote the note “{name}”", icon::NOTE_PENCIL)));
                            ToolResult::ok("Saved.")
                        }
                        Err(e) => ToolResult::failed(e.to_string()),
                    },
                };
                result
            }
            "remember" => {
                let fact = request.args["fact"].as_str().unwrap_or_default().to_string();
                let result = match self.remember(&fact) {
                    Ok(()) if !fact.trim().is_empty() => ToolResult::ok("Noted for future sessions."),
                    Ok(()) => ToolResult::failed("Give the fact to remember."),
                    Err(e) => ToolResult::failed(e),
                };
                self.items.push(Item::Info(format!("{}  Noted: {}", icon::NOTE_PENCIL, fact.trim())));
                result
            }
            "attachments" => {
                let pictures = self.sent_pictures.clone();
                let result = if pictures.is_empty() { ToolResult::ok("The person attached no pictures to their latest message.") } else { ToolResult { ok: true, text: format!("{} from the person.", count(pictures.len(), "picture")), pictures } };
                self.items.push(Item::Step(quiet("Looked at your pictures", &result)));
                result
            }
            tool => {
                let result = tools::run(engine, Reach::Model, tool, &request.args);
                let title = match tool {
                    "guide" => "Read the modelling guide",
                    "get_part" => "Read the part",
                    "look" => "Looked at the part",
                    "print_check" => "Checked how it would 3D print",
                    _ => "Asked for something unknown",
                };
                self.items.push(Item::Step(Step { from: from.clone(), ..quiet(title, &result) }));
                result
            }
        };
        let _ = request.reply.send(result);
        changed
    }

    // --- sending ----------------------------------------------------------------

    fn send(&mut self) {
        let text = std::mem::take(&mut self.input).trim().to_string();
        if text.is_empty() && self.attached.is_empty() && self.files.is_empty() {
            return;
        }
        if let Some(run) = &self.running {
            // The agent is working: this reaches it at its next step.
            let _ = run.notes.send(text.clone());
            self.items.push(Item::Note { text, delivered: false });
            return;
        }
        let provider = self.provider();
        if self.needs_key(&provider) {
            self.input = text;
            self.show_settings = true;
            self.items.push(Item::Info(format!("{} needs an API key. Add one below, or pick another provider.", provider.name)));
            return;
        }
        let model = self.model();
        if model.is_empty() && provider.kind != Kind::ClaudeCode {
            self.input = text;
            self.items.push(Item::Info("Choose a model first: type its name at the top, or pick one from the list.".into()));
            return;
        }
        let mut parts: Vec<Part> = self.carry.drain(..).map(Part::Text).collect();
        if self.history.is_empty() {
            if let Some(overview) = self.project_overview() {
                parts.push(Part::Text(overview));
            }
        }
        if !self.workspace.is_empty() {
            parts.push(Part::Text(format!("({})", self.workspace)));
        }
        parts.push(Part::Text(text.clone()));
        // "Make this bigger" needs to know what "this" is.
        if let (true, Some((_, what))) = (self.with_selection, &self.selection) {
            parts.push(Part::Text(format!("(Selected in the app as this was sent: {what}.)")));
        }
        for (name, contents) in self.files.drain(..) {
            parts.push(Part::Text(format!("(The person attached the file \"{name}\":)\n```\n{contents}\n```")));
        }
        let images = self.attached.len();
        self.scaling = None;
        self.sent_pictures = self.attached.iter().map(|p| tools::Picture { mime: p.mime.clone(), data: p.data.clone() }).collect();
        // Each picture's size, and its scale if the person set one, so sizes read off it are real.
        parts.extend(self.attached.iter().enumerate().map(|(i, p)| Part::Text(p.note(i + 1))));
        parts.extend(self.attached.iter().map(|p| Part::Image { mime: p.mime.clone(), data: p.data.clone() }));
        self.last_attached = std::mem::take(&mut self.attached);
        self.items.push(Item::User { text, images, history_at: self.history.len() });
        self.history.push(Msg { assistant: false, parts });
        self.start(provider, model);
    }

    fn start(&mut self, provider: Provider, model: String) {
        let turn = Turn {
            key: self.key(&provider),
            provider,
            model,
            vision: self.settings.vision,
            research: self.settings.research,
            history: self.history.clone(),
            session: self.session.clone(),
            exe: std::env::current_exe().unwrap_or_else(|_| "sprocky".into()),
        };
        let (send, events) = channel();
        let (notes, noted) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, wake_host, stopping, requests) = (self.ctx.clone(), self.ctx.clone(), stop.clone(), self.request_sender.clone());
        std::thread::spawn(move || {
            let mut host = link::ChannelHost { requests, from: "chat".into(), wake: Box::new(move || wake_host.request_repaint()) };
            let result = provider::run(turn, &mut host, &noted, &stopping, &mut |event| {
                let _ = send.send(FromWorker::Event(event));
                wake.request_repaint();
            });
            let _ = send.send(FromWorker::End(result));
            wake.request_repaint();
        });
        self.running = Some(Running { stop, notes, events });
    }

    /// Keep or throw away everything under review.
    fn decide<K: Kernel>(&mut self, engine: &mut Engine<K>, keep: bool) -> bool {
        let Some(review) = self.review.take() else { return false };
        if keep {
            engine.squash_undo(review.checkpoint);
            self.items.push(Item::Info(format!("Kept {}. One undo takes them all back.", count(review.changes, "change"))));
            false
        } else {
            let _ = engine.rollback(review.checkpoint);
            let here = self.active_doc;
            for item in &mut self.items {
                if let Item::Step(step) = item {
                    step.undone |= step.checkpoint.is_some() && step.doc == here;
                }
            }
            self.items.push(Item::Info("Discarded the changes.".into()));
            self.tell_agent("The person discarded all of your changes; the part is as it was before you started. Call get_part before continuing.".into());
            true
        }
    }

    /// Go back to just before step `index`, dropping it and everything after.
    fn undo_from<K: Kernel>(&mut self, engine: &mut Engine<K>, index: usize) -> bool {
        let Some(Item::Step(Step { checkpoint: Some(checkpoint), title, .. })) = self.items.get(index) else { return false };
        let (checkpoint, title) = (*checkpoint, title.clone());
        let _ = engine.rollback(checkpoint);
        let mut dropped = 0;
        let here = self.active_doc;
        for item in &mut self.items[index..] {
            if let Item::Step(step) = item {
                if step.checkpoint.is_some() && !step.undone && step.doc == here {
                    step.undone = true;
                    dropped += 1;
                }
            }
        }
        if let Some(review) = &mut self.review {
            review.changes = review.changes.saturating_sub(dropped);
            if review.changes == 0 {
                self.review = None;
            }
        }
        self.tell_agent(format!("The person undid your changes from \"{title}\" onward. Call get_part to see the part as it is now before continuing."));
        true
    }

    /// Throw the last attempt away and ask again.
    fn try_again<K: Kernel>(&mut self, engine: &mut Engine<K>) -> bool {
        let Some(at) = self.items.iter().rposition(|i| matches!(i, Item::User { .. })) else { return false };
        let Item::User { text, history_at, .. } = &self.items[at] else { return false };
        let (text, history_at) = (text.clone(), *history_at);
        let changed = self.decide(engine, false);
        self.history.truncate(history_at);
        self.items.truncate(at);
        self.carry.clear();
        self.session = None;
        self.plan.clear();
        // The pictures that went with it, and their scales, go again.
        self.attached = self.last_attached.clone();
        self.input = text;
        self.send();
        changed
    }

    fn new_chat(&mut self) {
        self.items.clear();
        self.history.clear();
        self.session = None;
        self.plan.clear();
        self.carry.clear();
        self.active_block = 0;
        self.focus_input = true;
        self.session_file = None;
    }

    // --- drawing ----------------------------------------------------------------

    pub fn ui<K: Kernel>(&mut self, ui: &mut egui::Ui, engine: &mut Engine<K>, busy: bool) -> Outcome {
        let mut outcome = Outcome::default();
        self.take_dropped(ui.ctx(), &mut outcome);
        egui::Panel::top("assistant head").frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 10, bottom: 8 })).show(ui, |ui| self.header(ui));
        if (self.review.is_some() || self.other_reviews > 0) && !self.show_settings && !self.show_history {
            egui::Panel::top("assistant keep all").frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 8 })).show(ui, |ui| {
                let (changed, keep_all) = self.keep_all_bar(ui, engine, busy);
                outcome.changed |= changed;
                outcome.keep_all = keep_all;
            });
        }
        egui::Panel::bottom("assistant foot").frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 10 })).show(ui, |ui| {
            outcome.changed |= self.footer(ui, engine, busy);
        });
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 0))).show(ui, |ui| {
            ui.painter().hline(ui.max_rect().x_range(), ui.max_rect().top(), Stroke::new(1.0, theme::border()));
            egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.add_space(8.0);
                if self.show_history {
                    self.history_ui(ui);
                } else if self.show_settings {
                    self.settings_ui(ui);
                } else if self.items.is_empty() {
                    self.welcome(ui);
                }
                let last_user = self.items.iter().rposition(|i| matches!(i, Item::User { .. }));
                let mut undo = None;
                let mut again = false;
                // With the settings open the conversation steps aside.
                let shown = if self.show_settings || self.show_history { 0 } else { self.items.len() };
                for index in 0..shown {
                    match &self.items[index] {
                        Item::User { text, images, .. } => {
                            ui.add_space(6.0);
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                egui::Frame::new().fill(theme::accent_wash()).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                                    ui.set_max_width(WIDTH - 80.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(text).color(theme::text()));
                                        if *images > 0 {
                                            ui.label(RichText::new(format!("{}  {}", icon::IMAGE, count(*images, "picture"))).size(11.5).color(theme::muted()));
                                        }
                                    });
                                });
                            });
                            if Some(index) == last_user && self.running.is_none() && index + 1 < self.items.len() {
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    if ui.add(egui::Button::new(RichText::new(format!("{}  Try again", icon::ARROWS_CLOCKWISE)).size(11.5).color(theme::muted())).frame(false)).on_hover_text("Discard what this made and ask again").clicked() {
                                        again = true;
                                    }
                                });
                            }
                            ui.add_space(4.0);
                        }
                        Item::Assistant(text) => {
                            ui.add_space(2.0);
                            crate::markdown::show(ui, text.trim_end());
                            if (self.running.is_none() || index + 1 < self.items.len()) && ui.add(egui::Button::new(RichText::new(format!("{}  Copy", icon::COPY)).size(11.0).color(theme::faint())).frame(false)).on_hover_text("Copy this reply").clicked() {
                                ui.ctx().copy_text(text.trim().to_string());
                            }
                        }
                        Item::Step(step) => {
                            if step_card(ui, step, self.running.is_some() && index + 1 == self.items.len()) {
                                outcome.select = step.feature.clone();
                            }
                            if step.checkpoint.is_some() && !step.undone && step.doc == self.active_doc && self.review.is_some() && !busy {
                                let card = ui.min_rect();
                                let spot = egui::Rect::from_min_size(egui::pos2(card.right() - 26.0, ui.cursor().top() - 31.0), egui::vec2(22.0, 22.0));
                                if ui.put(spot, egui::Button::new(RichText::new(icon::ARROW_COUNTER_CLOCKWISE).size(13.0).color(theme::muted())).frame(false)).on_hover_text("Go back to just before this step").clicked() {
                                    undo = Some(index);
                                }
                            }
                        }
                        Item::Plan => self.plan_card(ui),
                        Item::Note { text, delivered } => {
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                egui::Frame::new().stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                                    ui.set_max_width(WIDTH - 80.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(text).color(theme::text()));
                                        ui.label(RichText::new(if *delivered { "Note · seen" } else { "Note · reaches the assistant at its next step" }).size(11.0).color(theme::muted()));
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                        Item::Error(text) => {
                            egui::Frame::new().fill(theme::bad().gamma_multiply(0.10)).stroke(Stroke::new(1.0, theme::bad().gamma_multiply(0.5))).corner_radius(theme::RADIUS).inner_margin(8).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(format!("{}  {text}", icon::WARNING)).color(theme::bad()));
                            });
                            ui.add_space(4.0);
                        }
                        Item::Info(text) => {
                            ui.label(RichText::new(text).size(12.0).color(theme::muted()));
                            ui.add_space(4.0);
                        }
                    }
                }
                if self.running.is_some() && !self.show_settings {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let waiting = busy && self.requests_waiting();
                        ui.label(RichText::new(if waiting { "Waiting for you to finish the sketch or feature you have open…" } else { "Working…" }).color(theme::muted()));
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
                }
                ui.add_space(8.0);
                if let Some(index) = undo {
                    outcome.changed |= self.undo_from(engine, index);
                }
                if again {
                    outcome.changed |= self.try_again(engine);
                }
            });
        });
        outcome
    }

    fn requests_waiting(&self) -> bool {
        // There is no way to look into the queue without taking from it; while busy, anything running is waiting on us.
        true
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::SPARKLE).size(17.0).color(theme::accent()));
            ui.label(RichText::new("Assistant").size(14.5).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let small = |glyph: &str, on: bool| egui::Button::new(RichText::new(glyph).size(15.0).color(if on { theme::accent() } else { theme::muted() })).frame(false).min_size(egui::vec2(24.0, 24.0));
                if ui.add(small(icon::X, false)).on_hover_text("Close the assistant").clicked() {
                    self.open = false;
                    self.remember_open();
                }
                if ui.add(small(icon::CLOCK_COUNTER_CLOCKWISE, self.show_history)).on_hover_text("This project's notes and earlier sessions").clicked() {
                    self.show_history = !self.show_history;
                    self.show_settings = false;
                }
                if ui.add(small(icon::GEAR, self.show_settings)).on_hover_text("Providers and API keys").clicked() {
                    self.show_history = false;
                    self.show_settings = !self.show_settings;
                    self.key_input.clear();
                }
                if ui.add_enabled(self.running.is_none(), small(icon::PLUS, false)).on_hover_text("New session. This one stays in the project's history.").clicked() {
                    self.start_new_session();
                }
                {
                    let tip = if self.settings.research { "Research is on: the assistant may search and read the web for datasheets, standards and formulas, and keeps what it uses in the project's knowledge folder. Web pages are read as information only." } else { "Research is off. Turn on to let the assistant read the web. Claude, Claude Code and OpenRouter models can search it too; other providers read pages whose address they know." };
                    if ui.add(small(icon::GLOBE, self.settings.research)).on_hover_text(tip).clicked() {
                        self.settings.research = !self.settings.research;
                        self.save_settings();
                    }
                }
                let (glyph, tip) = if self.settings.vision {
                    (icon::EYE, "Pictures are on: the assistant looks at the part to check its work, and you can attach drawings or photos. Uses more of your allowance; needs a model that accepts images.")
                } else {
                    (icon::EYE_SLASH, "Pictures are off. Turn on to let the assistant look at the part and to attach drawings or photos.")
                };
                if ui.add(small(glyph, self.settings.vision)).on_hover_text(tip).clicked() {
                    self.settings.vision = !self.settings.vision;
                    self.save_settings();
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let provider = self.provider();
            let before = self.settings.current;
            egui::ComboBox::from_id_salt("provider").width(118.0).selected_text(short(&provider.name, 14)).show_ui(ui, |ui| {
                for (i, p) in self.settings.providers.iter().enumerate() {
                    ui.selectable_value(&mut self.settings.current, i, &p.name);
                }
            });
            if self.settings.current != before {
                self.save_settings();
                self.models.clear();
                self.session = None;
            }
            let mut model = self.model();
            let menu_width = 24.0;
            let field = ui.add(egui::TextEdit::singleline(&mut model).hint_text(if provider.kind == Kind::ClaudeCode { "default model" } else { "model name" }).desired_width(ui.available_width() - menu_width - 16.0));
            if field.changed() {
                self.settings.models.insert(provider.name.clone(), model.trim().to_string());
            }
            if field.lost_focus() {
                self.save_settings();
            }
            let menu = ui.menu_button(RichText::new(icon::CARET_DOWN).size(12.0), |ui| {
                ui.set_min_width(220.0);
                if self.models_for != provider.name || (self.models.is_empty() && self.model_list.is_none() && self.model_error.is_none()) {
                    self.fetch_models();
                }
                if self.model_list.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Asking the provider…");
                    });
                }
                if let Some(error) = &self.model_error {
                    ui.label(RichText::new(error).size(12.0).color(theme::bad()));
                    ui.label(RichText::new("You can still type a model name.").size(12.0).color(theme::muted()));
                }
                let mut chosen = None;
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for name in &self.models {
                        if ui.selectable_label(*name == self.model(), name).clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                });
                if let Some(name) = chosen {
                    self.settings.models.insert(provider.name.clone(), name);
                    self.save_settings();
                    ui.close();
                }
                if !self.models.is_empty() || self.model_error.is_some() {
                    ui.separator();
                    if ui.button(format!("{}  Refresh", icon::ARROWS_CLOCKWISE)).clicked() {
                        self.fetch_models();
                    }
                }
            });
            menu.response.on_hover_text("Models this provider offers");
        });
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.label(RichText::new("Describe a part, or what to change.").size(14.0).strong());
        ui.add_space(4.0);
        ui.label(RichText::new("The assistant plans the part as building blocks, then builds it step by step in front of you. You can stop it, send notes while it works, step back to any point, and nothing is kept until you say so.").color(theme::muted()));
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{}  Select a face, an edge or a feature first and it knows what you mean by “this”.", icon::CURSOR)).color(theme::muted()));
        ui.add_space(10.0);
        for example in ["A 60 × 40 × 8 mm plate with a 6 mm hole near each corner", "A flanged bushing: 30 mm flange, 16 mm body, 8 mm bore", "Round all the outside vertical edges by 3 mm"] {
            if ui.add(egui::Button::new(RichText::new(example).color(theme::text())).wrap().min_size(egui::vec2(ui.available_width(), theme::HIT))).clicked() {
                self.input = example.to_string();
                self.focus_input = true;
            }
        }
        let earlier = self.sessions().len();
        if earlier > 0 {
            ui.add_space(8.0);
            if ui.add(egui::Button::new(RichText::new(format!("{}  {} kept for this project", icon::CLOCK_COUNTER_CLOCKWISE, count(earlier, "earlier session"))).size(12.5).color(theme::muted())).frame(false)).clicked() {
                self.show_history = true;
            }
        }
        if let Some(error) = &self.link_error {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Agents outside the app cannot connect: {error}")).size(12.0).color(theme::muted()));
        }
    }

    fn plan_card(&self, ui: &mut egui::Ui) {
        egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("{}  Building blocks", icon::LIST_CHECKS)).size(12.0).color(theme::muted()));
            ui.add_space(2.0);
            for (i, block) in self.plan.iter().enumerate() {
                let number = i + 1;
                let (glyph, color) = if number < self.active_block {
                    (icon::CHECK_CIRCLE, theme::good())
                } else if number == self.active_block {
                    (icon::CIRCLE_NOTCH, theme::accent())
                } else {
                    (icon::CIRCLE, theme::faint())
                };
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(glyph).size(14.0).color(color));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&block.title).strong());
                        if !block.detail.is_empty() {
                            ui.label(RichText::new(&block.detail).size(12.0).color(theme::muted()));
                        }
                    });
                });
            }
        });
        ui.add_space(6.0);
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let index = self.settings.current.min(self.settings.providers.len().saturating_sub(1));
            let Some(mut provider) = self.settings.providers.get(index).cloned() else { return };
            let original = provider.clone();
            ui.label(RichText::new("Provider").size(12.0).color(theme::muted()));
            ui.add(egui::TextEdit::singleline(&mut provider.name).desired_width(f32::INFINITY));
            if provider.kind == Kind::ClaudeCode {
                ui.add_space(4.0);
                ui.label(RichText::new("Uses the `claude` program installed and signed in on this computer, with your own plan. SprockyCAD never sees your login. Claude Code gets the part tools only: no files, shell or web. Experimental: Anthropic's terms for using a subscription outside its own apps have changed more than once, so check they allow this for you.").size(12.0).color(theme::muted()));
            } else {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Speaks").size(12.0).color(theme::muted()));
                    ui.selectable_value(&mut provider.kind, Kind::Anthropic, "Anthropic");
                    ui.selectable_value(&mut provider.kind, Kind::OpenAi, "OpenAI style");
                });
                ui.label(RichText::new("Address").size(12.0).color(theme::muted()));
                ui.add(egui::TextEdit::singleline(&mut provider.base_url).desired_width(f32::INFINITY));
                ui.label(RichText::new("API key").size(12.0).color(theme::muted()));
                let has_key = self.key(&original).is_some();
                ui.horizontal(|ui| {
                    let hint = if has_key { "saved · type to replace" } else { "paste the key" };
                    ui.add(egui::TextEdit::singleline(&mut self.key_input).password(true).hint_text(hint).desired_width(ui.available_width() - 58.0));
                    if ui.add_enabled(!self.key_input.trim().is_empty(), egui::Button::new("Save")).clicked() {
                        let key = self.key_input.trim().to_string();
                        match secrets::set(&original.name, &key) {
                            Ok(()) => {
                                self.keys.insert(original.name.clone(), Some(key));
                                self.models.clear();
                                self.model_error = None;
                            }
                            Err(e) => self.items.push(Item::Error(format!("Could not save the key: {e}"))),
                        }
                        self.key_input.clear();
                    }
                });
                ui.label(RichText::new(format!("Kept in {}; never written to the part or sent anywhere but this provider.", secrets::place())).size(11.5).color(theme::muted()));
                if has_key && ui.add(egui::Button::new(RichText::new("Forget the key").size(12.0).color(theme::muted())).frame(false)).clicked() {
                    let _ = secrets::set(&original.name, "");
                    self.keys.insert(original.name.clone(), None);
                }
            }
            if provider != original {
                if provider.name != original.name {
                    // The key and the remembered model follow the provider to its new name.
                    if let Some(Some(key)) = self.keys.remove(&original.name) {
                        let _ = secrets::set(&original.name, "");
                        let _ = secrets::set(&provider.name, &key);
                        self.keys.insert(provider.name.clone(), Some(key));
                    }
                    if let Some(model) = self.settings.models.remove(&original.name) {
                        self.settings.models.insert(provider.name.clone(), model);
                    }
                }
                self.settings.providers[index] = provider;
                self.save_settings();
            }
            ui.add_space(8.0);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button(format!("{}  Add provider", icon::PLUS)).clicked() {
                    self.settings.providers.push(Provider { name: format!("Provider {}", self.settings.providers.len() + 1), kind: Kind::OpenAi, base_url: "https://".into() });
                    self.settings.current = self.settings.providers.len() - 1;
                    self.save_settings();
                }
                if self.settings.providers.len() > 1 && ui.button(format!("{}  Remove this one", icon::TRASH)).clicked() {
                    let gone = self.settings.providers.remove(index);
                    let _ = secrets::set(&gone.name, "");
                    self.settings.current = 0;
                    self.save_settings();
                }
            });
            let mut local = self.settings.providers.iter().any(|p| p.kind == Kind::ClaudeCode);
            if ui.checkbox(&mut local, "Use my Claude Code (experimental)").on_hover_text("Adds your signed-in Claude Code as a provider. Off unless you turn it on.").changed() {
                if local {
                    self.settings.providers.push(Provider { name: CLAUDE_CODE.into(), kind: Kind::ClaudeCode, base_url: String::new() });
                    self.settings.current = self.settings.providers.len() - 1;
                } else {
                    self.settings.providers.retain(|p| p.kind != Kind::ClaudeCode);
                    self.settings.current = 0;
                }
                self.session = None;
                self.save_settings();
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Agents you run yourself (Claude Code, Claude Desktop and others) can work on the open part too: add `sprocky mcp` to them as an MCP server.").size(11.5).color(theme::muted()));
        });
        ui.add_space(8.0);
    }

    /// Everything waiting for review, in this tab and the others, and one button to keep it all.
    /// Returns whether the part on screen changed, and whether the other tabs' changes are to be kept too.
    fn keep_all_bar<K: Kernel>(&mut self, ui: &mut egui::Ui, engine: &mut Engine<K>, busy: bool) -> (bool, bool) {
        let here = self.review.as_ref().map_or(0, |r| r.changes);
        let (changes, tabs) = (here + self.other_changes, self.other_reviews + self.review.is_some() as usize);
        let mut pressed = false;
        egui::Frame::new().fill(theme::accent_wash()).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let what = if tabs > 1 { format!("{} in {tabs} tabs to review", count(changes, "change")) } else if self.review.is_some() { format!("{} to review", count(changes, "change")) } else { format!("{} to review in another tab", count(changes, "change")) };
                ui.label(RichText::new(what).color(theme::text()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = self.running.is_none() && !busy;
                    let tip = if self.running.is_some() { "Stop the assistant first, or wait for it to finish" } else if busy { "Finish your own edit first" } else { "" };
                    let keep = ui.add_enabled(ready, egui::Button::new(RichText::new(format!("{}  Keep all", icon::CHECKS)).color(theme::on_accent())).fill(theme::good()));
                    pressed = keep.on_hover_text(if tabs > 1 { "Keep every change the assistant made, in every tab. Each part can still undo its own." } else { "Keep every change the assistant made. One undo takes them back." }).on_disabled_hover_text(tip).clicked();
                });
            });
        });
        if !pressed {
            return (false, false);
        }
        let others = self.other_reviews > 0;
        let total = changes;
        // The part on screen is kept here; the app keeps the others, which it holds.
        if let Some(review) = self.review.take() {
            review.keep(engine);
        }
        self.items.push(Item::Info(if tabs > 1 { format!("Kept {} in {tabs} tabs. Each part undoes its own in one step.", count(total, "change")) } else { format!("Kept {}. One undo takes them all back.", count(total, "change")) }));
        (false, others)
    }

    /// The review bar and the message box. Returns whether the model changed.
    fn footer<K: Kernel>(&mut self, ui: &mut egui::Ui, engine: &mut Engine<K>, busy: bool) -> bool {
        let mut changed = false;
        if let Some(review) = &self.review {
            let changes = review.changes;
            egui::Frame::new().fill(theme::accent_wash()).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} to review", count(changes, "change"))).color(theme::text()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let ready = self.running.is_none() && !busy;
                        let tip = if self.running.is_some() { "Stop the assistant first, or wait for it to finish" } else if busy { "Finish your own edit first" } else { "" };
                        let discard = ui.add_enabled(ready, egui::Button::new(RichText::new(format!("{}  Discard", icon::X)).color(theme::bad())));
                        let keep = ui.add_enabled(ready, egui::Button::new(RichText::new(format!("{}  Keep", icon::CHECK)).color(theme::on_accent())).fill(theme::good()));
                        if discard.on_hover_text("Put the part back as it was before the assistant started").on_disabled_hover_text(tip).clicked() {
                            changed |= self.decide(engine, false);
                        } else if keep.on_hover_text("Keep these changes").on_disabled_hover_text(tip).clicked() {
                            changed |= self.decide(engine, true);
                        }
                    });
                });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let dot = |ui: &mut egui::Ui, color: Color32, what: &str| {
                    let (spot, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                    ui.painter().circle_filled(spot.center(), 4.0, color);
                    ui.label(RichText::new(what).size(11.5).color(theme::muted()));
                    ui.add_space(6.0);
                };
                if self.show_changes {
                    dot(ui, Color32::from_rgb(56, 189, 115), "added");
                    dot(ui, Color32::from_rgb(237, 84, 77), "cut away");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (glyph, tip) = if self.show_changes { (icon::EYE, "Hide the colours and see the part as it will be") } else { (icon::EYE_SLASH, "Colour what the changes added and cut away") };
                    if ui.add(egui::Button::new(RichText::new(format!("{glyph}  {}", if self.show_changes { "Hide colours" } else { "Show what changed" })).size(11.5).color(theme::muted())).frame(false)).on_hover_text(tip).clicked() {
                        self.show_changes = !self.show_changes;
                    }
                });
            });
            ui.add_space(4.0);
        }
        if !self.files.is_empty() {
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for (i, (name, text)) in self.files.iter().enumerate() {
                    ui.label(RichText::new(format!("{}  {}", icon::FILE_TEXT, short(name, 22))).size(12.0)).on_hover_text(format!("{} characters", text.chars().count()));
                    if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0).color(theme::muted())).frame(false)).on_hover_text("Remove this file").clicked() {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                self.files.remove(i);
            }
            ui.add_space(4.0);
        }
        if self.other_reviews > 0 {
            ui.label(RichText::new(format!("{}  {} with changes to review", icon::STACK, if self.other_reviews == 1 { "1 other tab".to_string() } else { format!("{} other tabs", self.other_reviews) })).size(12.0).color(theme::accent()));
            ui.add_space(4.0);
        }
        if !self.attached.is_empty() {
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for (i, picture) in self.attached.iter().enumerate() {
                    let scaled = picture.scale.map(|s| format!("  ·  1 px = {:.3} mm", s.mm_per_pixel())).unwrap_or_default();
                    let chip = ui.add(egui::Button::new(RichText::new(format!("{}  {}{scaled}", if picture.scale.is_some() { icon::RULER } else { icon::IMAGE }, short(&picture.name, 16))).size(12.0)));
                    if chip.on_hover_text(if picture.scale.is_some() { "Click to change its scale" } else { "Click to set its scale: mark two points and say how far apart they really are, so sizes read off the picture are right" }).clicked() {
                        self.scaling = Some((i, None));
                    }
                    if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0).color(theme::muted())).frame(false)).on_hover_text("Remove this picture").clicked() {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                self.attached.remove(i);
                self.scaling = None;
            }
            self.scale_window(ui.ctx());
            ui.add_space(4.0);
        }
        let running = self.running.is_some();
        if let (Some((label, _)), false) = (&self.selection, running) {
            let (glyph, tip) = if self.with_selection { (icon::CURSOR, "Sent along with your message, so “this” means what you have selected. Click to leave it out.") } else { (icon::CURSOR, "Not sent. Click to send your selection along with your message.") };
            let text = RichText::new(format!("{glyph}  {}{}", if self.with_selection { "About " } else { "Not about " }, short(label, 30))).size(12.0).color(if self.with_selection { theme::accent() } else { theme::faint() });
            if ui.add(egui::Button::new(text).frame(false)).on_hover_text(tip).clicked() {
                self.with_selection = !self.with_selection;
            }
            ui.add_space(2.0);
        } else if !running {
            ui.label(RichText::new(format!("{}  Select a face, edge or feature to talk about “this”", icon::CURSOR)).size(12.0).color(theme::faint()));
            ui.add_space(2.0);
        }
        egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            let hint = if running { "Add a note for the assistant…" } else { "Describe a part, or what to change…" };
            let field = ui.add(egui::TextEdit::multiline(&mut self.input).hint_text(hint).desired_rows(2).desired_width(f32::INFINITY).frame(egui::Frame::NONE).return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter)));
            if self.focus_input {
                field.request_focus();
                self.focus_input = !field.has_focus() && ui.input(|i| i.focused);
            }
            let enter = field.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui.add(egui::Button::new(RichText::new(icon::PAPERCLIP).size(15.0).color(theme::muted())).frame(false)).on_hover_text("Attach a drawing, photo or text file. You can also drop files on the window.").clicked() {
                    self.attach();
                }
                if ui.add(egui::Button::new(RichText::new(icon::CLIPBOARD_TEXT).size(15.0).color(theme::muted())).frame(false)).on_hover_text("Paste text or a picture from the clipboard").clicked() {
                    self.focus_input = true;
                    field.request_focus();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_send = !self.input.trim().is_empty() || !self.attached.is_empty() || !self.files.is_empty();
                    let send = ui.add_enabled(can_send, egui::Button::new(RichText::new(icon::PAPER_PLANE_TILT).size(15.0).color(if can_send { theme::on_accent() } else { theme::faint() })).fill(if can_send { theme::accent() } else { Color32::TRANSPARENT }).min_size(egui::vec2(30.0, 26.0)));
                    if send.on_hover_text(if running { "Send as a note  (Enter)" } else { "Send  (Enter)" }).clicked() || (enter && can_send) {
                        self.send();
                        self.focus_input = true;
                    }
                    if running && ui.add(egui::Button::new(RichText::new(format!("{}  Stop", icon::STOP)).color(theme::bad()))).on_hover_text("Stop the assistant. What it has made so far stays for you to review.").clicked() {
                        if let Some(run) = &self.running {
                            run.stop.store(true, Ordering::Relaxed);
                        }
                    }
                });
            });
        });
        changed
    }

    fn attach(&mut self) {
        for path in rfd::FileDialog::new().pick_files().unwrap_or_default() {
            self.take_file(&path);
        }
    }

    /// Attach a file: a picture to look at, or text to read. Returns false for a part or assembly, which is opened instead.
    fn take_file(&mut self, path: &std::path::Path) -> bool {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        if kind == "json" && (name.ends_with(".sprocky.json") || name.ends_with(".assembly.json")) {
            return false;
        }
        match std::fs::read(path) {
            Err(e) => self.items.push(Item::Error(format!("Could not read {name}: {e}"))),
            Ok(bytes) if matches!(kind.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") => match Picture::load(&name, &bytes) {
                Ok(picture) => self.take_picture(picture),
                Err(e) => self.items.push(Item::Error(e)),
            },
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) if text.len() <= 200_000 => self.files.push((name, text)),
                Ok(_) => self.items.push(Item::Info(format!("{name} is too long to send (over 200,000 characters)."))),
                Err(_) => self.items.push(Item::Info(format!("{name} is not a picture or a text file, so the assistant cannot read it."))),
            },
        }
        true
    }

    fn take_picture(&mut self, picture: Picture) {
        if !self.settings.vision {
            // A picture is no use unless pictures are sent.
            self.settings.vision = true;
            self.save_settings();
            self.items.push(Item::Info("Pictures turned on, so the assistant can see what you attach. It needs a model that accepts images.".into()));
        }
        self.attached.push(picture);
        // Straight to its scale: a picture with one is worth far more to the assistant.
        self.scaling = Some((self.attached.len() - 1, None));
    }

    /// Pictures pasted from the clipboard and files dropped on the window.
    fn take_dropped(&mut self, ctx: &egui::Context, outcome: &mut Outcome) {
        let (pasted, dropped) = ctx.input(|i| (i.events.iter().filter_map(|e| if let egui::Event::PasteImage(image) = e { Some(image.clone()) } else { None }).collect::<Vec<_>>(), i.raw.dropped_files.clone()));
        for image in pasted {
            let rgba: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            let mut png = std::io::Cursor::new(Vec::new());
            let encoded = image::RgbaImage::from_raw(image.resolution()[0] as u32, image.resolution()[1] as u32, rgba).ok_or("the picture on the clipboard is damaged".to_string()).and_then(|i| image::DynamicImage::ImageRgba8(i).write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string()));
            match encoded.and_then(|()| Picture::load("pasted picture.png", png.get_ref())) {
                Ok(picture) => self.take_picture(picture),
                Err(e) => self.items.push(Item::Error(e)),
            }
        }
        for file in dropped {
            let path = file.path().to_path_buf();
            if !path.as_os_str().is_empty() && !self.take_file(&path) {
                outcome.open.push(path);
            }
        }
    }

    /// The window for setting a picture's scale: click two points, type the real distance between them.
    fn scale_window(&mut self, ctx: &egui::Context) {
        let Some((index, first)) = self.scaling else { return };
        let Some(picture) = self.attached.get_mut(index) else {
            self.scaling = None;
            return;
        };
        let texture = picture.texture(ctx);
        let [w, h] = picture.size.map(|v| v as f32);
        let room = ctx.content_rect().size() - egui::vec2(120.0, 240.0);
        let zoom = (room.x / w).min(room.y / h).min(1.0).max(0.05);
        let (mut open, mut done, mut first) = (true, false, first);
        egui::Window::new(format!("Scale of {}", short(&picture.name, 40))).open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let step = match (first, &picture.scale) {
                (None, None) => "Click one end of something whose real size you know.",
                (Some(_), _) => "Now click its other end.",
                (None, Some(_)) => "Type the real distance between the two points. Click the picture to mark them again.",
            };
            ui.label(RichText::new(step).color(theme::text()));
            ui.add_space(4.0);
            let (rect, response) = ui.allocate_exact_size(egui::vec2(w, h) * zoom, egui::Sense::click());
            ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            let to_screen = |p: [f32; 2]| rect.min + egui::vec2(p[0], p[1]) * zoom;
            if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                let p = [((at.x - rect.min.x) / zoom).clamp(0.0, w), ((at.y - rect.min.y) / zoom).clamp(0.0, h)];
                match first.take() {
                    None => {
                        first = Some(p);
                        picture.scale = None;
                    }
                    Some(a) if (a[0] - p[0]).hypot(a[1] - p[1]) > 2.0 => picture.scale = Some(Scale { a, b: p, mm: 100.0 }),
                    Some(a) => first = Some(a),
                }
            }
            // The marks: a line with a ring at each end, dark with a light edge so it shows on any picture.
            let ring = |at: egui::Pos2| {
                ui.painter().circle_stroke(at, 6.0, Stroke::new(3.0, Color32::WHITE));
                ui.painter().circle_stroke(at, 6.0, Stroke::new(1.5, theme::accent()));
            };
            if let Some(a) = first {
                ring(to_screen(a));
                if let Some(hover) = response.hover_pos() {
                    ui.painter().line_segment([to_screen(a), hover], Stroke::new(1.5, theme::accent()));
                }
                ui.ctx().request_repaint();
            }
            if let Some(scale) = &picture.scale {
                ui.painter().line_segment([to_screen(scale.a), to_screen(scale.b)], Stroke::new(4.0, Color32::WHITE));
                ui.painter().line_segment([to_screen(scale.a), to_screen(scale.b)], Stroke::new(2.0, theme::accent()));
                ring(to_screen(scale.a));
                ring(to_screen(scale.b));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if let Some(scale) = &mut picture.scale {
                    ui.label("These two points are");
                    let field = ui.add(egui::DragValue::new(&mut scale.mm).speed(0.5).range(0.001..=1.0e6).suffix(" mm").custom_formatter(|v, _| crate::sketch_ui::format_value(v)).custom_parser(crate::sketch_ui::parse_value).update_while_editing(false).min_size(egui::vec2(96.0, theme::HIT)));
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        done = true;
                    }
                    ui.label("apart");
                    ui.label(RichText::new(format!("·  1 px = {:.3} mm  ·  the picture is about {} × {} mm", scale.mm_per_pixel(), crate::sketch_ui::format_value((w as f64 * scale.mm_per_pixel()).round()), crate::sketch_ui::format_value((h as f64 * scale.mm_per_pixel()).round()))).color(theme::muted()));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Done").color(theme::on_accent())).fill(theme::accent())).clicked() {
                        done = true;
                    }
                    if picture.scale.is_some() && ui.button("No scale").on_hover_text("Send the picture without a scale").clicked() {
                        picture.scale = None;
                        first = None;
                    }
                });
            });
        });
        self.scaling = (open && !done).then_some((index, first));
    }

    pub fn demo(&mut self, settings: bool) {
        self.open = true;
        self.show_settings = settings;
        self.settings.vision = true;
        self.plan = [("Base plate", "60 × 40 × 8 mm, four 6 mm holes"), ("Upright", "A 6 mm wall, 60 mm tall, edge to edge"), ("Top tube", "20 mm outside, 14 mm bore, along the wall"), ("Windows", "Two openings in the wall to save weight")].iter().map(|(t, d)| Block { title: t.to_string(), detail: d.to_string() }).collect();
        self.active_block = 4;
        let step = |title: &str, detail: &str, ok: bool, feature: Option<&str>| Item::Step(Step { title: title.into(), detail: detail.into(), ok, feature: feature.map(str::to_string), checkpoint: feature.map(|_| 0), undone: false, from: None, doc: 0 });
        self.items = vec![
            Item::User { text: "A bracket: 60 × 40 base with four holes, an upright wall, and a 20 mm tube across the top".into(), images: 0, history_at: 0 },
            Item::Plan,
            step("Added extrusion “Top tube”", "55.2 cm³ · 60 × 78 × 40 mm", true, Some("Top tube")),
            step("Added cut “Bore”", "46.0 cm³ · 60 × 78 × 40 mm", true, Some("Bore")),
            Item::Note { text: "add two windows in the wall to save weight".into(), delivered: true },
            step("Added cut “Windows”", "40.6 cm³ · 60 × 78 × 40 mm", true, Some("Windows")),
            step("Checked how it would 3D print", "", true, None),
            // For a picture of a table in a reply.
            Item::Assistant(if std::env::var("SPROCKY_DEMO").as_deref() == Ok("chattable") {
                "The wall now has **two windows**. What changed:\n\n| | Before | After |\n|---|---|---|\n| Volume | 46.0 cm³ | **40.6 cm³** |\n| Mass in PLA | 57 g | 50 g |\n| Overhang on its side | 0 mm² | 0 mm² |\n\nIt still prints without support lying on its side.".into()
            } else {
                "The wall now has **two windows**, 16 × 28 mm each, which saves about *12%* of the material.\n\nFor printing:\n- lay it on its side (`+z` up): the tube and windows then need no support\n- the plate holes will bridge at 6 mm".into()
            }),
        ];
        self.review = Some(Review { checkpoint: 0, changes: 3 });
        if settings {
            // For a picture of the scale window: a made-up drawing with its scale set.
            let mut drawing = image::RgbImage::from_pixel(900, 600, image::Rgb([250, 250, 247]));
            for (x0, y0, x1, y1) in [(150u32, 150u32, 750u32, 153u32), (150, 450, 750, 453), (150, 150, 153, 453), (747, 150, 750, 453), (150, 500, 750, 502)] {
                for x in x0..x1 {
                    for y in y0..y1 {
                        drawing.put_pixel(x, y, image::Rgb([40, 44, 52]));
                    }
                }
            }
            let mut bytes = std::io::Cursor::new(Vec::new());
            let _ = image::DynamicImage::ImageRgb8(drawing).write_to(&mut bytes, image::ImageFormat::Png);
            if let Ok(mut picture) = Picture::load("bracket drawing.png", bytes.get_ref()) {
                picture.scale = Some(Scale { a: [150.0, 501.0], b: [750.0, 501.0], mm: 120.0 });
                self.attached = vec![picture];
                self.scaling = Some((0, None));
                self.show_settings = false;
                self.review = None;
                return;
            }
        }
        let (notes, _) = channel();
        let (_, events) = channel();
        self.running = Some(Running { stop: Arc::new(AtomicBool::new(false)), notes, events });
    }
}


pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Write a file so that it is never found half-written: beside it first, then moved into place.
fn write_whole(file: &std::path::Path, text: &str) {
    let part = file.with_extension("part");
    if std::fs::write(&part, text).is_ok() && std::fs::rename(&part, file).is_err() {
        let _ = std::fs::write(file, text);
        let _ = std::fs::remove_file(&part);
    }
}

fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(most - 1).collect::<String>())
    }
}

/// What a command does, in a few words, and the feature it touches.
fn describe(command: &Value) -> (String, Option<String>) {
    let feature = &command["feature"];
    let id = feature["id"].as_str().or(command["id"].as_str()).unwrap_or("?").to_string();
    let kind = match feature["type"].as_str().unwrap_or_default() {
        "extrude" if feature["op"] == "cut" => "cut",
        "extrude" => "extrusion",
        "linear_pattern" | "circular_pattern" => "pattern",
        "" => "feature",
        other => other,
    };
    let title = match command["cmd"].as_str().unwrap_or_default() {
        "add" => format!("Added {kind} “{id}”"),
        "update" => format!("Changed {kind} “{id}”"),
        "delete" => format!("Removed “{id}”"),
        "suppress" if command["suppressed"] == false => format!("Switched “{id}” back on"),
        "suppress" => format!("Switched “{id}” off"),
        "state" => return ("Read the part".into(), None),
        other => return (format!("Tried “{other}”"), None),
    };
    (title, (command["cmd"] != "delete").then_some(id))
}

/// The result of a command in one line: the body's size, how a sketch is constrained, or what went wrong.
fn summarize(response: &Value) -> String {
    if let Some(error) = response.get("error").filter(|e| !e.is_null()) {
        return format!("{} {}", error["message"].as_str().unwrap_or("It failed."), error["hint"].as_str().unwrap_or_default()).trim().to_string();
    }
    if let Some(sketch) = response.get("sketch").filter(|s| !s.is_null()) {
        return match sketch["dof"].as_u64() {
            Some(0) => "Fully defined".into(),
            Some(n) => format!("Under defined: {n} free"),
            None => String::new(),
        };
    }
    let body = &response["body"];
    let (Some(volume), Some(low), Some(high)) = (body["volume"].as_f64(), body["bbox_min"].as_array(), body["bbox_max"].as_array()) else { return String::new() };
    let size: Vec<String> = low.iter().zip(high).map(|(a, b)| crate::sketch_ui::format_value(((b.as_f64().unwrap_or(0.0) - a.as_f64().unwrap_or(0.0)) * 100.0).round() / 100.0)).collect();
    format!("{:.1} cm³ · {} mm", volume / 1000.0, size.join(" × "))
}

/// Draw one step. Returns whether it was clicked.
fn step_card(ui: &mut egui::Ui, step: &Step, latest: bool) -> bool {
    let minor = step.checkpoint.is_none() && step.ok;
    if minor {
        // Reading and looking change nothing: a quiet line is enough.
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::EYE).size(12.0).color(theme::faint()));
            ui.label(RichText::new(match &step.from {
                Some(from) => format!("{} · {from}", step.title),
                None => step.title.clone(),
            }).size(12.0).color(theme::muted()));
        });
        return false;
    }
    let (glyph, color) = if !step.ok {
        (icon::WARNING_CIRCLE, theme::bad())
    } else if step.undone {
        (icon::ARROW_COUNTER_CLOCKWISE, theme::faint())
    } else {
        (icon::CHECK_CIRCLE, theme::good())
    };
    let frame = egui::Frame::new()
        .fill(if step.ok { theme::raised() } else { theme::bad().gamma_multiply(0.07) })
        .stroke(Stroke::new(1.0, if latest && step.ok { theme::accent() } else { theme::border() }))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 6));
    let card = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(glyph).size(15.0).color(color));
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 26.0);
                    let mut title = RichText::new(&step.title).color(if step.undone { theme::muted() } else { theme::text() });
                    if step.undone {
                        title = title.strikethrough();
                    }
                    ui.label(title);
                    let mut detail = step.detail.clone();
                    if step.undone {
                        detail = "Undone".into();
                    }
                    if let Some(from) = &step.from {
                        detail = if detail.is_empty() { from.clone() } else { format!("{detail} · {from}") };
                    }
                    if !detail.is_empty() {
                        ui.label(RichText::new(detail).size(12.0).color(if step.ok { theme::muted() } else { theme::bad() }));
                    }
                });
            });
        })
        .response;
    ui.add_space(4.0);
    step.feature.is_some() && !step.undone && card.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprocky_occt::OcctKernel;

    fn chat() -> Chat {
        std::env::set_var("SPROCKY_CONFIG_DIR", std::env::temp_dir().join(format!("sprocky-chat-test-{}", std::process::id())));
        Chat::new(&egui::Context::default())
    }

    /// Send a tool call the way an agent's worker does, and return its answer.
    fn call(chat: &mut Chat, engine: &mut Engine<OcctKernel>, from: &str, tool: &str, args: Value) -> (ToolResult, bool) {
        let (reply, answer) = channel();
        chat.request_sender.send(link::Request { tool: tool.into(), args, from: from.into(), reply }).unwrap();
        let changed = chat.pump(engine, false).changed;
        (answer.try_recv().expect("answered in the same frame"), changed)
    }

    fn plate() -> Value {
        json!([
            {"cmd": "add", "feature": {"id": "Base sketch", "type": "sketch", "plane": "xy", "profiles": [{"outer": {"type": "rect", "min": [0, 0], "max": [60, 40]}}]}},
            {"cmd": "add", "feature": {"id": "Base plate", "type": "extrude", "sketch": "Base sketch", "extent": {"type": "blind", "distance": 10}, "op": "add"}},
            {"cmd": "add", "feature": {"id": "Hole sketch", "type": "sketch", "plane": "xy", "profiles": [{"outer": {"type": "circle", "center": [20, 20], "radius": 6}}]}},
            {"cmd": "add", "feature": {"id": "Hole", "type": "extrude", "sketch": "Hole sketch", "extent": {"type": "through_all_both"}, "op": "cut"}}
        ])
    }

    fn steps(chat: &Chat) -> Vec<(&str, bool, bool)> {
        chat.items.iter().filter_map(|i| if let Item::Step(s) = i { Some((s.title.as_str(), s.ok, s.undone)) } else { None }).collect()
    }

    #[test]
    fn changes_show_as_steps_and_wait_for_review() {
        let (mut chat, mut engine) = (chat(), Engine::new(OcctKernel));
        let (planned, changed) = call(&mut chat, &mut engine, "chat", "plan", json!({"blocks": [{"title": "Base plate", "detail": "60 × 40 × 10"}, {"title": "Hole"}]}));
        assert!(planned.ok && !changed && chat.plan.len() == 2 && !chat.reviewing());

        let (built, changed) = call(&mut chat, &mut engine, "chat", "apply", json!({"block": 2, "commands": plate()}));
        assert!(built.ok && changed, "{}", built.text);
        assert_eq!(serde_json::from_str::<Value>(&built.text).unwrap().as_array().unwrap().len(), 4, "the agent gets one result per command");
        assert_eq!(steps(&chat).iter().map(|s| s.0).collect::<Vec<_>>(), ["Added sketch “Base sketch”", "Added extrusion “Base plate”", "Added sketch “Hole sketch”", "Added cut “Hole”"]);
        let Some(Item::Step(plate)) = chat.items.iter().find(|i| matches!(i, Item::Step(s) if s.title.contains("Base plate"))) else { panic!() };
        assert_eq!((plate.detail.as_str(), plate.feature.as_deref()), ("24.0 cm³ · 60 × 40 × 10 mm", Some("Base plate")));
        assert_eq!((chat.active_block, chat.review.as_ref().map(|r| r.changes)), (2, Some(4)));

        // A failed command is a step too, says why, and is not counted as a change.
        let (bad, changed) = call(&mut chat, &mut engine, "chat", "apply", json!({"commands": [{"cmd": "add", "feature": {"id": "Round", "type": "fillet", "edges": [[500, 500, 500]], "radius": 2}}]}));
        assert!(!bad.ok && !changed);
        let last = steps(&chat).pop().unwrap();
        assert_eq!((last.0, last.1), ("Added fillet “Round”", false));
        assert_eq!(chat.review.as_ref().map(|r| r.changes), Some(4));

        // Stepping back to before the hole drops its two steps and leaves the plate; the agent is told.
        let hole = chat.items.iter().position(|i| matches!(i, Item::Step(s) if s.title.contains("Hole sketch"))).unwrap();
        assert!(chat.undo_from(&mut engine, hole));
        assert_eq!(engine.features().iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["Base sketch", "Base plate"]);
        assert_eq!(steps(&chat).iter().map(|s| s.2).collect::<Vec<_>>(), [false, false, true, true, false]);
        assert_eq!(chat.review.as_ref().map(|r| r.changes), Some(2));
        assert!(chat.carry[0].contains("Hole sketch"));

        // Keeping makes the lot one undo step.
        assert!(!chat.decide(&mut engine, true) && !chat.reviewing());
        engine.apply(sprocky_core::Command::Undo);
        assert!(engine.features().is_empty());
    }

    /// The whole loop: a message goes to a provider (a stand-in that answers in the OpenAI style),
    /// its tool calls change the part, its words land in the chat, and a failure is shown and recoverable.
    #[test]
    fn a_message_runs_through_a_provider_and_back() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let chunk = |delta: Value| format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": delta}]}));
        let call = chunk(json!({"content": "Building the plate."})) + &chunk(json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "apply", "arguments": json!({"block": 1, "commands": plate()}).to_string()}}]})) + "data: [DONE]\n\n";
        let replies = vec![call, chunk(json!({"content": "Done: a 60 × 40 × 10 plate with one hole."})) + "data: [DONE]\n\n"];
        std::thread::spawn(move || {
            for (stream, reply) in listener.incoming().flatten().zip(replies) {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                let mut stream = stream;
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            }
            // After the two canned replies the listener closes, so a third request fails.
        });

        let (mut chat, mut engine) = (chat(), Engine::new(OcctKernel));
        chat.settings.providers = vec![Provider { name: "Stand-in".into(), kind: Kind::OpenAi, base_url: url }];
        chat.settings.current = 0;
        // No model chosen yet: nothing is sent, and the message is kept.
        chat.input = "A plate with a hole".into();
        chat.send();
        assert!(chat.running.is_none() && chat.input == "A plate with a hole" && matches!(chat.items.last(), Some(Item::Info(_))));
        chat.settings.models.insert("Stand-in".into(), "some-model".into());
        chat.send();
        let run_to_end = |chat: &mut Chat, engine: &mut Engine<OcctKernel>| {
            let started = std::time::Instant::now();
            while chat.running.is_some() {
                chat.pump(engine, false);
                std::thread::sleep(std::time::Duration::from_millis(5));
                assert!(started.elapsed().as_secs() < 30, "the turn never finished");
            }
        };
        run_to_end(&mut chat, &mut engine);
        assert_eq!(engine.features().len(), 4);
        assert_eq!(steps(&chat).len(), 4);
        let said: Vec<&str> = chat.items.iter().filter_map(|i| if let Item::Assistant(t) = i { Some(t.as_str()) } else { None }).collect();
        assert_eq!(said, ["Building the plate.", "Done: a 60 × 40 × 10 plate with one hole."]);
        assert_eq!((chat.history.len(), chat.review.as_ref().map(|r| r.changes)), (4, Some(4)));

        // The provider goes away: the error is shown, and the message comes back to be sent again.
        chat.input = "Now round the corners".into();
        chat.send();
        run_to_end(&mut chat, &mut engine);
        assert!(matches!(chat.items.last(), Some(Item::Error(e)) if e.contains("Stand-in")), "the failure names the provider");
        assert_eq!((chat.input.as_str(), chat.history.len()), ("Now round the corners", 4));

        // Trying the first message again discards what it made before asking anew.
        chat.items.truncate(chat.items.iter().rposition(|i| matches!(i, Item::User { .. })).unwrap());
        chat.input.clear();
        assert!(chat.try_again(&mut engine));
        assert!(engine.features().is_empty() && chat.history.len() == 1 && chat.running.is_some());
        run_to_end(&mut chat, &mut engine);
        link::close();
    }

    #[test]
    fn changes_waiting_in_another_tab_are_kept_there() {
        let (mut chat, mut first, mut second) = (chat(), Engine::new(OcctKernel), Engine::new(OcctKernel));
        assert!(call(&mut chat, &mut first, "chat", "apply", json!({"commands": plate()})).0.ok);
        // The tab is put aside with its changes still waiting; the assistant goes on in another.
        let waiting = chat.take_review().expect("changes to review");
        assert!(call(&mut chat, &mut second, "chat", "apply", json!({"commands": plate()})).0.ok);
        assert_eq!((waiting.changes(), chat.review.as_ref().map(|r| r.changes())), (4, Some(4)));
        // Kept from wherever the person is, they become one undo step in the part they were made to.
        assert_eq!(waiting.keep(&mut first), 4);
        first.apply(sprocky_core::Command::Undo);
        assert!(first.features().is_empty() && second.features().len() == 4);
    }

    #[test]
    fn a_session_is_never_lost() {
        std::env::remove_var("SPROCKY_DEMO");
        let (mut chat, mut engine) = (chat(), Engine::new(OcctKernel));
        let home = std::env::temp_dir().join(format!("sprocky-session-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (first, second) = (home.join("Gearbox"), home.join("Clamp"));
        chat.project = Some(first.clone());
        chat.pump(&mut engine, false);

        // The message is on disk as soon as it is sent, before any answer: closing the app now loses nothing.
        chat.items.push(Item::User { text: "Make the housing".into(), images: 0, history_at: 0 });
        chat.history.push(Msg::user("Make the housing"));
        chat.pump(&mut engine, false);
        let file = chat.session_file.clone().expect("written at once");
        assert!(std::fs::read_to_string(&file).unwrap().contains("Make the housing"));
        // It follows the answer as it grows, and there is a plain-text copy to read.
        chat.items.push(Item::Assistant("The housing is 80 mm".into()));
        chat.pump(&mut engine, false);
        assert!(std::fs::read_to_string(file.with_extension("md")).unwrap().contains("## Assistant\n\nThe housing is 80 mm"));
        assert!(!file.with_extension("part").exists());

        // The app is closed mid-answer and opened again on the project: the conversation is back, and can go on.
        let mut again = self::chat();
        again.project = Some(first.clone());
        again.pump(&mut engine, false);
        assert!(matches!(&again.items[1], Item::Assistant(t) if t.contains("80 mm")), "brought back on opening");
        assert!(matches!(again.items.last(), Some(Item::Info(t)) if t.starts_with("Your last session")));
        assert_eq!(again.session_file.as_ref(), Some(&file));
        assert!(again.history.last().unwrap().assistant, "the cut-off answer is closed, so the exchange can continue");
        // Only looking at it wrote nothing new.
        assert_eq!(again.sessions().len(), 1);
        // Carrying on keeps everything that was there, steps included.
        again.items.insert(2, Item::Info(format!("{}  Housing body", icon::CHECK)));
        again.items.push(Item::User { text: "Add the flange".into(), images: 0, history_at: 2 });
        again.pump(&mut engine, false);
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(kept.contains("Make the housing") && kept.contains(r#"["step","Housing body"]"#) && kept.contains("Add the flange"));

        // + finishes it and starts an empty one; it stays listed, and is no longer the one brought back.
        again.start_new_session();
        assert!(again.items.is_empty() && again.session_file.is_none());
        assert_eq!(again.sessions().iter().map(|s| s.3).collect::<Vec<_>>(), [true]);
        let mut third = self::chat();
        third.project = Some(first.clone());
        third.pump(&mut engine, false);
        assert!(third.items.is_empty() && third.sessions().len() == 1);

        // A conversation begun before there was a project moves into the project made for it.
        let mut fresh = self::chat();
        fresh.project = None;
        fresh.pump(&mut engine, false);
        fresh.new_chat();
        fresh.items.push(Item::User { text: "Design a clamp".into(), images: 0, history_at: 0 });
        fresh.pump(&mut engine, false);
        let unfiled = fresh.session_file.clone().unwrap();
        assert!(unfiled.exists() && !unfiled.starts_with(&home));
        fresh.project = Some(second.clone());
        fresh.pump(&mut engine, false);
        assert!(fresh.session_file.as_ref().unwrap().starts_with(second.join(".sprocky/sessions")) && !unfiled.exists());
        assert_eq!(fresh.sessions()[0].1, "Design a clamp");

        // Going to another project leaves it there and shows that project's own.
        fresh.project = Some(first.clone());
        fresh.pump(&mut engine, false);
        assert!(fresh.items.is_empty(), "the gearbox's last session was finished");
        fresh.project = Some(second.clone());
        fresh.pump(&mut engine, false);
        assert!(matches!(&fresh.items[0], Item::User { text, .. } if text == "Design a clamp"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn notes_and_sessions_are_kept_with_the_project() {
        let (mut chat, mut engine) = (chat(), Engine::new(OcctKernel));
        let folder = std::env::temp_dir().join(format!("sprocky-memory-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        chat.project = Some(folder.clone());
        // The assistant notes a fact; it lands in the project's notes file.
        let (noted, changed) = call(&mut chat, &mut engine, "chat", "remember", json!({"fact": "The bracket mounts with M5 screws."}));
        assert!(noted.ok && !changed);
        assert_eq!(std::fs::read_to_string(folder.join(".sprocky/notes.md")).unwrap(), "- The bracket mounts with M5 screws.\n");

        // A conversation is saved without its pictures, listed, and comes back ready to continue.
        chat.items = vec![Item::User { text: "Make the bracket".into(), images: 1, history_at: 0 }, Item::Assistant("Done: **60 mm** wide.".into())];
        chat.history = vec![Msg { assistant: false, parts: vec![Part::Text("Make the bracket".into()), Part::Image { mime: "image/png".into(), data: "AAAA".into() }] }, Msg { assistant: true, parts: vec![Part::Text("Done: **60 mm** wide.".into())] }];
        std::env::remove_var("SPROCKY_DEMO");
        chat.save_session(false);
        let listed = chat.sessions();
        assert_eq!((listed.len(), listed[0].1.as_str()), (1, "Make the bracket"));
        assert!(!std::fs::read_to_string(&listed[0].0).unwrap().contains("AAAA"));
        chat.new_chat();
        assert!(chat.items.is_empty() && chat.session_file.is_none());
        chat.load_session(&listed[0].0);
        assert!(matches!(&chat.items[1], Item::Assistant(t) if t.contains("60 mm")));
        assert_eq!((chat.history.len(), chat.session_file.as_ref()), (2, Some(&listed[0].0)));
        // Saving again updates the same file instead of making a second.
        chat.save_session(false);
        assert_eq!(chat.sessions().len(), 1);

        // Research goes in the knowledge folder, and can be listed and read back.
        let (wrote, _) = call(&mut chat, &mut engine, "chat", "knowledge", json!({"name": "Cycloidal drive geometry", "content": "# Cycloidal drive geometry\nRing pins = lobes + 1. See [[NEMA 34 motor]].\nSource: https://example.org/cycloid"}));
        assert!(wrote.ok && folder.join(".sprocky/knowledge/Cycloidal drive geometry.md").exists());
        let (listed_notes, _) = call(&mut chat, &mut engine, "chat", "knowledge", json!({}));
        assert!(listed_notes.text.contains("Cycloidal drive geometry: Cycloidal drive geometry"));
        let (read, _) = call(&mut chat, &mut engine, "chat", "knowledge", json!({"name": "Cycloidal drive geometry"}));
        assert!(read.text.contains("lobes + 1"));
        assert!(!call(&mut chat, &mut engine, "chat", "knowledge", json!({"name": "../../secrets"})).0.ok, "names cannot leave the folder");

        // A new session starts by being told what is in the project: its parts, its notes and its knowledge.
        std::fs::write(folder.join("disc.sprocky.json"), "{}").unwrap();
        std::fs::write(folder.join("drive.assembly.json"), "{}").unwrap();
        chat.new_chat();
        let overview = chat.project_overview().unwrap();
        assert!(overview.contains("Parts in it (1): disc") && overview.contains("Assemblies: drive") && overview.contains("M5 screws") && overview.contains("- Cycloidal drive geometry"), "{overview}");
        // A part that is not there is said to be missing, not guessed at.
        assert!(!call(&mut chat, &mut engine, "chat", "inspect_part", json!({"name": "gear"})).0.ok);
        let _ = std::fs::remove_dir_all(folder);
        link::close();
    }

    #[test]
    fn discarding_puts_the_part_back_and_other_agents_are_named() {
        let (mut chat, mut engine) = (chat(), Engine::new(OcctKernel));
        // The person's own work comes first and must survive.
        let own = &plate().as_array().unwrap()[..2].to_vec();
        for command in own {
            assert!(engine.apply(serde_json::from_value(command.clone()).unwrap()).ok);
        }
        let rest = plate().as_array().unwrap()[2..].to_vec();
        assert!(chat.open, "the panel starts open");
        chat.open = false;
        let (built, _) = call(&mut chat, &mut engine, "Claude Code", "apply", json!({"commands": rest}));
        assert!(built.ok && chat.open, "work from outside opens the panel so it is seen");
        assert!(chat.items.iter().any(|i| matches!(i, Item::Step(s) if s.from.as_deref() == Some("Claude Code"))));
        // Reaching for files is refused here.
        let (refused, _) = call(&mut chat, &mut engine, "Claude Code", "apply", json!({"commands": [{"cmd": "clear"}]}));
        assert!(!refused.ok && engine.features().len() == 4);

        assert!(chat.decide(&mut engine, false));
        assert_eq!(engine.features().len(), 2, "only the agent's work is gone");
        assert!(steps(&chat).iter().filter(|s| s.1).all(|s| s.2));
        assert!(chat.carry[0].contains("discarded"));

        // An agent that cannot be sent pictures fetches the ones attached to the latest message.
        let (none, _) = call(&mut chat, &mut engine, "chat", "attachments", json!({}));
        assert!(none.ok && none.pictures.is_empty());
        chat.sent_pictures = vec![tools::Picture { mime: "image/jpeg".into(), data: "AAAA".into() }];
        let (some, changed) = call(&mut chat, &mut engine, "chat", "attachments", json!({}));
        assert!(!changed && some.pictures == chat.sent_pictures);

        // While the person is mid-edit, calls wait their turn.
        let (reply, answer) = channel();
        chat.request_sender.send(link::Request { tool: "get_part".into(), args: json!({}), from: "chat".into(), reply }).unwrap();
        chat.pump(&mut engine, true);
        assert!(answer.try_recv().is_err());
        chat.pump(&mut engine, false);
        assert!(answer.try_recv().unwrap().ok);
        link::close();
    }
}
