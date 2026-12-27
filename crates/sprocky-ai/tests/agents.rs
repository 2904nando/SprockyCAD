//! Agents working on a part: through the tools directly, through the MCP
//! server, through the link to the app, and through each kind of provider
//! (against a stand-in server that answers the way the real ones do).

use serde_json::{json, Value};
use sprocky_ai::provider::{self, Event, Kind, Msg, Part, Provider, Turn};
use sprocky_ai::tools::{self, EngineHost, Host, Reach, ToolResult};
use sprocky_ai::{link, mcp};
use sprocky_core::Engine;
use sprocky_occt::OcctKernel;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

fn plate() -> Value {
    json!([
        {"cmd": "add", "feature": {"id": "Base sketch", "type": "sketch", "plane": "xy", "profiles": [{"outer": {"type": "rect", "min": [0, 0], "max": [60, 40]}}]}},
        {"cmd": "add", "feature": {"id": "Base plate", "type": "extrude", "sketch": "Base sketch", "extent": {"type": "blind", "distance": 10}, "op": "add"}}
    ])
}

#[test]
fn tools_build_a_part_and_refuse_what_is_out_of_reach() {
    let mut engine = Engine::new(OcctKernel);
    let built = tools::run(&mut engine, Reach::Model, "apply", &json!({"block": 1, "commands": plate()}));
    assert!(built.ok, "{}", built.text);
    let results: Value = serde_json::from_str(&built.text).unwrap();
    assert!((results[1]["body"]["volume"].as_f64().unwrap() - 24000.0).abs() < 1e-6);

    // The part can be read back in full, and looked at.
    let part: Value = serde_json::from_str(&tools::run(&mut engine, Reach::Model, "get_part", &json!({})).text).unwrap();
    assert_eq!(part["features"].as_array().unwrap().len(), 2);
    let picture = tools::run(&mut engine, Reach::Model, "look", &json!({"view": [1, 1, 1]}));
    assert!(picture.ok && picture.pictures.len() == 1 && picture.pictures[0].mime == "image/png" && picture.pictures[0].data.starts_with("iVBOR"));
    assert!(tools::run(&mut engine, Reach::Model, "guide", &json!({})).text.contains("extrude"));

    // A plate prints flat on either big face with no support; standing on an edge is taller and touches less.
    let check: Value = serde_json::from_str(&tools::run(&mut engine, Reach::Model, "print_check", &json!({})).text).unwrap();
    let best = &check["recommended"];
    assert!(best["up"] == "+z" || best["up"] == "-z", "{best}");
    assert_eq!((best["height_mm"].as_f64(), best["bed_contact_mm2"].as_f64(), best["overhang_mm2"].as_f64()), (Some(10.0), Some(2400.0), Some(0.0)));
    assert!(check["verdict"].as_str().unwrap().contains("without support"));
    let on_edge = check["all_ways_up"].as_array().unwrap().iter().find(|w| w["up"] == "+x").unwrap();
    assert_eq!((on_edge["height_mm"].as_f64(), on_edge["bed_contact_mm2"].as_f64()), (Some(60.0), Some(400.0)));
    // A table (a top on a narrower leg) overhangs when the top is up, and not when it is on the bed.
    let mut table = Engine::new(OcctKernel);
    assert!(tools::run(&mut table, Reach::Model, "apply", &json!({"commands": [
        {"cmd": "add", "feature": {"id": "Leg sketch", "type": "sketch", "plane": "xy", "profiles": [{"outer": {"type": "rect", "min": [20, 10], "max": [40, 30]}}]}},
        {"cmd": "add", "feature": {"id": "Leg", "type": "extrude", "sketch": "Leg sketch", "extent": {"type": "blind", "distance": 30}, "op": "add"}},
        {"cmd": "add", "feature": {"id": "Top sketch", "type": "sketch", "plane": {"offset": {"plane": "xy", "distance": 30}}, "profiles": [{"outer": {"type": "rect", "min": [0, 0], "max": [60, 40]}}]}},
        {"cmd": "add", "feature": {"id": "Top", "type": "extrude", "sketch": "Top sketch", "extent": {"type": "blind", "distance": 5}, "op": "add"}}]})).ok);
    let check: Value = serde_json::from_str(&tools::run(&mut table, Reach::Model, "print_check", &json!({})).text).unwrap();
    let way = |up: &str| check["all_ways_up"].as_array().unwrap().iter().find(|w| w["up"] == up).unwrap().clone();
    assert_eq!(way("+z")["overhang_mm2"].as_f64(), Some(2000.0), "the underside of the top, less the leg: {check}");
    assert_eq!((way("-z")["overhang_mm2"].as_f64(), way("-z")["bed_contact_mm2"].as_f64()), (Some(0.0), Some(2400.0)));
    assert_eq!(check["recommended"]["up"], "-z");

    // A failing command stops the list, says why, and leaves the part as it was.
    let bad = tools::run(&mut engine, Reach::Model, "apply", &json!({"commands": [
        {"cmd": "add", "feature": {"id": "Hole", "type": "extrude", "sketch": "No such sketch", "extent": {"type": "through_all"}, "op": "cut"}},
        {"cmd": "delete", "id": "Base plate"}]}));
    assert!(!bad.ok);
    let results: Value = serde_json::from_str(&bad.text).unwrap();
    assert_eq!(results.as_array().unwrap().len(), 1);
    assert!(results[0]["error"]["message"].is_string());
    assert_eq!(engine.features().len(), 2);

    // The chat's agent cannot touch files or wipe the part; one the person runs themselves can.
    let path = std::env::temp_dir().join(format!("sprocky-ai-test-{}.json", std::process::id()));
    let save = json!({"commands": [{"cmd": "save", "path": path}]});
    let refused = tools::run(&mut engine, Reach::Model, "apply", &save);
    assert!(!refused.ok && refused.text.contains("not_allowed") && !path.exists());
    assert!(!tools::run(&mut engine, Reach::Model, "apply", &json!({"commands": [{"cmd": "clear"}]})).ok);
    assert!(tools::run(&mut engine, Reach::Files, "apply", &save).ok && path.exists());
    let _ = std::fs::remove_file(path);
}

#[test]
fn the_mcp_server_speaks_the_protocol() {
    let mut host = EngineHost { engine: Engine::new(OcctKernel) };
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "apply", "arguments": {"commands": plate()}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "look", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "apply", "arguments": {"commands": [{"cmd": "nonsense"}]}}}),
        json!({"jsonrpc": "2.0", "id": 6, "method": "resources/list"}),
    ]
    .iter()
    .map(|m| m.to_string() + "\n")
    .collect::<String>();
    let mut output = vec![];
    mcp::serve(&mut host, input.as_bytes(), &mut output).unwrap();
    let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(replies.len(), 6, "the notification gets no reply");
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "sprocky");
    let names: Vec<&str> = replies[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["guide", "get_part", "plan", "apply", "print_check", "new_project", "tabs", "new_part", "save_part", "assemble", "drawing", "inspect_part", "knowledge", "remember", "attachments", "look"]);
    assert!(replies[1]["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object"));
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(replies[3]["result"]["content"][1]["mimeType"], "image/png");
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(replies[5]["error"]["code"], -32601);
    assert_eq!(host.engine.features().len(), 2);
}

#[test]
fn an_agent_elsewhere_reaches_the_app_through_the_link() {
    let dir = std::env::temp_dir().join(format!("sprocky-link-test-{}", std::process::id()));
    std::env::set_var("SPROCKY_CONFIG_DIR", &dir);
    assert!(link::LinkHost::connect("test").is_none(), "no app is running yet");

    // The "app": owns the engine and answers requests as they arrive.
    let (requests, arriving) = channel::<link::Request>();
    link::listen(requests, || {}).unwrap();
    let app = std::thread::spawn(move || {
        let mut engine = Engine::new(OcctKernel);
        let mut from = vec![];
        for request in arriving.iter().take(2) {
            from.push(request.from.clone());
            let _ = request.reply.send(tools::run(&mut engine, Reach::Model, &request.tool, &request.args));
        }
        (engine.features().len(), from)
    });

    let mut agent = link::LinkHost::connect("Claude Code").expect("the app is listening");
    assert!(agent.call("apply", &json!({"commands": plate()})).ok);
    let picture = agent.call("look", &json!({}));
    assert!(picture.pictures.first().is_some_and(|p| p.data.starts_with("iVBOR")), "pictures cross the link");
    assert_eq!(app.join().unwrap(), (2, vec!["Claude Code".to_string(), "Claude Code".to_string()]));

    // Without the password nothing is carried out.
    let session: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("session.json")).unwrap()).unwrap();
    let mut stranger = std::net::TcpStream::connect(("127.0.0.1", session["port"].as_u64().unwrap() as u16)).unwrap();
    writeln!(stranger, "{}", json!({"token": "guess", "tool": "get_part", "args": {}})).unwrap();
    let mut answer = String::new();
    assert_eq!(BufReader::new(stranger).read_line(&mut answer).unwrap(), 0, "the connection is dropped");
    link::close();
    let _ = std::fs::remove_dir_all(dir);
}

/// A stand-in for a provider: answers each request with the next canned stream, and keeps what it was sent.
fn server(replies: Vec<String>) -> (String, Arc<Mutex<Vec<(String, Value)>>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (stream, reply) in listener.incoming().flatten().zip(replies) {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push((head, serde_json::from_slice(&body).unwrap_or(Value::Null)));
            let mut stream = stream;
            let status = if reply.starts_with('{') { "401 Unauthorized" } else { "200 OK" };
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    (url, seen)
}

/// A host that records what it is asked and answers from a list.
struct Recorder(Vec<(String, Value)>);
impl Host for Recorder {
    fn call(&mut self, tool: &str, args: &Value) -> ToolResult {
        self.0.push((tool.to_string(), args.clone()));
        if tool == "look" {
            ToolResult { ok: true, text: "A picture of the part.".into(), pictures: vec![tools::Picture::png(b"\x89PNG fake")] }
        } else {
            ToolResult::ok(format!("did {tool}"))
        }
    }
}

fn turn(kind: Kind, url: &str, vision: bool) -> Turn {
    Turn {
        provider: Provider { name: "Test".into(), kind, base_url: url.into() },
        key: Some("sk-test".into()),
        model: "some-model".into(),
        vision,
        history: vec![Msg { assistant: false, parts: vec![Part::Text("Make a plate".into()), Part::Image { mime: "image/jpeg".into(), data: "AAAA".into() }] }],
        session: None,
        exe: "sprocky".into(),
        research: false,
    }
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect()
}

#[test]
fn anthropic_turn_streams_text_runs_tools_and_carries_notes() {
    let first = sse(&[
        json!({"type": "message_start", "message": {}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Building "}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "the plate."}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "apply", "input": {}}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"block\": 1, \"comm"}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "ands\": []}"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "toolu_2", "name": "look", "input": {}}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
    ]);
    let second = sse(&[
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Done."}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
    ]);
    let (url, seen) = server(vec![first, second]);
    let (note, notes) = channel();
    note.send("make it 12 thick".to_string()).unwrap();
    let mut host = Recorder(vec![]);
    let (mut said, mut delivered) = (String::new(), vec![]);
    let outcome = provider::run(turn(Kind::Anthropic, &url, true), &mut host, &notes, &AtomicBool::new(false), &mut |e| match e {
        Event::Text(t) => said.push_str(&t),
        Event::NoteDelivered(n) => delivered.push(n),
        Event::Reading(_) => {}
    })
    .unwrap();

    assert_eq!(said, "Building the plate.Done.");
    assert_eq!(host.0, vec![("apply".to_string(), json!({"block": 1, "commands": []})), ("look".to_string(), json!({}))]);
    assert_eq!(delivered, ["make it 12 thick"]);
    assert_eq!(outcome.history.len(), 4, "asked, called tools, results, answered");

    let seen = seen.lock().unwrap();
    assert!(seen[0].0.to_lowercase().contains("x-api-key: sk-test") && seen[0].0.starts_with("POST /v1/messages"));
    let (first, second) = (&seen[0].1, &seen[1].1);
    assert_eq!((first["model"].as_str(), first["stream"].as_bool()), (Some("some-model"), Some(true)));
    assert_eq!(first["tools"].as_array().unwrap().len(), 15, "with pictures on, `look` is offered; attached pictures go in the message itself");
    assert_eq!(first["tools"][14]["name"], "look");
    assert_eq!(first["messages"][0]["content"][1]["source"]["media_type"], "image/jpeg");
    // The second request carries the tool calls, their results (with the picture), and the note.
    assert_eq!(second["messages"][1]["content"][1]["input"]["block"], 1);
    let results = second["messages"][2]["content"].as_array().unwrap();
    assert_eq!((results[0]["type"].as_str(), results[0]["tool_use_id"].as_str(), results[0]["is_error"].as_bool()), (Some("tool_result"), Some("toolu_1"), Some(false)));
    assert_eq!(results[1]["content"][1]["source"]["media_type"], "image/png");
    assert!(results[2]["text"].as_str().unwrap().contains("make it 12 thick"));
}

#[test]
fn openai_style_turn_does_the_same_in_its_own_format() {
    let chunk = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
    let first = sse(&[
        chunk(json!({"role": "assistant", "content": "On it."})),
        chunk(json!({"tool_calls": [{"index": 0, "id": "call_a", "type": "function", "function": {"name": "plan", "arguments": ""}}]})),
        chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"blocks\": [{\"title\""}}]})),
        chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": ": \"Base\"}]}"}}]})),
        chunk(json!({"tool_calls": [{"index": 1, "id": "call_b", "type": "function", "function": {"name": "get_part", "arguments": "{}"}}]})),
    ]) + "data: [DONE]\n\n";
    let second = sse(&[chunk(json!({"content": "All done."}))]) + "data: [DONE]\n\n";
    let (url, seen) = server(vec![first, second]);
    let (_note, notes) = channel();
    let mut host = Recorder(vec![]);
    let mut said = String::new();
    let outcome = provider::run(turn(Kind::OpenAi, &url, false), &mut host, &notes, &AtomicBool::new(false), &mut |e| {
        if let Event::Text(t) = e {
            said.push_str(&t)
        }
    })
    .unwrap();
    assert_eq!(said, "On it.All done.");
    assert_eq!(host.0, vec![("plan".to_string(), json!({"blocks": [{"title": "Base"}]})), ("get_part".to_string(), json!({}))]);
    assert_eq!(outcome.history.last().unwrap().parts, vec![Part::Text("All done.".into())]);

    let seen = seen.lock().unwrap();
    assert!(seen[0].0.to_lowercase().contains("authorization: bearer sk-test") && seen[0].0.starts_with("POST /chat/completions"));
    let (first, second) = (&seen[0].1, &seen[1].1);
    assert_eq!(first["messages"][0]["role"], "system");
    // Pictures are off: the attached one is left out, the text goes as a plain string, and `look` is not offered.
    assert_eq!(first["messages"][1]["content"], "Make a plate");
    assert_eq!(first["tools"].as_array().unwrap().len(), 14);
    assert_eq!(first["tools"][3]["function"]["name"], "apply");
    let sent = second["messages"].as_array().unwrap();
    assert_eq!(sent[2]["tool_calls"][1]["function"]["name"], "get_part");
    assert_eq!(sent[2]["tool_calls"][0]["function"]["arguments"], "{\"blocks\":[{\"title\":\"Base\"}]}");
    assert_eq!((sent[3]["role"].as_str(), sent[3]["tool_call_id"].as_str(), sent[3]["content"].as_str()), (Some("tool"), Some("call_a"), Some("did plan")));
    assert_eq!(sent[4]["tool_call_id"], "call_b");
}

#[test]
fn a_refused_key_is_explained_and_a_stop_is_honoured() {
    let (url, _) = server(vec![json!({"error": {"type": "authentication_error", "message": "invalid x-api-key"}}).to_string()]);
    let (_note, notes) = channel();
    let error = provider::run(turn(Kind::Anthropic, &url, false), &mut Recorder(vec![]), &notes, &AtomicBool::new(false), &mut |_| {}).err().unwrap();
    assert!(error.contains("401") && error.contains("invalid x-api-key") && error.contains("API key"), "{error}");

    // Stopped before it starts: nothing is sent, the conversation is unchanged.
    let outcome = provider::run(turn(Kind::Anthropic, "http://127.0.0.1:9", false), &mut Recorder(vec![]), &notes, &AtomicBool::new(true), &mut |_| {}).unwrap();
    assert_eq!(outcome.history.len(), 1);
}

#[cfg(unix)]
#[test]
fn claude_code_is_started_with_only_the_part_tools_and_its_stream_is_read() {
    use std::os::unix::fs::PermissionsExt;
    // A stand-in `claude` that records how it was started and replies the way the real one streams.
    let dir = std::env::temp_dir().join(format!("sprocky-claude-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("claude");
    let lines = [
        json!({"type": "system", "subtype": "init", "session_id": "abc"}),
        json!({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "text"}}}),
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hello "}}}),
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "there."}}}),
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Hello there."}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "Hello there.", "session_id": "abc"}),
    ];
    let body: String = lines.iter().map(|l| format!("echo '{l}'\n")).collect();
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/prompt'\n{body}", dir.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("SPROCKY_CLAUDE", &script);

    let mut t = turn(Kind::ClaudeCode, "", false);
    t.model = "opus".into();
    t.session = Some("earlier".into());
    let (_note, notes) = channel();
    let mut said = String::new();
    let outcome = provider::run(t, &mut Recorder(vec![]), &notes, &AtomicBool::new(false), &mut |e| {
        if let Event::Text(t) = e {
            said.push_str(&t)
        }
    })
    .unwrap();
    assert_eq!(said, "Hello there.", "the text is shown once, as it streams");
    assert_eq!(outcome.session.as_deref(), Some("abc"));
    assert!(std::fs::read_to_string(dir.join("prompt")).unwrap().starts_with("Make a plate"));
    let args: Vec<String> = std::fs::read_to_string(dir.join("args")).unwrap().lines().map(str::to_string).collect();
    let after = |flag: &str| args[args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} missing")) + 1].clone();
    assert_eq!(after("--tools"), "", "none of Claude Code's own tools, unless research is on");
    assert_eq!(after("--allowedTools"), "mcp__sprocky__guide,mcp__sprocky__get_part,mcp__sprocky__plan,mcp__sprocky__apply,mcp__sprocky__print_check,mcp__sprocky__new_project,mcp__sprocky__tabs,mcp__sprocky__new_part,mcp__sprocky__save_part,mcp__sprocky__assemble,mcp__sprocky__drawing,mcp__sprocky__inspect_part,mcp__sprocky__knowledge,mcp__sprocky__remember,mcp__sprocky__attachments,mcp__sprocky__look", "Claude Code may always look at the part and at attached pictures");
    assert_eq!((after("--model"), after("--resume")), ("opus".to_string(), "earlier".to_string()));
    assert!(args.contains(&"--strict-mcp-config".to_string()));
    let servers: Value = serde_json::from_str(&after("--mcp-config")).unwrap();
    assert_eq!(servers["mcpServers"]["sprocky"]["args"], json!(["mcp", "--from", "chat"]));

    // With pictures on it may also look at the part and fetch what the person attached, and is told there is something to fetch.
    let mut t = turn(Kind::ClaudeCode, "", true);
    t.model = "default".into();
    provider::run(t, &mut Recorder(vec![]), &notes, &AtomicBool::new(false), &mut |_| {}).unwrap();
    let args: Vec<String> = std::fs::read_to_string(dir.join("args")).unwrap().lines().map(str::to_string).collect();
    assert!(args.iter().any(|a| a.ends_with("mcp__sprocky__attachments,mcp__sprocky__look")) && !args.contains(&"--model".to_string()));
    let prompt = std::fs::read_to_string(dir.join("prompt")).unwrap();
    assert!(prompt.starts_with("Make a plate") && prompt.contains("attached 1 picture") && prompt.contains("`attachments`"), "{prompt}");

    // With research on, it may search and read the web, and nothing else of its own.
    let mut t = turn(Kind::ClaudeCode, "", false);
    t.research = true;
    provider::run(t, &mut Recorder(vec![]), &notes, &AtomicBool::new(false), &mut |_| {}).unwrap();
    let args: Vec<String> = std::fs::read_to_string(dir.join("args")).unwrap().lines().map(str::to_string).collect();
    let after = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert_eq!(after("--tools"), "WebSearch,WebFetch");
    assert!(after("--allowedTools").ends_with(",WebSearch,WebFetch"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn research_gives_api_providers_the_web_only_when_it_is_on() {
    use sprocky_ai::provider::{anthropic_body, openai_body};
    let names = |body: &serde_json::Value| body["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().or(t["function"]["name"].as_str()).or(t["type"].as_str()).unwrap_or_default().to_string()).collect::<Vec<_>>();
    // Off: no way to the web is offered at all.
    let mut t = turn(Kind::Anthropic, "https://api.anthropic.com", false);
    let off = anthropic_body(&t, &t.history);
    assert!(!names(&off).iter().any(|n| n.contains("web")) && !off["system"].as_str().unwrap().contains("Research is on"));
    // On, with Claude: Anthropic searches, and the app reads pages.
    t.research = true;
    let on = anthropic_body(&t, &t.history);
    assert!(on["tools"].as_array().unwrap().iter().any(|tool| tool["type"] == "web_search_20250305" && tool["max_uses"] == 5));
    assert!(names(&on).contains(&"read_web_page".to_string()) && on["system"].as_str().unwrap().contains("Research is on"));
    // An OpenAI-style provider reads pages; only OpenRouter can also search.
    let mut t = turn(Kind::OpenAi, "https://api.deepseek.com/v1", false);
    t.research = true;
    let plain = openai_body(&t, &t.history);
    assert!(names(&plain).contains(&"read_web_page".to_string()) && !names(&plain).iter().any(|n| n.contains("search")));
    t.provider.base_url = "https://openrouter.ai/api/v1".into();
    assert!(names(&openai_body(&t, &t.history)).contains(&"openrouter:web_search".to_string()));
}
