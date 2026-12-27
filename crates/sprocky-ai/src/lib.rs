//! How AI agents work on a part.
//!
//! Every agent, whichever model runs it and however it connects, gets the same
//! few tools ([`tools`]). They reach a part three ways: through the MCP server
//! ([`mcp`]) that outside agents start, through the chat in the app
//! ([`provider`]), or through a link to the running app ([`link`]) so the
//! person watches the part change.

pub mod link;
pub mod mcp;
pub mod provider;
pub mod secrets;
pub mod tools;
pub mod web;

pub use tools::{Host, ToolResult};

/// Where SprockyCAD keeps its settings.
pub fn config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("SPROCKY_CONFIG_DIR").map(std::path::PathBuf::from).or_else(|| {
        if cfg!(windows) {
            std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("sprocky"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))).map(|d| d.join("sprocky"))
        }
    })
}
