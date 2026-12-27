//! A project's files: finding them, naming them, and renaming or moving one
//! without breaking the assemblies that use it.

use std::path::{Component, Path, PathBuf};

const KINDS: [&str; 3] = [".sprocky.json", ".assembly.json", ".drawing.json"];

fn kind_of(file: &Path) -> Option<&'static str> {
    let name = file.file_name()?.to_string_lossy().to_lowercase();
    KINDS.into_iter().find(|k| name.ends_with(k))
}

/// The parts and assemblies in a project folder and the folders inside it, in order.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if path.is_dir() {
                // The assistant's own folder, and anything else hidden, is not part of the design.
                if !hidden && depth < 3 {
                    walk(&path, depth + 1, found);
                }
            } else if !hidden && path.extension().is_some_and(|e| e == "json") {
                found.push(path);
            }
        }
    }
    let mut found = vec![];
    walk(folder, 0, &mut found);
    // Files in the folder itself first, then those in folders.
    found.sort_by_key(|p| (p.parent() != Some(folder), p.clone()));
    found
}

/// What a file is called in its project: its path from the project folder, without the ending, as `fasteners/M5 bolt`.
pub fn name_of(folder: &Path, file: &Path) -> String {
    let inside = file.strip_prefix(folder).unwrap_or(file);
    let mut name = inside.components().filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None }).collect::<Vec<_>>().join("/");
    for ending in [".json", ".sprocky", ".assembly", ".drawing"] {
        if name.to_lowercase().ends_with(ending) {
            name.truncate(name.len() - ending.len());
        }
    }
    name
}

fn bare(name: &str) -> String {
    let mut name = name.trim().replace('\\', "/");
    for ending in [".json", ".sprocky", ".assembly", ".drawing"] {
        if name.to_lowercase().ends_with(ending) {
            name.truncate(name.len() - ending.len());
        }
    }
    name.trim_matches('/').to_string()
}

/// The file a name means: its whole name in the project, or just its last part when that is enough to tell.
pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let wanted = bare(name).to_lowercase();
    let all = files(folder);
    all.iter().find(|f| name_of(folder, f).to_lowercase() == wanted).or_else(|| {
        let mut by_last = all.iter().filter(|f| name_of(folder, f).rsplit('/').next().is_some_and(|last| last.to_lowercase() == wanted));
        match (by_last.next(), by_last.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        }
    }).cloned()
}

/// A path with its `.` and `..` steps worked out, so two ways of writing one place compare equal.
pub fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// How to get to `file` from the folder `from`, as an assembly writes it: `pin.sprocky.json`, `../parts/pin.sprocky.json`.
pub fn relative(from: &Path, file: &Path) -> String {
    let (from, file) = (tidy(from), tidy(file));
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), file.components().collect());
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut steps: Vec<String> = vec!["..".to_string(); a.len() - shared];
    steps.extend(b[shared..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    steps.join("/")
}

/// What a rename changed, for the app to follow in what it has open.
#[derive(Debug, PartialEq)]
pub struct Renamed {
    pub from: PathBuf,
    pub to: PathBuf,
    /// The assemblies and drawings whose files were rewritten to name the part by its new place.
    pub assemblies: Vec<PathBuf>,
}

/// Rename a part or an assembly, or move it into a folder of the project (`to` may be `folder/name`).
/// Every assembly in the project that uses it is rewritten to find it under its new name.
pub fn rename(folder: &Path, from: &str, to: &str) -> Result<Renamed, String> {
    let old = find(folder, from).ok_or_else(|| {
        let have: Vec<String> = files(folder).iter().map(|f| name_of(folder, f)).collect();
        format!("There is no part or assembly called “{}” in the project. It has: {}.", bare(from), if have.is_empty() { "nothing yet".into() } else { have.join(", ") })
    })?;
    let kind = kind_of(&old).ok_or("Only parts and assemblies can be renamed.")?;
    let wanted = bare(to);
    let steps: Vec<&str> = wanted.split('/').map(str::trim).collect();
    if wanted.is_empty() || steps.iter().any(|s| s.is_empty() || *s == "." || *s == ".." || s.starts_with('.') || s.contains([':', '*', '?', '"', '<', '>', '|'])) {
        return Err(format!("“{to}” cannot be used as a name. Use letters, digits and spaces, with `/` between a folder and the name."));
    }
    let mut new = folder.to_path_buf();
    for step in &steps[..steps.len() - 1] {
        new.push(step);
    }
    new.push(format!("{}{kind}", steps[steps.len() - 1]));
    if tidy(&new) == tidy(&old) {
        return Err("That is the name it already has.".into());
    }
    if new.exists() {
        return Err(format!("There is already a file called “{}”. Choose another name.", name_of(folder, &new)));
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("The folder could not be made: {e}"))?;
    }
    std::fs::rename(&old, &new).map_err(|e| format!("The file could not be renamed: {e}"))?;

    // Assemblies name their parts by file: point each one that used the old name at the new, and, if it is an
    // assembly that moved, its own parts from where it now is.
    let mut assemblies = vec![];
    for file in files(folder).into_iter().filter(|f| matches!(kind_of(f), Some(".assembly.json" | ".drawing.json"))) {
        let Some(mut value) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { continue };
        // An assembly names its parts' files; a drawing, the files its views show.
        let (list, field) = if kind_of(&file) == Some(".drawing.json") { ("views", "source") } else { ("parts", "file") };
        let here = file.parent().unwrap_or(folder).to_path_buf();
        // Where this assembly's parts were written relative to: its own old place, if it is the file that moved.
        let was_here = if tidy(&file) == tidy(&new) { old.parent().unwrap_or(folder).to_path_buf() } else { here.clone() };
        let mut changed = false;
        for part in value[list].as_array_mut().into_iter().flatten() {
            let Some(named) = part[field].as_str() else { continue };
            let target = tidy(&was_here.join(named));
            let target = if target == tidy(&old) { new.clone() } else { target };
            let now = relative(&here, &target);
            if now != named {
                part[field] = serde_json::Value::String(now);
                changed = true;
            }
        }
        if changed && std::fs::write(&file, serde_json::to_string_pretty(&value).unwrap_or_default()).is_ok() {
            assemblies.push(file);
        }
    }
    Ok(Renamed { from: old, to: new, assemblies })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_renamed_and_moved_without_losing_its_assemblies() {
        let folder = std::env::temp_dir().join(format!("sprocky-project-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join(".sprocky")).unwrap();
        for name in ["plate.sprocky.json", "pin.sprocky.json", ".sprocky/notes.json"] {
            std::fs::write(folder.join(name), "{}").unwrap();
        }
        std::fs::write(folder.join("fit.assembly.json"), r#"{"parts":[{"id":"plate","file":"plate.sprocky.json"},{"id":"pin","file":"pin.sprocky.json"}],"mates":[]}"#).unwrap();
        let names = |folder: &Path| files(folder).iter().map(|f| name_of(folder, f)).collect::<Vec<_>>();
        assert_eq!(names(&folder), ["fit", "pin", "plate"], "the assistant's own folder is not listed");
        assert_eq!(find(&folder, "Pin.sprocky.json"), Some(folder.join("pin.sprocky.json")));

        // A new name: the assembly follows.
        let done = rename(&folder, "pin", "Dowel pin").unwrap();
        assert_eq!((done.to.clone(), done.assemblies.clone()), (folder.join("Dowel pin.sprocky.json"), vec![folder.join("fit.assembly.json")]));
        assert!(std::fs::read_to_string(folder.join("fit.assembly.json")).unwrap().contains(r#""file": "Dowel pin.sprocky.json""#));
        // Into a folder: found by its short name still, listed after the files at the top.
        rename(&folder, "dowel pin", "hardware/Dowel pin").unwrap();
        assert_eq!(names(&folder), ["fit", "plate", "hardware/Dowel pin"]);
        assert_eq!(find(&folder, "dowel pin"), Some(folder.join("hardware/Dowel pin.sprocky.json")));
        assert!(std::fs::read_to_string(folder.join("fit.assembly.json")).unwrap().contains(r#""file": "hardware/Dowel pin.sprocky.json""#));
        // The assembly itself moved: its parts are named from where it now is.
        let done = rename(&folder, "fit", "assemblies/Fit check").unwrap();
        let text = std::fs::read_to_string(&done.to).unwrap();
        assert!(text.contains(r#""file": "../plate.sprocky.json""#) && text.contains(r#""file": "../hardware/Dowel pin.sprocky.json""#), "{text}");
        assert_eq!(relative(&folder.join("assemblies"), &folder.join("hardware/x.json")), "../hardware/x.json");

        // Nothing is overwritten, nothing leaves the project, and a missing file says what there is.
        assert!(rename(&folder, "plate", "hardware/Dowel pin").unwrap_err().contains("already"));
        assert!(rename(&folder, "plate", "../outside").unwrap_err().contains("cannot be used"));
        assert!(rename(&folder, "bolt", "screw").unwrap_err().contains("plate"));
        assert!(folder.join("plate.sprocky.json").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
