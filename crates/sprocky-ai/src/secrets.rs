//! Where API keys are kept: the operating system's keychain on macOS and
//! Windows; on Linux the desktop's secret store when `secret-tool` is installed,
//! else a file only the person can read.

const SERVICE: &str = "SprockyCAD";

/// Where a key will be kept on this machine, in words, for the settings screen.
pub fn place() -> &'static str {
    if cfg!(target_os = "macos") {
        "the macOS Keychain"
    } else if cfg!(target_os = "windows") {
        "Windows Credential Manager"
    } else if secret_tool() {
        "your desktop's password store"
    } else {
        "a private file in your settings folder"
    }
}

fn secret_tool() -> bool {
    cfg!(target_os = "linux") && std::process::Command::new("secret-tool").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn file() -> Option<std::path::PathBuf> {
    Some(crate::config_dir()?.join("keys.json"))
}

fn read_file() -> serde_json::Map<String, serde_json::Value> {
    file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn get(name: &str) -> Option<String> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        keyring::Entry::new(SERVICE, name).ok()?.get_password().ok().filter(|k| !k.is_empty())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if secret_tool() {
            let out = std::process::Command::new("secret-tool").args(["lookup", "service", SERVICE, "account", name]).output().ok()?;
            let key = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !key.is_empty() {
                return Some(key);
            }
        }
        read_file().get(name).and_then(|v| v.as_str()).map(str::to_string).filter(|k| !k.is_empty())
    }
}

/// Store a key; an empty one removes it.
pub fn set(name: &str, key: &str) -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let entry = keyring::Entry::new(SERVICE, name).map_err(|e| e.to_string())?;
        if key.is_empty() {
            let _ = entry.delete_credential();
            Ok(())
        } else {
            entry.set_password(key).map_err(|e| e.to_string())
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        use std::io::Write;
        if secret_tool() {
            if key.is_empty() {
                let _ = std::process::Command::new("secret-tool").args(["clear", "service", SERVICE, "account", name]).status();
                return Ok(());
            }
            let child = std::process::Command::new("secret-tool").args(["store", "--label", &format!("SprockyCAD: {name}"), "service", SERVICE, "account", name]).stdin(std::process::Stdio::piped()).spawn();
            if let Ok(mut child) = child {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(key.as_bytes());
                }
                if child.wait().is_ok_and(|s| s.success()) {
                    return Ok(());
                }
            }
        }
        let mut keys = read_file();
        if key.is_empty() {
            keys.remove(name);
        } else {
            keys.insert(name.to_string(), key.into());
        }
        let path = file().ok_or("No settings folder.")?;
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        crate::link::write_private(&path, &serde_json::Value::Object(keys).to_string()).map_err(|e| e.to_string())
    }
}
