//! SprockyCAD: the desktop app and its command-line tools in one binary.
//!
//!   sprocky                     open the app
//!   sprocky run <script.json>   run a JSON array of commands, print one response per line
//!   sprocky serve               read one JSON command per line on stdin, answer on stdout
//!   sprocky version             show the version, commit and update channel
//!   sprocky update [--force]    install the newest build on the current channel
//!   sprocky channel [name]      show, or switch, the update channel
//!
//! Both print exactly one JSON response per command, so an agent can drive a
//! model and check volume, bounding box and face count after every step.

mod update;

use sprocky_core::{SprockyError, Command, Engine, Response};
use sprocky_occt::OcctKernel;
use std::io::{BufRead, Write};
use std::process::ExitCode;

fn print(response: &Response) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", serde_json::to_string(response).expect("response serializes"));
    let _ = out.flush();
}

fn bad_command(engine: &Engine<OcctKernel>, e: serde_json::Error) -> Response {
    Response {
        ok: false,
        error: Some(SprockyError::new("bad_command", e.to_string()).hint("see docs/AGENTS.md for the command format")),
        state: engine.state(),
        sketch: None,
        features: None,
    }
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sprocky: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Opened from the Start menu or a shortcut, Windows gives a console program a
/// console window of its own. Let it go, so only the app's window shows. In a
/// terminal the console is shared with the shell, and is left alone.
#[cfg(windows)]
fn drop_own_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut list = [0u32; 2];
    // SAFETY: the buffer holds two ids and its length is passed; both calls are plain Win32 with no other preconditions.
    unsafe {
        if GetConsoleProcessList(list.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if args.is_empty() {
        drop_own_console();
    }
    let mut engine = Engine::new(OcctKernel);

    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["run", path] => {
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("sprocky: {path}: {e}");
                    return ExitCode::from(2);
                }
            };
            let commands: Vec<serde_json::Value> = match serde_json::from_str(&text) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("sprocky: {path} is not a JSON array of commands: {e}");
                    return ExitCode::from(2);
                }
            };
            for value in commands {
                let response = match serde_json::from_value::<Command>(value) {
                    Ok(command) => engine.apply(command),
                    Err(e) => bad_command(&engine, e),
                };
                print(&response);
                if !response.ok {
                    return ExitCode::FAILURE; // stop at the first failure
                }
            }
            ExitCode::SUCCESS
        }
        ["serve"] => {
            update::check_in_background();
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let response = match serde_json::from_str::<Command>(&line) {
                    Ok(command) => engine.apply(command),
                    Err(e) => bad_command(&engine, e),
                };
                print(&response);
            }
            ExitCode::SUCCESS
        }
        [] | ["app"] => {
            update::check_in_background();
            sprocky_app::report::set_build(sprocky_app::report::Build { version: update::VERSION.into(), channel: update::channel(), commit: update::COMMIT.into(), target: update::TARGET.into() });
            finish(sprocky_app::run())
        }
        ["drawing", file, out] => {
            // Write a drawing out as PDF, DXF, SVG or PNG, drawing its views from the parts as they are now.
            let written = sprocky_app::export_drawing(std::path::Path::new(file), std::path::Path::new(out)).map(|problems| {
                for problem in problems {
                    eprintln!("note: {problem}");
                }
                println!("{out}");
            });
            finish(written)
        }
        ["assemble", path] => {
            // Solve an assembly's mates, write the parts' new places back, and say how it went.
            let solved = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}")).and_then(|text| serde_json::from_str::<sprocky_core::assembly::Assembly>(&text).map_err(|e| format!("{path}: {e}"))).and_then(|mut assembly| {
                let report = sprocky_core::assembly::solve(&mut assembly);
                println!("{}", serde_json::to_string(&report).unwrap_or_default());
                if report.solved {
                    std::fs::write(path, serde_json::to_string_pretty(&assembly).unwrap_or_default()).map_err(|e| format!("{path}: {e}"))
                } else {
                    Err("the mates cannot all be met; the file was left as it was".into())
                }
            });
            finish(solved)
        }
        ["mcp", rest @ ..] => {
            // An MCP server for agents. With the app open it works on the part on screen, where the
            // person reviews each change; otherwise on a part of its own, which `--file` loads.
            let option = |name: &str| rest.iter().position(|a| *a == name).and_then(|i| rest.get(i + 1)).copied();
            let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
            let served = match (option("--file"), sprocky_ai::link::LinkHost::connect(option("--from").unwrap_or("An agent"))) {
                (None, Some(mut app)) => sprocky_ai::mcp::serve(&mut app, stdin.lock(), stdout.lock()),
                (file, _) => {
                    if let Some(path) = file.filter(|p| std::path::Path::new(p).exists()) {
                        let opened = engine.apply(Command::Open { path: path.to_string() });
                        if let Some(e) = opened.error {
                            eprintln!("sprocky: {path}: {}", e.message);
                            return ExitCode::from(2);
                        }
                    }
                    sprocky_ai::mcp::serve(&mut sprocky_ai::tools::EngineHost { engine }, stdin.lock(), stdout.lock())
                }
            };
            finish(served.map_err(|e| e.to_string()))
        }
        ["version"] | ["--version"] | ["-V"] => {
            update::print_version();
            ExitCode::SUCCESS
        }
        ["update"] => finish(update::update(false)),
        ["update", "--force"] => finish(update::update(true)),
        ["channel"] => {
            println!("{}", update::channel());
            ExitCode::SUCCESS
        }
        ["channel", name] => finish(update::switch_channel(name)),
        _ => {
            eprintln!(
                "usage:\n  sprocky                      open the app\n  sprocky run <script.json>\n  sprocky serve\n  sprocky assemble <file.assembly.json>   solve an assembly's mates\n  sprocky drawing <file.drawing.json> <out.pdf|.dxf|.svg|.png>   write a drawing out\n  sprocky mcp [--file <part.json>]   MCP server for AI agents\n  sprocky version\n  sprocky update [--force]\n  sprocky channel [stable | main | preview/<name>]"
            );
            ExitCode::from(2)
        }
    }
}
