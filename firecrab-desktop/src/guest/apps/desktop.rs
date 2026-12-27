use std::collections::{BTreeMap, BTreeSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{Reader, events::Event};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::super::shell::clean;
use super::{App, Package, valid_id, valid_package};

pub(super) const FILES: &str = r#"
for file in /usr/local/share/applications/*.desktop /usr/share/applications/*.desktop /root/.local/share/applications/*.desktop; do
    [ -f "$file" ] && [ ! -L "$file" ] || continue
    id=${file##*/}; id=${id%.desktop}
    case "$id" in *[!A-Za-z0-9._-]*|'') continue;; esac
    printf '%s\t' "$file"
    head -c 131072 "$file" | awk '
        /^\[Desktop Entry\]/ {show=1; print; next}
        /^\[/ {show=0}
        show && /^(Type|Name|Comment|Hidden|NoDisplay|Terminal|Categories|Icon|Exec|Path|X-GNOME-Settings-Panel|OnlyShowIn)(\[[a-zA-Z0-9_@.-]+\])?=/ {
            if ($0 ~ /^Exec=/ && ($0 ~ /[[:space:]][A-Za-z_][A-Za-z0-9_]*=/ || length > 4096)) next
            print
        }' | base64 | tr -d '\n'
    printf '\n'
done
"#;

pub(super) const LEDGER: &str = r#"
if [ -f /var/lib/firecrab/apps.json ]; then head -c 1048576 /var/lib/firecrab/apps.json; fi
"#;

pub(super) const ICON: &str = r#"
for f in /usr/share/icons/hicolor/{SIZE}/apps/"$1".png /usr/share/pixmaps/"$1".png /usr/share/icons/hicolor/scalable/apps/"$1".svg /usr/share/pixmaps/"$1".svg; do
    [ -f "$f" ] && [ ! -L "$f" ] || continue
    [ "$(wc -c < "$f")" -le 65536 ] || continue
    head -c 65536 "$f" | base64
    break
done
"#;

#[derive(Deserialize)]
pub(super) struct Ledger {
    pub(super) installed: BTreeMap<String, u64>,
    #[serde(default)]
    pub(super) prepared: BTreeSet<String>,
    #[serde(default)]
    pub(super) partial: bool,
}

impl Ledger {
    pub(super) fn read(text: &str) -> Option<Self> {
        let ledger: Self = serde_json::from_str(text).ok()?;
        ledger
            .installed
            .keys()
            .chain(ledger.prepared.iter())
            .all(|p| valid_package(p))
            .then_some(ledger)
    }
}

#[derive(Default)]
pub(super) struct Installed {
    pub owners: BTreeMap<String, String>,
    pub packages: BTreeMap<String, Package>,
}

impl Installed {
    pub(super) fn owner(&mut self, path: &str, name: &str) {
        if path.starts_with('/') && valid_package(name) {
            self.owners.insert(path.to_owned(), name.to_owned());
        }
    }

    pub(super) fn add(&mut self, name: &str, version: &str, bytes: Option<u64>) {
        if valid_package(name) {
            self.packages.insert(
                name.into(),
                Package {
                    name: name.into(),
                    version: clean(version),
                    bytes,
                },
            );
        }
    }
}

pub(super) struct Entry {
    pub app: App,
    pub exec: String,
    pub icon: Option<String>,
    pub path: String,
    pub directory: Option<String>,
}

fn parse(path: &str, file: &str, language: &str) -> Option<Entry> {
    let (folder, base) = path.rsplit_once('/')?;
    if !matches!(
        folder,
        "/usr/share/applications"
            | "/usr/local/share/applications"
            | "/root/.local/share/applications"
    ) {
        return None;
    }
    let id = base.strip_suffix(".desktop")?;
    if !valid_id(id) {
        return None;
    }
    let fields: BTreeMap<_, _> = file
        .lines()
        .skip_while(|l| l.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    let field = |key: &str| fields.get(key).copied().unwrap_or_default();
    let language = language
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('-', "_");
    let lang = language.split('_').next().unwrap_or_default();
    let localized = |key: &str| {
        let value = fields
            .get(format!("{key}[{language}]").as_str())
            .or_else(|| fields.get(format!("{key}[{lang}]").as_str()))
            .copied()
            .unwrap_or_else(|| field(key));
        clean(
            &value
                .replace("\\s", " ")
                .replace("\\n", " ")
                .replace("\\t", " ")
                .replace("\\\\", "\\"),
        )
    };
    let name = localized("Name");
    let exec = field("Exec");
    if field("Type") != "Application"
        || name.is_empty()
        || exec.is_empty()
        || exec.len() > 4096
        || ["NoDisplay", "Hidden", "Terminal"]
            .iter()
            .any(|flag| field(flag).eq_ignore_ascii_case("true"))
        || !field("X-GNOME-Settings-Panel").is_empty()
        || field("Categories").split(';').any(|c| {
            matches!(
                c,
                "Settings"
                    | "DesktopSettings"
                    | "HardwareSettings"
                    | "X-GNOME-Settings-Panel"
                    | "X-KDE-settings"
            )
        })
        || exec.contains("gnome-control-center ")
        || exec.contains("systemsettings ")
    {
        return None;
    }
    let icon = field("Icon").rsplit('/').next().unwrap_or_default();
    let icon = icon
        .strip_suffix(".svg")
        .or_else(|| icon.strip_suffix(".png"))
        .unwrap_or(icon);
    Some(Entry {
        path: path.into(),
        directory: Some(field("Path"))
            .filter(|s| s.starts_with('/') && !s.chars().any(char::is_control))
            .map(|s| s.replace("\\s", " ").replace("\\\\", "\\")),
        exec: exec.into(),
        icon: valid_id(icon).then(|| icon.into()),
        app: App {
            id: id.into(),
            name,
            about: localized("Comment"),
            categories: field("Categories")
                .split(';')
                .filter(|c| valid_id(c))
                .take(32)
                .map(str::to_owned)
                .collect(),
            ..App::default()
        },
    })
}

pub(super) fn entries(
    text: &str,
    language: &str,
    installed: &Installed,
    ledger: Option<&Ledger>,
) -> Vec<Entry> {
    let korean = language.split(['-', '_', '.']).next() == Some("ko");
    let choices = if korean {
        super::shelf().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut by_id = BTreeMap::new();
    for (path, data) in text.lines().filter_map(|l| l.split_once('\t')) {
        let Ok(data) = STANDARD.decode(data) else {
            continue;
        };
        let id = path.rsplit('/').next().unwrap_or_default();
        if !path.starts_with("/root/") && by_id.contains_key(id) {
            continue;
        }
        let file = String::from_utf8_lossy(&data);
        let mut entry = parse(path, &file, language);
        if let Some(entry) = &mut entry
            && let Some(owner) = installed.owners.get(path)
        {
            let app = &mut entry.app;
            // Ubuntu can move desktop translations into a separate language pack.
            if korean
                && !file
                    .lines()
                    .any(|line| line.starts_with("Name[ko]") || line.starts_with("Name[ko_"))
                && let Some(choice) = choices
                    .iter()
                    .find(|c| c.name == app.name && c.packages.values().any(|p| p == owner))
            {
                app.name = choice.title(crate::words::Words::KO).to_owned();
            }
            app.package = Some(owner.clone());
            if let Some(p) = installed.packages.get(owner) {
                app.version = Some(p.version.clone());
                app.bytes = p.bytes;
            }
            if let Some(ledger) = ledger {
                app.since = ledger.installed.get(owner).copied();
                app.ours = if app.since.is_some() {
                    Some(true)
                } else {
                    (!ledger.partial).then_some(false)
                };
            }
        }
        by_id.insert(id, entry);
    }
    let mut rows: Vec<_> = by_id.into_values().flatten().collect();
    rows.sort_by_cached_key(|e| e.app.name.to_lowercase());
    rows
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Png,
    Svg,
}

pub struct Icon {
    pub format: Format,
    pub hash: String,
    pub bytes: Vec<u8>,
}

impl Icon {
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() > 65536 {
            return None;
        }
        let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
            for dim in bytes.get(16..24)?.as_chunks::<4>().0 {
                if !(1..=1024).contains(&u32::from_be_bytes(*dim)) {
                    return None;
                }
            }
            Format::Png
        } else if static_svg(std::str::from_utf8(&bytes).ok()?) {
            Format::Svg
        } else {
            return None;
        };
        Some(Self {
            hash: format!("{:x}", Sha256::digest(&bytes)),
            format,
            bytes,
        })
    }
}

fn static_svg(text: &str) -> bool {
    let mut xml = Reader::from_str(text);
    let mut root = false;
    let mut depth = 0usize;
    loop {
        match xml.read_event() {
            Ok(ref event @ (Event::Start(ref tag) | Event::Empty(ref tag))) => {
                let name = tag.local_name();
                if depth == 0 && (root || name.as_ref() != b"svg") {
                    return false;
                }
                root = true;
                if !matches!(
                    name.as_ref(),
                    b"svg"
                        | b"path"
                        | b"g"
                        | b"circle"
                        | b"ellipse"
                        | b"rect"
                        | b"line"
                        | b"polyline"
                        | b"polygon"
                        | b"defs"
                        | b"linearGradient"
                        | b"radialGradient"
                        | b"stop"
                        | b"clipPath"
                        | b"title"
                        | b"desc"
                        | b"metadata"
                ) {
                    return false;
                }
                for attr in tag.attributes() {
                    let Ok(attr) = attr else { return false };
                    let key =
                        String::from_utf8_lossy(attr.key.local_name().as_ref()).to_lowercase();
                    let value = String::from_utf8_lossy(&attr.value).to_lowercase();
                    if key.starts_with("on")
                        || key == "href"
                        || value.contains(['&', '\\', '@'])
                        || value.replace("url(#", "").contains("url")
                    {
                        return false;
                    }
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
                if depth > 64 {
                    return false;
                }
            }
            Ok(Event::End(_)) if depth > 0 => depth -= 1,
            Ok(Event::Eof) => return root && depth == 0,
            Ok(Event::Decl(_) | Event::Comment(_) | Event::Text(_)) => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &str = "[Desktop Entry]\nType=Application\nName=Viewer\nName[ko]=사진 보기\nExec=loupe %U\nIcon=loupe\nCategories=Graphics;\n[Desktop Action Edit]\nName=Other";
    const PATH: &str = "/usr/share/applications/loupe.desktop";

    #[test]
    fn alternate_actions_do_not_rename_an_app_or_expose_hidden_panels() {
        assert_eq!(parse(PATH, FILE, "ko-KR").unwrap().app.name, "사진 보기");
        for extra in [
            "Hidden=true",
            "NoDisplay=true",
            "Terminal=true",
            "Categories=Settings;",
            "X-GNOME-Settings-Panel=wifi",
        ] {
            assert!(parse(PATH, &FILE.replace("[Desktop Action Edit]", extra), "en").is_none());
        }
    }

    #[test]
    fn hostile_text_and_an_unreadable_ledger_do_not_hide_installed_apps() {
        let file = FILE.replace("Viewer", &format!("<i>\x1b\u{202e}{}", "a".repeat(10000)));
        let data = STANDARD.encode([file.as_bytes(), b"\xff"].concat());
        let mut owners = Installed::default();
        owners.owner(PATH, "loupe");
        owners.add("loupe", "1", Some(32));
        for ledger in ["", "not JSON", r#"{"installed":{"../x":1}}"#] {
            let rows = entries(
                &format!("{PATH}\t{data}"),
                "en",
                &owners,
                Ledger::read(ledger).as_ref(),
            );
            let app = &rows[0].app;
            assert_eq!(app.ours, None);
            assert_eq!(app.name.chars().count(), 200);
            assert!(!app.name.contains(['<', '\x1b', '\u{202e}']));
            assert_eq!(app.bytes, Some(32));
        }
    }

    #[test]
    fn icons_are_small_passive_and_addressed_by_content() {
        let bytes = b"<svg><path d='M1 1'/></svg>".to_vec();
        let icon = Icon::read(bytes.clone()).unwrap();
        assert_eq!(icon.hash, Icon::read(bytes).unwrap().hash);
        for data in [
            vec![0; 65537],
            b"<svg onload='alert()'/>".to_vec(),
            b"<svg><script/></svg>".to_vec(),
            b"<svg><path fill='url(http://host)'/></svg>".to_vec(),
        ] {
            assert!(Icon::read(data).is_none());
        }
    }
}
