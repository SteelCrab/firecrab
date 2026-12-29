//! Choosing a folder by its path, where there is no dialog of the system for it.

use std::path::{MAIN_SEPARATOR, Path, PathBuf, is_separator};

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The path that somebody typed: `~` is the home folder, and without a start it is in there.
pub fn typed(text: &str) -> PathBuf {
    let text = text.trim();
    let home = home().unwrap_or_default();
    match text.strip_prefix('~') {
        Some("") => home,
        Some(rest) if rest.starts_with(is_separator) => {
            home.join(rest.trim_start_matches(is_separator))
        }
        _ => home.join(text),
    }
}

/// The folders that `text` can go on to, each as a whole text to type, in order. Hidden
/// ones only when their dot is typed.
pub fn inside(text: &str) -> Vec<String> {
    complete(text, false)
}
pub fn key_paths(text: &str) -> Vec<String> {
    complete(text, true)
}

fn complete(text: &str, files: bool) -> Vec<String> {
    let text = if text.trim() == "~" {
        format!("~{MAIN_SEPARATOR}")
    } else {
        text.trim_start().to_owned()
    };
    let split = text.rfind(is_separator).map_or(0, |at| at + 1);
    let (before, start) = text.split_at(split);
    let Ok(entries) = std::fs::read_dir(typed(before)) else {
        return Vec::new();
    };
    let lower = start.to_lowercase();
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.chars().any(char::is_control) {
                return None;
            }
            let path = entry.path();
            if is_folder(&path) {
                Some(format!("{name}{MAIN_SEPARATOR}"))
            } else if files && path.is_file() {
                Some(name)
            } else {
                None
            }
        })
        .filter(|name| name.to_lowercase().starts_with(&lower))
        .filter(|name| start.starts_with('.') || !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
        .into_iter()
        .map(|name| format!("{before}{name}"))
        .collect()
}

/// Follows links, as the command does.
fn is_folder(path: &Path) -> bool {
    path.metadata().is_ok_and(|data| data.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_is_whole() {
        let home = home().unwrap();
        assert_eq!(typed("~"), home);
        assert_eq!(typed(" ~/work "), home.join("work"));
        assert_eq!(typed("work"), home.join("work"));
        let whole = std::env::temp_dir();
        assert_eq!(typed(whole.to_str().unwrap()), whole);
        // Another user's home is not known here: a folder with that name.
        assert_eq!(typed("~other"), home.join("~other"));
    }

    #[test]
    fn a_path_goes_on_to_the_folders_inside() {
        let root = std::env::temp_dir().join(format!("firecrab-folders-{}", std::process::id()));
        for name in ["Work", "web", ".hidden", "other"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("words.txt"), "").unwrap();
        let start = format!("{}{MAIN_SEPARATOR}", root.display());
        let found = |typed: &str| {
            let whole = inside(&format!("{start}{typed}"));
            let name = |path: String| path[start.len()..path.len() - 1].to_owned();
            whole.into_iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(found(""), ["other", "web", "Work"]);
        assert_eq!(found("w"), ["web", "Work"]);
        assert_eq!(found("."), [".hidden"]);
        assert!(found("no/").is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn key_paths_complete_file_names_without_reading_file_contents() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("desk.pub"), "sample").unwrap();
    let prefix = format!("{}{MAIN_SEPARATOR}", root.path().display());
    assert_eq!(
        key_paths(&format!("{prefix}de")),
        vec![format!("{prefix}desk.pub")]
    );
    assert!(inside(&prefix).is_empty());
}
