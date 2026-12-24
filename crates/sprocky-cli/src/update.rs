//! Self-update over release channels.
//!
//! A channel is a stream of builds:
//!   stable          tagged releases (v0.2.0, ...)
//!   main            rebuilt on every push to the main branch
//!   preview/<name>  rebuilt on every push to the branch preview/<name>
//!
//! Every channel is a GitHub release holding one binary per platform, a
//! `.sha256` file for each, and a `manifest.json` naming the commit. Updating
//! is: read the manifest, download the binary, check its checksum, swap it in.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

pub const REPO: &str = "2904nando/SprockyCAD";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TARGET: &str = env!("SPROCKY_TARGET");
pub const COMMIT: &str = env!("SPROCKY_COMMIT");
pub const BUILD_CHANNEL: &str = env!("SPROCKY_CHANNEL");

const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Manifest {
    pub version: String,
    pub commit: String,
}

fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("SPROCKY_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("sprocky"));
    }
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("sprocky"));
    }
    std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".config").join("sprocky"))
}

/// The channel this install follows: the saved choice, else the one it was built for.
pub fn channel() -> String {
    let saved = config_dir().and_then(|d| std::fs::read_to_string(d.join("channel")).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    saved.unwrap_or_else(|| if BUILD_CHANNEL == "dev" { "main".into() } else { BUILD_CHANNEL.into() })
}

pub fn valid_channel(name: &str) -> bool {
    let ok_chars = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
    name == "stable" || name == "main" || name.strip_prefix("preview/").is_some_and(ok_chars)
}

/// The release tag a channel is published under. Must match the CI workflow and the install scripts.
pub fn release_tag(channel: &str) -> String {
    let slug: String = channel.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("channel-{slug}")
}

fn base_url(channel: &str) -> String {
    if let Ok(base) = std::env::var("SPROCKY_UPDATE_BASE") {
        return format!("{}/{}", base.trim_end_matches('/'), release_tag(channel)); // for tests and mirrors
    }
    match channel {
        "stable" => format!("https://github.com/{REPO}/releases/latest/download"),
        other => format!("https://github.com/{REPO}/releases/download/{}", release_tag(other)),
    }
}

fn asset_name() -> String {
    if cfg!(windows) {
        format!("sprocky-{TARGET}.exe")
    } else {
        format!("sprocky-{TARGET}")
    }
}

fn get(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let response = ureq::get(url).timeout(timeout).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "not found".to_string(),
        ureq::Error::Status(code, _) => format!("server answered {code}"),
        other => other.to_string(),
    })?;
    let mut bytes = Vec::new();
    response.into_reader().take(MAX_DOWNLOAD).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub fn fetch_manifest(channel: &str, timeout: Duration) -> Result<Manifest, String> {
    let bytes = get(&format!("{}/manifest.json", base_url(channel)), timeout).map_err(|e| match e.as_str() {
        "not found" => format!("channel '{channel}' has no builds yet"),
        _ => format!("could not reach the update server: {e}"),
    })?;
    serde_json::from_slice(&bytes).map_err(|e| format!("the channel's manifest is unreadable: {e}"))
}

pub fn print_version() {
    println!("sprocky {VERSION}");
    println!("  commit   {COMMIT}");
    println!("  channel  {}", channel());
    println!("  target   {TARGET}");
}

/// Download the channel's current build and replace this binary with it.
pub fn update(force: bool) -> Result<(), String> {
    let channel = channel();
    let manifest = fetch_manifest(&channel, Duration::from_secs(20))?;
    if manifest.commit == COMMIT && !force {
        println!("Already up to date: {} ({}) on channel '{channel}'.", manifest.version, short(&manifest.commit));
        return Ok(());
    }
    println!("Updating to {} ({}) on channel '{channel}'...", manifest.version, short(&manifest.commit));

    let base = base_url(&channel);
    let asset = asset_name();
    let binary = get(&format!("{base}/{asset}"), Duration::from_secs(600)).map_err(|e| match e.as_str() {
        "not found" => format!("channel '{channel}' has no build for this platform ({TARGET})"),
        _ => format!("download failed: {e}"),
    })?;
    let sums = get(&format!("{base}/{asset}.sha256"), Duration::from_secs(30)).map_err(|e| format!("could not fetch the checksum: {e}"))?;
    let expected = String::from_utf8_lossy(&sums).split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let actual: String = Sha256::digest(&binary).iter().map(|b| format!("{b:02x}")).collect();
    if expected.len() != 64 || expected != actual {
        return Err("the download does not match its published checksum; nothing was changed".into());
    }

    // Write next to the current binary (same disk, so the swap is a rename), then swap.
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let staged = current.with_extension("update");
    std::fs::write(&staged, &binary).map_err(|e| format!("cannot write {}: {e}", staged.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    let swapped = self_replace::self_replace(&staged).map_err(|e| format!("cannot replace {}: {e}", current.display()));
    let _ = std::fs::remove_file(&staged);
    swapped?;
    println!("Done. Was {}, now {}.", short(COMMIT), short(&manifest.commit));
    Ok(())
}

/// Follow a different channel, then update to it. Nothing is saved unless the channel has builds.
pub fn switch_channel(name: &str) -> Result<(), String> {
    if !valid_channel(name) {
        return Err(format!("'{name}' is not a channel; use stable, main, or preview/<name>"));
    }
    fetch_manifest(name, Duration::from_secs(20))?;
    let dir = config_dir().ok_or("cannot find a config folder to remember the channel in")?;
    std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("channel"), format!("{name}\n"))).map_err(|e| format!("cannot save the channel: {e}"))?;
    println!("Now following channel '{name}'.");
    update(false)
}

/// For long-running sessions: look for a newer build in the background, at
/// most once a day, and say so on stderr. Never blocks and never touches stdout.
pub fn check_in_background() {
    if COMMIT == "dev" || std::env::var_os("SPROCKY_NO_UPDATE_CHECK").is_some() {
        return;
    }
    let Some(dir) = config_dir() else { return };
    let stamp = dir.join("last_check");
    let recent = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(24 * 3600));
    if recent {
        return;
    }
    std::thread::spawn(move || {
        let channel = channel();
        if let Ok(manifest) = fetch_manifest(&channel, Duration::from_secs(5)) {
            let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&stamp, ""));
            if manifest.commit != COMMIT {
                eprintln!("sprocky: a newer build is available on channel '{channel}'. Run `sprocky update`.");
            }
        }
    });
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_names_and_tags() {
        assert!(valid_channel("stable") && valid_channel("main") && valid_channel("preview/sketch-solver"));
        assert!(!valid_channel("preview/") && !valid_channel("feature/x") && !valid_channel("preview/a b") && !valid_channel(""));
        assert_eq!(release_tag("main"), "channel-main");
        assert_eq!(release_tag("preview/sketch-solver"), "channel-preview-sketch-solver");
        assert_eq!(release_tag("preview/a_b.c"), "channel-preview-a-b-c");
    }
}
