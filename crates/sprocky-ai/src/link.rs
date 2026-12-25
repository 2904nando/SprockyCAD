//! A link to the running app, so an agent started elsewhere (or the chat's own
//! worker) changes the part the person is looking at.
//!
//! The app listens on this machine only, on a port it picks, and writes the port
//! and a one-off password to a file only the person can read. A caller sends one
//! line per tool call and gets one line back.

use crate::tools::{Host, ToolResult};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Sender};

/// One tool call on its way to whoever owns the engine, with the way to answer it.
pub struct Request {
    pub tool: String,
    pub args: Value,
    /// Where the call came from: "chat" for the app's own chat, else the name the caller gave.
    pub from: String,
    pub reply: Sender<ToolResult>,
}

/// A host that hands each call to the app and waits for the answer.
pub struct ChannelHost {
    pub requests: Sender<Request>,
    pub from: String,
    /// Called after each request is queued, to wake the app.
    pub wake: Box<dyn Fn() + Send>,
}

impl Host for ChannelHost {
    fn call(&mut self, tool: &str, args: &Value) -> ToolResult {
        let (reply, answer) = channel();
        if self.requests.send(Request { tool: tool.into(), args: args.clone(), from: self.from.clone(), reply }).is_err() {
            return ToolResult::failed("SprockyCAD has closed.");
        }
        (self.wake)();
        answer.recv().unwrap_or_else(|_| ToolResult::failed("SprockyCAD has closed."))
    }
}

fn session_file() -> Option<std::path::PathBuf> {
    Some(crate::config_dir()?.join("session.json"))
}

/// App side: start listening, and pass every call that arrives to `requests`.
/// Returns the port, or why it could not listen.
pub fn listen(requests: Sender<Request>, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    // Not a secret from the person, only from other accounts on the machine and from web pages.
    let mut seed = [0u8; 16];
    let token = match std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed)) {
        Ok(()) => seed.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        Err(_) => format!("{:x}{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0), std::process::id() as u128 * 0x9E37_79B9_7F4A_7C15),
    };
    if let Some(path) = session_file() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        write_private(&path, &json!({"port": port, "token": token, "pid": std::process::id()}).to_string())?;
    }
    let wake = std::sync::Arc::new(wake);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (requests, token, wake) = (requests.clone(), token.clone(), wake.clone());
            std::thread::spawn(move || {
                let Ok(reading) = stream.try_clone() else { return };
                let mut writing = stream;
                for line in BufReader::new(reading).lines() {
                    let Ok(line) = line else { break };
                    let Ok(message) = serde_json::from_str::<Value>(&line) else { break };
                    if message.get("token").and_then(Value::as_str) != Some(token.as_str()) {
                        break;
                    }
                    let (reply, answer) = channel();
                    let request = Request {
                        tool: message.get("tool").and_then(Value::as_str).unwrap_or_default().to_string(),
                        args: message.get("args").cloned().unwrap_or(json!({})),
                        from: message.get("from").and_then(Value::as_str).unwrap_or("agent").to_string(),
                        reply,
                    };
                    if requests.send(request).is_err() {
                        break;
                    }
                    wake();
                    let Ok(result) = answer.recv() else { break };
                    let pictures: Vec<Value> = result.pictures.iter().map(|p| json!([p.mime, p.data])).collect();
                    if writeln!(writing, "{}", json!({"ok": result.ok, "text": result.text, "pictures": pictures})).is_err() {
                        break;
                    }
                }
            });
        }
    });
    Ok(port)
}

/// Forget the session when the app closes.
pub fn close() {
    if let Some(path) = session_file() {
        let _ = std::fs::remove_file(path);
    }
}

/// Write a file only its owner can read.
pub fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        file.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text)
    }
}

/// Caller side: a host that sends each call to the running app.
pub struct LinkHost {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    token: String,
    from: String,
}

impl LinkHost {
    /// Connect to the app if one is running.
    pub fn connect(from: &str) -> Option<Self> {
        let session: Value = serde_json::from_str(&std::fs::read_to_string(session_file()?).ok()?).ok()?;
        let stream = TcpStream::connect(("127.0.0.1", session.get("port")?.as_u64()? as u16)).ok()?;
        let reader = BufReader::new(stream.try_clone().ok()?);
        Some(Self { stream, reader, token: session.get("token")?.as_str()?.to_string(), from: from.to_string() })
    }
}

impl Host for LinkHost {
    fn call(&mut self, tool: &str, args: &Value) -> ToolResult {
        let gone = || ToolResult::failed("The SprockyCAD window has closed. Open it again, or run `sprocky mcp --file <part.json>` to work without it.");
        if writeln!(self.stream, "{}", json!({"token": self.token, "from": self.from, "tool": tool, "args": args})).is_err() {
            return gone();
        }
        let mut line = String::new();
        if self.reader.read_line(&mut line).unwrap_or(0) == 0 {
            return gone();
        }
        let Ok(answer) = serde_json::from_str::<Value>(&line) else { return gone() };
        ToolResult {
            ok: answer.get("ok").and_then(Value::as_bool).unwrap_or(false),
            text: answer.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
            pictures: answer["pictures"].as_array().into_iter().flatten().filter_map(|p| Some(crate::tools::Picture { mime: p[0].as_str()?.to_string(), data: p[1].as_str()?.to_string() })).collect(),
        }
    }
}
