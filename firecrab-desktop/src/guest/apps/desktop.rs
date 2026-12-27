use std::collections::{BTreeMap, BTreeSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{
    NsReader,
    events::Event,
    name::{Namespace, ResolveResult},
};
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

/// Icon themes link many names to one file. A link counts only when it ends in a system folder.
pub(super) const ICON: &str = r#"
for f in /usr/share/icons/hicolor/{SIZE}/apps/"$1".png /usr/share/pixmaps/"$1".png /usr/share/icons/hicolor/scalable/apps/"$1".svg /usr/share/pixmaps/"$1".svg; do
    if [ -L "$f" ]; then
        f=$(readlink -f "$f") || continue
        case $f in /usr/share/*|/usr/lib/*|/opt/*) ;; *) continue;; esac
    fi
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
        || input_method(id)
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

/// Input-method daemons start without a window, so they are no app to open.
fn input_method(id: &str) -> bool {
    matches!(id, "org.fcitx.Fcitx5" | "fcitx" | "fcitx5" | "ibus")
        || id.starts_with("org.freedesktop.IBus.")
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

/// Always a PNG: an SVG is drawn on this computer, so no face ever gets SVG.
pub struct Icon {
    pub hash: String,
    pub bytes: Vec<u8>,
}

impl Icon {
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() > 65536 {
            return None;
        }
        let bytes = if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
            for dim in bytes.get(16..24)?.as_chunks::<4>().0 {
                if !(1..=1024).contains(&u32::from_be_bytes(*dim)) {
                    return None;
                }
            }
            bytes
        } else {
            let text = std::str::from_utf8(&bytes).ok()?;
            if !static_svg(text) {
                return None;
            }
            draw(text)?
        };
        Some(Self {
            hash: format!("{:x}", Sha256::digest(&bytes)),
            bytes,
        })
    }
}

/// The side of a drawn icon in pixels.
const SIDE: u32 = 128;

/// Draws a checked SVG, centred. No fonts, files, images or network are read.
fn draw(text: &str) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_str(text, &usvg::Options::default(), &resolvers).ok()?;
    let size = tree.size();
    let side = SIDE as f32;
    let scale = (side / size.width()).min(side / size.height());
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (side - size.width() * scale) / 2.,
        (side - size.height() * scale) / 2.,
    );
    let mut pixmap = tiny_skia::Pixmap::new(SIDE, SIDE)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

/// One element of a checked SVG, for the limits on the work of drawing it.
#[derive(Default)]
struct Node {
    id: Option<String>,
    /// `href="#id"` and `url(#id)`.
    links: Vec<String>,
    children: Vec<usize>,
    is_use: bool,
    /// Inside `metadata` or an element of an editor. It is never drawn, so nothing may link here.
    note: bool,
}

const SVG: Namespace = Namespace(b"http://www.w3.org/2000/svg");
const XLINK: Namespace = Namespace(b"http://www.w3.org/1999/xlink");
const XML: Namespace = Namespace(b"http://www.w3.org/XML/1998/namespace");

/// Shapes, gradients and the simple effects of GNOME icons. Links only point inside the file.
fn static_svg(text: &str) -> bool {
    let mut xml = NsReader::from_str(text);
    let mut nodes: Vec<Node> = vec![];
    let mut open: Vec<usize> = vec![];
    let (mut uses, mut filters) = (0, 0);
    loop {
        let (space, event) = match xml.read_event() {
            Ok(event) => xml.resolver().resolve_event(event),
            Err(_) => return false,
        };
        match event {
            ref event @ (Event::Start(ref tag) | Event::Empty(ref tag)) => {
                let name = tag.local_name();
                let name = name.as_ref();
                if open.is_empty() && (!nodes.is_empty() || name != b"svg") {
                    return false;
                }
                let foreign = matches!(space, ResolveResult::Bound(space) if space != SVG);
                let note = !open.is_empty()
                    && (foreign
                        || name == b"metadata"
                        || open.last().is_some_and(|&parent| nodes[parent].note));
                if !note
                    && !matches!(
                        name,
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
                            | b"mask"
                            | b"symbol"
                            | b"use"
                            | b"filter"
                            | b"feColorMatrix"
                            | b"feGaussianBlur"
                            | b"feOffset"
                            | b"feBlend"
                            | b"feFlood"
                            | b"feComposite"
                            | b"feMerge"
                            | b"feMergeNode"
                            | b"title"
                            | b"desc"
                    )
                {
                    return false;
                }
                let linked = matches!(name, b"use" | b"linearGradient" | b"radialGradient");
                let mut node = Node {
                    is_use: name == b"use",
                    note,
                    ..Node::default()
                };
                for attr in tag.attributes() {
                    let Ok(attr) = attr else { return false };
                    // The names of namespaces, and what an editor wrote for itself.
                    let (space, _) = xml.resolver().resolve_attribute(attr.key);
                    if attr.key.as_namespace_binding().is_some()
                        || matches!(space, ResolveResult::Bound(space) if ![SVG, XLINK, XML].contains(&space))
                    {
                        continue;
                    }
                    let key =
                        String::from_utf8_lossy(attr.key.local_name().as_ref()).to_lowercase();
                    let raw = String::from_utf8_lossy(&attr.value);
                    let value = raw.to_lowercase();
                    if note {
                        if key == "id" {
                            node.id = Some(raw.to_string());
                        }
                        continue;
                    }
                    if key.starts_with("on")
                        || value.contains(['&', '\\', '@'])
                        || value.replace("url(#", "").contains("url")
                    {
                        return false;
                    }
                    match key.as_str() {
                        "href" => match raw.strip_prefix('#') {
                            Some(id) if linked && valid_id(id) => node.links.push(id.into()),
                            _ => return false,
                        },
                        "id" => node.id = Some(raw.to_string()),
                        _ => {}
                    }
                    for (id, _) in raw.split("url(#").skip(1).filter_map(|s| s.split_once(')')) {
                        node.links.push(id.into());
                    }
                }
                uses += usize::from(node.is_use);
                filters += usize::from(name == b"filter");
                let index = nodes.len();
                if let Some(&parent) = open.last() {
                    nodes[parent].children.push(index);
                }
                nodes.push(node);
                if matches!(event, Event::Start(_)) {
                    open.push(index);
                }
                if open.len() > 64 || uses > 64 || filters > 32 {
                    return false;
                }
            }
            Event::End(_) if !open.is_empty() => {
                open.pop();
            }
            Event::Eof => return !nodes.is_empty() && open.is_empty() && cheap(&nodes),
            Event::Decl(_) | Event::Comment(_) | Event::Text(_) => {}
            // `&amp;` in a title. A document type, which could define more, is refused.
            Event::GeneralRef(_) if !open.is_empty() => {}
            _ => return false,
        }
    }
}

/// The most elements that drawing may visit, counting each mask, filter or `use` again
/// wherever it is used. A mask inside a mask could otherwise grow without end.
const WORK: usize = 4096;

/// No link into a note, no `use` inside something that is used, and a bounded amount of work.
fn cheap(nodes: &[Node]) -> bool {
    let mut ids = BTreeMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if let Some(id) = &node.id
            && ids.insert(id.as_str(), index).is_some()
        {
            return false;
        }
    }
    if nodes
        .iter()
        .flat_map(|node| &node.links)
        .filter_map(|id| ids.get(id.as_str()))
        .any(|&target| nodes[target].note)
    {
        return false;
    }
    fn has_use(nodes: &[Node], at: usize) -> bool {
        nodes[at].is_use || nodes[at].children.iter().any(|&c| has_use(nodes, c))
    }
    for node in nodes.iter().filter(|node| node.is_use) {
        if node
            .links
            .iter()
            .filter_map(|id| ids.get(id.as_str()))
            .any(|&target| has_use(nodes, target))
        {
            return false;
        }
    }
    /// `None`: a loop, or too much work.
    fn work(
        nodes: &[Node],
        ids: &BTreeMap<&str, usize>,
        at: usize,
        known: &mut [Option<usize>],
        path: &mut Vec<usize>,
    ) -> Option<usize> {
        if let Some(done) = known[at] {
            return Some(done);
        }
        if path.contains(&at) || path.len() > 256 {
            return None;
        }
        path.push(at);
        let node = &nodes[at];
        let mut total = 1usize;
        let linked = node
            .links
            .iter()
            .filter_map(|id| ids.get(id.as_str()).copied());
        for next in node.children.iter().copied().chain(linked) {
            total = total.checked_add(work(nodes, ids, next, known, path)?)?;
            if total > WORK {
                return None;
            }
        }
        path.pop();
        known[at] = Some(total);
        Some(total)
    }
    work(nodes, &ids, 0, &mut vec![None; nodes.len()], &mut vec![]).is_some()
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

    fn pixels(icon: &Icon) -> resvg::tiny_skia::Pixmap {
        resvg::tiny_skia::Pixmap::decode_png(&icon.bytes).unwrap()
    }

    #[test]
    fn a_gnome_icon_is_drawn_into_a_png_with_pixels() {
        let svg = include_bytes!("../../../tests/data/gnome-like-app.svg");
        let icon = Icon::read(svg.to_vec()).unwrap();
        assert!(icon.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let image = pixels(&icon);
        assert_eq!((image.width(), image.height()), (SIDE, SIDE));
        let seen = image.pixels().iter().filter(|p| p.alpha() > 200).count();
        assert!(seen > 128 * 128 / 2, "{seen}");
        // The blue body, and the white light of the mask on it.
        let at = |x: u32, y: u32| image.pixel(x, y).unwrap().demultiply();
        assert!(at(20, 100).blue() > 150 && at(20, 100).red() < 100);
        assert!(at(64, 56).red() > at(20, 100).red());
        // Words about the author do not stop the drawing.
        let note = Icon::read(
            br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:cc="http://creativecommons.org/ns#" viewBox="0 0 1 1"><metadata><cc:Work/></metadata><rect width="1" height="1"/></svg>"#.to_vec(),
        )
        .unwrap();
        assert_eq!(pixels(&note).pixel(64, 64).unwrap().alpha(), 255);
        // A wide icon is centred, not cut.
        let wide = Icon::read(
            br#"<svg viewBox="0 0 200 100"><rect width="200" height="100"/></svg>"#.to_vec(),
        )
        .unwrap();
        let wide = pixels(&wide);
        assert_eq!(wide.pixel(64, 10).unwrap().alpha(), 0);
        assert_eq!(wide.pixel(64, 64).unwrap().alpha(), 255);
        assert_eq!(wide.pixel(127, 64).unwrap().alpha(), 255);
    }

    #[test]
    fn links_stay_inside_the_icon_and_the_work_of_drawing_is_limited() {
        let fan = |levels: usize| {
            let mut svg = String::from("<svg>");
            for level in 0..levels {
                svg.push_str(&format!("<mask id='m{level}'>"));
                for _ in 0..4 {
                    svg.push_str(&format!(
                        "<rect width='9' height='9' mask='url(#m{})'/>",
                        level + 1
                    ));
                }
                svg.push_str("</mask>");
            }
            svg.push_str(&format!("<mask id='m{levels}'/><g mask='url(#m0)'/></svg>"));
            svg
        };
        let many = |name: &str, count: usize| {
            format!(
                "<svg><path id='p' d='M0 0h1v1z'/>{}</svg>",
                format!("<{name}/>").repeat(count)
            )
        };
        for good in [
            "<svg><path id='p' d='M0 0h1v1z'/><use href='#p' x='2'/></svg>".to_string(),
            "<svg><linearGradient id='a'/><radialGradient id='b' xlink:href='#a'/></svg>".into(),
            many("use href='#p'", 64),
            many("filter", 32),
            fan(3),
            // The words that most GNOME and Inkscape icons carry about themselves.
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:dc="http://purl.org/dc/elements/1.1/"
                xmlns:i="http://www.inkscape.org/namespaces/inkscape" i:export-filename="C:\a&amp;b.png">
                <i:namedview id="v" pagecolor="@"/><title>A &amp; B</title>
                <metadata id="m"><dc:type dc:resource="http://purl.org/dc/dcmitype/StillImage"/>
                <dc:title>A &amp; B</dc:title></metadata><path d="M0 0"/></svg>"#
                .into(),
        ] {
            assert!(static_svg(&good), "{good}");
        }
        for bad in [
            // A `use` inside something that is used.
            "<svg><g id='a'><use href='#b'/></g><path id='b' d='M0 0'/><use href='#a'/></svg>"
                .to_string(),
            "<svg><path id='b' d='M0 0'/><use id='a' href='#b'/><use href='#a'/></svg>".into(),
            "<svg><g id='a'><use href='#a'/></g></svg>".into(),
            many("use href='#p'", 65),
            many("filter", 33),
            fan(8),
            "<svg><g id='a' mask='url(#b)'/><mask id='b'><g mask='url(#a)'/></mask></svg>".into(),
            "<svg><path id='a' d='M0 0'/><path id='a' d='M0 0'/></svg>".into(),
            "<svg><use href='other.svg#a'/></svg>".into(),
            "<svg><use href='data:image/svg+xml;base64,PHN2Zy8+'/></svg>".into(),
            "<svg><path href='#a' d='M0 0'/></svg>".into(),
            "<svg><filter><feImage href='#a'/></filter></svg>".into(),
            "<svg><filter><feTurbulence/></filter></svg>".into(),
            "<svg><image href='#a'/></svg>".into(),
            "<svg><text>a</text></svg>".into(),
            "<!DOCTYPE svg [<!ENTITY a 'b'>]><svg><title>&a;</title></svg>".into(),
            // A link may not draw what was not checked.
            "<svg><metadata><g id='a'><image/></g></metadata><use href='#a'/></svg>".into(),
            "<svg xmlns:i='urn:i'><i:g><mask id='a'/></i:g><g mask='url(#a)'/></svg>".into(),
            "<svg><style>*{fill:red}</style></svg>".into(),
        ] {
            assert!(!static_svg(&bad), "{bad}");
        }
    }

    #[test]
    fn input_method_daemons_are_not_apps() {
        for id in [
            "org.fcitx.Fcitx5",
            "fcitx",
            "fcitx5",
            "ibus",
            "org.freedesktop.IBus.Panel.Wayland.Gtk3",
        ] {
            let path = format!("/usr/share/applications/{id}.desktop");
            assert!(parse(&path, FILE, "en").is_none(), "{id}");
        }
        assert!(
            parse(
                "/usr/share/applications/org.fcitx.fcitx5-config-qt.desktop",
                FILE,
                "en"
            )
            .is_some()
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_icon_link_counts_only_when_it_ends_in_a_system_folder() {
        use std::os::unix::fs::symlink;
        use std::{fs, process::Command};
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        for dir in ["pixmaps", "system/icons", "elsewhere"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("system/icons/good.svg"), "inside").unwrap();
        fs::write(root.join("elsewhere/bad.svg"), "outside").unwrap();
        symlink(
            root.join("system/icons/good.svg"),
            root.join("elsewhere/hop.svg"),
        )
        .unwrap();
        symlink(
            root.join("system/icons/good.svg"),
            root.join("pixmaps/good.svg"),
        )
        .unwrap();
        symlink(root.join("elsewhere/hop.svg"), root.join("pixmaps/hop.svg")).unwrap();
        symlink(root.join("elsewhere/bad.svg"), root.join("pixmaps/bad.svg")).unwrap();
        symlink(
            "../elsewhere/../elsewhere/bad.svg",
            root.join("pixmaps/up.svg"),
        )
        .unwrap();
        let path = root.to_str().unwrap();
        let script = ICON
            .replace("/usr/share/*", &format!("{path}/system/*"))
            .replace("/usr/share/pixmaps", &format!("{path}/pixmaps"))
            .replace("/usr/share/icons", &format!("{path}/icons"));
        let icon = |name: &str| {
            let out = Command::new("sh")
                .args(["-c", &script, "sh", name])
                .output()
                .unwrap();
            String::from_utf8(STANDARD.decode(out.stdout.trim_ascii()).unwrap()).unwrap()
        };
        assert_eq!(icon("good"), "inside");
        assert_eq!(icon("hop"), "inside");
        assert_eq!(icon("bad"), "");
        assert_eq!(icon("up"), "");
    }
}
