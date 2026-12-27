//! What is shown when the program hits an error it did not expect, and the
//! report that can be opened as an issue on GitHub.
//!
//! Nothing is sent from here. The report is text the person reads, edits and
//! then submits themselves in their browser, or copies.

use sprocky_core::crash::Crash;
use std::sync::OnceLock;

pub const REPO: &str = "2904nando/SprockyCAD";

/// Which build this is, told by the program that starts the app.
#[derive(Clone, Debug)]
pub struct Build {
    pub version: String,
    pub channel: String,
    pub commit: String,
    pub target: String,
}

static BUILD: OnceLock<Build> = OnceLock::new();

pub fn set_build(build: Build) {
    let _ = BUILD.set(build);
}

pub fn build() -> Build {
    BUILD.get().cloned().unwrap_or_else(|| Build { version: env!("CARGO_PKG_VERSION").into(), channel: "dev".into(), commit: "unknown".into(), target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS) })
}

/// One unexpected error, with what is needed to report it.
#[derive(Clone, Debug)]
pub struct Report {
    pub crash: Crash,
    /// How many times it has happened since the window was opened.
    pub times: usize,
    /// What the person was doing, in their words. Starts from what the app knows; theirs to change.
    pub doing: String,
    /// Facts about the moment, none of them the model itself: what kind of document, how big.
    pub context: Vec<String>,
    /// Where a copy of the work was put, to be safe.
    pub recovery: Option<std::path::PathBuf>,
    /// Whether the details are unfolded in the window.
    pub details: bool,
    pub copied: bool,
}

impl Report {
    pub fn new(crash: Crash, recent: &[String], asked: Option<String>, context: Vec<String>, recovery: Option<std::path::PathBuf>) -> Self {
        let mut doing = String::new();
        if let Some(asked) = asked {
            doing.push_str(&format!("I asked the assistant: “{}”\n\n", asked.trim()));
        }
        if !recent.is_empty() {
            doing.push_str("The last things I did:\n");
            for (i, action) in recent.iter().enumerate() {
                doing.push_str(&format!("{}. {action}\n", i + 1));
            }
        }
        Self { crash, times: 1, doing, context, recovery, details: false, copied: false }
    }

    pub fn title(&self) -> String {
        let first = self.crash.message.lines().next().unwrap_or("unexpected error");
        let short: String = first.chars().take(90).collect();
        format!("Unexpected error: {short}")
    }

    /// The issue as it would be opened: what was being done, what broke, on which build.
    pub fn body(&self) -> String {
        let build = build();
        let mut text = String::new();
        text.push_str("### What I was doing\n\n");
        text.push_str(if self.doing.trim().is_empty() { "(not described)" } else { self.doing.trim() });
        text.push_str("\n\n### What went wrong\n\n```\n");
        text.push_str(self.crash.message.trim());
        text.push_str("\n```\n");
        if !self.crash.place.is_empty() {
            text.push_str(&format!("at `{}`", self.crash.place));
        }
        if self.times > 1 {
            text.push_str(&format!(" · happened {} times", self.times));
        }
        text.push_str("\n\n### Build\n\n");
        text.push_str(&format!("- SprockyCAD {}\n- channel `{}`\n- commit `{}`\n- {}\n", build.version, build.channel, build.commit, build.target));
        if !self.context.is_empty() {
            text.push_str("\n### At the time\n\n");
            for fact in &self.context {
                text.push_str(&format!("- {fact}\n"));
            }
        }
        if !self.crash.trace.is_empty() {
            text.push_str("\n<details><summary>Where it happened</summary>\n\n```\n");
            text.push_str(&self.crash.trace);
            text.push_str("\n```\n</details>\n");
        }
        text
    }

    /// The address that opens a new issue with this report filled in, for the person to read and submit.
    pub fn url(&self) -> String {
        let mut body = self.body();
        // Browsers and GitHub both stop reading long addresses: keep the report's beginning, which matters most.
        while encode(&body).len() > 6500 {
            let cut = body.len().saturating_sub(400);
            let cut = (0..=cut).rev().find(|i| body.is_char_boundary(*i)).unwrap_or(0);
            body.truncate(cut);
            body.push_str("\n…(shortened)");
        }
        format!("https://github.com/{REPO}/issues/new?title={}&body={}", encode(&self.title()), encode(&body))
    }
}

/// Text made safe to carry in a web address.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_what_was_done_what_broke_and_on_which_build() {
        let crash = Crash { message: "write_svg: up is zero or parallel to view".into(), place: "cadrum-0.9.3/src/common/mesh.rs:401".into(), trace: "cadrum::common::mesh::projection_basis\nsprocky_occt::write_png".into() };
        let mut report = Report::new(crash, &["Extrude".into(), "Fillet".into()], Some("make the bracket taller ".into()), vec!["A part with 6 features".into()], None);
        assert_eq!(report.title(), "Unexpected error: write_svg: up is zero or parallel to view");
        assert!(report.doing.starts_with("I asked the assistant: “make the bracket taller”\n\nThe last things I did:\n1. Extrude\n2. Fillet\n"));
        // What the person writes is what goes in.
        report.doing = "Asked for a front view.".into();
        report.times = 3;
        let body = report.body();
        for part in ["### What I was doing\n\nAsked for a front view.", "```\nwrite_svg: up is zero or parallel to view\n```\nat `cadrum-0.9.3/src/common/mesh.rs:401` · happened 3 times", "- channel `dev`", "- A part with 6 features", "sprocky_occt::write_png"] {
            assert!(body.contains(part), "missing {part:?} in:\n{body}");
        }
        let url = report.url();
        assert!(url.starts_with("https://github.com/2904nando/SprockyCAD/issues/new?title=Unexpected%20error%3A%20write_svg"), "{url}");
        assert!(url.contains("&body=%23%23%23%20What%20I%20was%20doing%0A%0AAsked%20for%20a%20front%20view."));
        // However long the story, the address stays one a browser will open.
        report.doing = "então ".repeat(3000);
        assert!(report.url().len() < 7000 && report.url().contains("shortened"));
    }
}
