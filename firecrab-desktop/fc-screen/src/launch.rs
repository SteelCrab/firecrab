//! An installed app opens from its desktop entry, without a shell.
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const FOLDERS: [&str; 2] = ["/usr/local/share/applications", "/usr/share/applications"];
const LIMIT: u64 = 128 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Launch {
    pub argv: Vec<String>,
    pub folder: Option<PathBuf>,
}

/// The same rule as the app list: a desktop file name can never name a folder.
fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// `None` when no folder has `<id>.desktop`, so the caller can try a program of that name.
pub fn find(id: &str, folders: &[&str]) -> Result<Option<Launch>, &'static str> {
    if !valid_id(id) {
        return Ok(None);
    }
    for folder in folders {
        let path = Path::new(folder).join(format!("{id}.desktop"));
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= LIMIT)
        {
            return Err("The app's desktop file is not readable.");
        }
        let mut text = String::new();
        file.take(LIMIT)
            .read_to_string(&mut text)
            .map_err(|_| "The app's desktop file is not readable.")?;
        return parse(&text).map(Some);
    }
    Ok(None)
}

fn parse(text: &str) -> Result<Launch, &'static str> {
    let fields: BTreeMap<_, _> = text
        .lines()
        .skip_while(|l| l.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    let field = |key: &str| fields.get(key).copied().unwrap_or_default();
    if field("Type") != "Application" {
        return Err("This desktop file does not describe an app.");
    }
    if field("Terminal").eq_ignore_ascii_case("true") {
        return Err("This app runs in a terminal. Open it in the sandbox terminal instead.");
    }
    let argv = arguments(field("Exec")).ok_or("The app's command line is not valid.")?;
    let folder = Some(Path::new(field("Path")))
        .filter(|p| p.is_absolute() && p.is_dir())
        .map(Path::to_path_buf);
    Ok(Launch { argv, folder })
}

/// Desktop entry quoting, with every field code dropped and `%%` kept as `%`.
fn arguments(exec: &str) -> Option<Vec<String>> {
    if exec.len() > 4096 {
        return None;
    }
    let mut words = vec![];
    let mut word = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in exec.replace("\\\\", "\\").chars() {
        if escaped {
            word.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ if c.is_control() => return None,
            _ => word.push(c),
        }
    }
    if quoted || escaped {
        return None;
    }
    if !word.is_empty() {
        words.push(word);
    }
    let mut argv = vec![];
    for arg in words {
        let mut out = String::new();
        let mut chars = arg.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => out.push('%'),
                Some(
                    'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'i' | 'c' | 'k' | 'v' | 'm',
                ) => {}
                _ => return None,
            }
        }
        if !out.is_empty() {
            argv.push(out);
        }
    }
    argv.first()
        .is_some_and(|cmd| !cmd.starts_with('-') && !cmd.contains('='))
        .then_some(argv)
}

/// Programs that start a shell for their own use find one that exists.
pub fn shell() -> &'static str {
    if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_lines_become_arguments_without_field_codes_or_a_shell() {
        for (exec, argv) in [
            ("nautilus --new-window %U", vec!["nautilus", "--new-window"]),
            (
                r#"draw "a b" --open=%u 100%% %i %c"#,
                vec!["draw", "a b", "--open=", "100%"],
            ),
            (
                r#"sh -c "echo \$HOME; date""#,
                vec!["sh", "-c", "echo $HOME; date"],
            ),
            (r"/opt/My\\ App/run", vec!["/opt/My App/run"]),
        ] {
            assert_eq!(arguments(exec).unwrap(), argv, "{exec}");
        }
        for bad in [
            "",
            "%U",
            "-x run",
            "A=1 run",
            "run \"open",
            "run %z",
            "run\u{7}",
        ] {
            assert!(arguments(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn an_app_id_opens_its_desktop_entry_and_never_leaves_the_folders() {
        let base = std::env::temp_dir().join(format!("fc-launch-{}", std::process::id()));
        let (local, share) = (base.join("local"), base.join("share"));
        for dir in [&local, &share, &base.join("work")] {
            fs::create_dir_all(dir).unwrap();
        }
        let entry = |exec: &str, extra: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName=Files\nExec={exec}\n{extra}\n[Desktop Action new]\nExec=other\n"
            )
        };
        let work = base.join("work");
        fs::write(
            local.join("org.gnome.Nautilus.desktop"),
            entry("nautilus %U", &format!("Path={}", work.display())),
        )
        .unwrap();
        fs::write(share.join("org.gnome.Nautilus.desktop"), entry("wrong", "")).unwrap();
        fs::write(share.join("vim.desktop"), entry("vim %F", "Terminal=true")).unwrap();
        fs::write(
            share.join("link.desktop"),
            "[Desktop Entry]\nType=Link\nURL=https://example.org\n",
        )
        .unwrap();
        fs::write(base.join("x.desktop"), entry("outside", "")).unwrap();
        let folders = [local.to_str().unwrap(), share.to_str().unwrap()];
        assert_eq!(
            find("org.gnome.Nautilus", &folders).unwrap(),
            Some(Launch {
                argv: vec!["nautilus".into()],
                folder: Some(work),
            })
        );
        assert!(find("vim", &folders).unwrap_err().contains("terminal"));
        assert!(find("link", &folders).is_err());
        for hostile in ["../x", "a/../../x", "/x", ".x", "x\n", "gedit"] {
            assert_eq!(find(hostile, &folders), Ok(None), "{hostile}");
        }
        fs::remove_dir_all(base).unwrap();
    }
}
