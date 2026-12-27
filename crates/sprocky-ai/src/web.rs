//! Reading a web page for an assistant that has research turned on: fetch it,
//! and reduce it to the text a person would read.

use std::io::Read;

/// The tool a model is given, whichever provider it is from.
pub fn tool() -> crate::tools::Tool {
    crate::tools::Tool {
        name: "read_web_page",
        description: "Read a page from the web as plain text: a manufacturer's datasheet page, a standard's summary, an encyclopedia article. Give its full address. Use it for facts the design depends on (dimensions of bought-in parts, thread and bearing sizes, material properties, formulas), and keep what you use, with its address, in the `knowledge` folder.",
        schema: serde_json::json!({"type": "object", "required": ["url"], "properties": {"url": {"type": "string", "description": "The page's full address, starting with https://"}}}),
    }
}

/// Whether an address is one out on the web, not this computer or its own network.
pub fn allowed(url: &str) -> Result<(), String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).ok_or("Give a full web address starting with https://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or_default() }.to_lowercase();
    let private = host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.starts_with('[')
        || !host.contains('.')
        || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified());
    if private {
        return Err("Only pages out on the web can be read, not this computer or its network.".into());
    }
    Ok(())
}

/// Fetch a page and give back its text, shortened if it is long.
pub fn read(url: &str) -> Result<String, String> {
    allowed(url)?;
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(25)).redirects(4).user_agent("SprockyCAD assistant (reads pages the user's research asks for)").build();
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("The page answered {code}. Try another source."),
        other => format!("The page could not be reached: {other}"),
    })?;
    // Following a redirect must not lead somewhere private either.
    allowed(response.get_url())?;
    let kind = response.content_type().to_lowercase();
    if !(kind.starts_with("text/") || kind.contains("json") || kind.contains("xml")) {
        return Err(format!("That address holds a file ({kind}), not a page of text, and cannot be read here. Look for a page that states the same figures, or ask the person to attach the file."));
    }
    let mut bytes = vec![];
    response.into_reader().take(3_000_000).read_to_end(&mut bytes).map_err(|e| format!("The page stopped arriving: {e}"))?;
    let raw = String::from_utf8_lossy(&bytes);
    let text = if kind.contains("html") || raw.trim_start().starts_with('<') { text_of(&raw) } else { raw.into_owned() };
    if text.trim().is_empty() {
        return Err("The page has no text to read (it may be drawn by a script). Try another source.".into());
    }
    const MOST: usize = 16_000;
    Ok(if text.chars().count() > MOST { format!("{}\n\n(The page goes on; this is its first part.)", text.chars().take(MOST).collect::<String>()) } else { text })
}

/// The words of an HTML page: no scripts, styles or tags; one line per block; tables kept as rows.
pub fn text_of(html: &str) -> String {
    let lower = html.to_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while i < html.len() {
        let Some(open) = html[i..].find('<') else {
            out.push_str(&html[i..]);
            break;
        };
        out.push_str(&html[i..i + open]);
        let at = i + open;
        // What is inside these is not for reading.
        if let Some(tag) = ["script", "style", "noscript", "svg", "head"].iter().find(|t| lower[at + 1..].starts_with(**t)) {
            let close = format!("</{tag}");
            i = lower[at..].find(&close).map_or(html.len(), |c| at + c);
            i = html[i..].find('>').map_or(html.len(), |c| i + c + 1);
            continue;
        }
        if lower[at..].starts_with("<!--") {
            i = html[at..].find("-->").map_or(html.len(), |c| at + c + 3);
            continue;
        }
        let end = html[at..].find('>').map_or(html.len(), |c| at + c + 1);
        let name: String = lower[at + 1..end].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        match name.as_str() {
            "p" | "div" | "br" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "section" | "article" | "table" | "ul" | "ol" | "dt" | "dd" | "pre" | "blockquote" | "header" | "footer" => out.push('\n'),
            // A cell begins after a bar; where it ends says nothing more.
            "td" | "th" if !lower[at + 1..].starts_with('/') => out.push_str(" | "),
            "td" | "th" => {}
            // Marks within a run of words do not break it.
            "b" | "i" | "em" | "strong" | "span" | "a" | "sup" | "sub" | "code" | "small" | "u" | "font" | "abbr" => {}
            _ => out.push(' '),
        }
        i = end;
    }
    let out = out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&deg;", "°").replace("&times;", "×").replace("&plusmn;", "±").replace("&micro;", "µ");
    // One space between words, one line per block, no runs of empty lines.
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).map(|l| l.trim_matches(|c| c == '|' || c == ' ').to_string()).filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_reduced_to_what_a_person_reads() {
        let page = r#"<html><head><title>608 bearing</title><style>p{color:red}</style></head><body><script>track("x < y")</script>
            <h1>Deep groove ball bearing 608</h1><!-- nav --><p>Bore&nbsp;<b>8&nbsp;mm</b>, outside 22 mm &amp; width 7 mm.</p>
            <table><tr><th>d</th><th>D</th><th>B</th></tr><tr><td>8</td><td>22</td><td>7</td></tr></table></body></html>"#;
        assert_eq!(text_of(page), "Deep groove ball bearing 608\nBore 8 mm, outside 22 mm & width 7 mm.\nd | D | B\n8 | 22 | 7");
    }

    #[test]
    fn only_the_open_web_is_read() {
        assert!(allowed("https://en.wikipedia.org/wiki/Cycloidal_drive").is_ok());
        assert!(allowed("http://www.skf.com:8080/x?y=1").is_ok());
        for inside in ["http://localhost:8080/", "https://127.0.0.1/", "http://192.168.1.10/admin", "http://10.0.0.5", "https://printer.local/", "http://intranet/", "https://[::1]/", "file:///etc/passwd", "ftp://example.com", "https://user@169.254.169.254/latest"] {
            assert!(allowed(inside).is_err(), "{inside}");
        }
    }
}
