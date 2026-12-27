//! Prints a self-contained strip of every command in two languages to stdout.
//! Pass the caption source and the directory of the base language files.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::PathBuf;

use firecrab_desktop::commands::{Catalog, Command};
use firecrab_desktop::demo::{self, Frame, LinkState, Press, Stage, State, ThingKind};
use firecrab_desktop::images;
use firecrab_desktop::words::Words;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn logo(key: &str) -> String {
    let Some(d) = images::logo(key) else {
        return String::new();
    };
    let color = images::color(key, false);
    format!(r##"<svg viewBox="0 0 24 24"><path fill="#{color:06x}" d="{d}"/></svg>"##)
}

fn render(out: &mut String, frame: Frame, button: &str) -> std::fmt::Result {
    match frame.stage {
        Stage::Scene(scene) => {
            if !scene.table.is_empty() {
                out.push_str("<div class=table><table>");
                for row in scene.table {
                    out.push_str("<tr>");
                    for cell in row {
                        let shown = if cell.len() == 36 && cell.matches('-').count() == 4 {
                            format!("{}…", cell.chars().take(8).collect::<String>())
                        } else {
                            cell.clone()
                        };
                        write!(
                            out,
                            "<td title=\"{}\">{}</td>",
                            escape(&cell).replace('"', "&quot;"),
                            escape(&shown)
                        )?;
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</table></div>");
                return Ok(());
            }
            out.push_str("<div class=scene>");
            for (i, t) in scene.things.iter().enumerate() {
                if let Some(link) = scene.links.iter().find(|l| l.to == i) {
                    let symbol = match link.state {
                        LinkState::Dashed => "┄",
                        LinkState::Joined => "━",
                        LinkState::Cut => "╱",
                        LinkState::Flow => "→",
                    };
                    write!(out, "<i>{symbol}</i>")?;
                }
                let icon = if t.logo.is_empty() {
                    let symbol = match t.kind {
                        ThingKind::Computer | ThingKind::Host => "▣",
                        ThingKind::Sandbox => "⬡",
                        ThingKind::Folder => "▰",
                        ThingKind::Clock => "◷",
                        ThingKind::Service => "⚙",
                        ThingKind::Internet | ThingKind::Network => "◎",
                        ThingKind::Volume => "▤",
                        ThingKind::Terminal => "❯_",
                        ThingKind::Pool => "⧉",
                        ThingKind::Container => "◇",
                        _ => "▦",
                    };
                    format!("<strong>{symbol}</strong>")
                } else {
                    logo(&t.logo)
                };
                let mark = match t.state {
                    State::Gone => "×",
                    State::Busy => "◌",
                    State::New => "+",
                    State::Off => "○",
                    State::On => "●",
                };
                write!(
                    out,
                    "<div class=\"item {:?}\">{icon}<b>{mark} {}</b><small>{}</small></div>",
                    t.state,
                    escape(&t.name),
                    escape(&t.note)
                )?;
            }
            out.push_str("</div>");
        }
        Stage::Form { fields, run } => {
            out.push_str("<div class=form>");
            for field in fields {
                write!(
                    out,
                    "<div class=\"field {}\"><small>{}</small>",
                    if field.active { "active" } else { "" },
                    escape(&field.label)
                )?;
                if field.choices.is_empty() {
                    write!(out, "<span>{}</span>", escape(&field.value))?;
                } else {
                    for (i, choice) in field.choices.iter().enumerate() {
                        let selected = field.selected == Some(i);
                        let icon = if selected {
                            field.logo.as_deref().map(logo).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        write!(
                            out,
                            "<span class=\"{}\">{icon}{}</span>",
                            if selected { "lit" } else { "" },
                            escape(choice)
                        )?;
                    }
                }
                out.push_str("</div>");
            }
            write!(
                out,
                "<b class=\"button {run:?}\">{}{}</b></div>",
                if run == Press::Down { "↖ " } else { "" },
                escape(button)
            )?;
        }
        Stage::Terminal { line, out: lines } => {
            write!(
                out,
                "<pre><b>$ {}</b>\n\n{}</pre>",
                escape(&line),
                escape(&lines.join("\n"))
            )?;
        }
    }
    Ok(())
}

struct Language {
    tag: &'static str,
    words: Words,
    texts: BTreeMap<String, String>,
}

impl Language {
    fn strip(&self, out: &mut String, system: &str, command: &Command) -> std::fmt::Result {
        let get = |key: &str| {
            self.texts
                .get(key)
                .unwrap_or_else(|| panic!("missing {key}"))
                .as_str()
        };
        let film = demo::film_for(command, system, self.words, get);
        write!(
            out,
            "<article lang=\"{}\"><h3>{} <small>{:.1} s</small></h3><div class=strip>",
            self.tag,
            escape(command.name(self.words)),
            film.length()
        )?;
        for (i, step) in film.steps().iter().enumerate() {
            let end = film.steps().get(i + 1).map_or(film.length(), |s| s.from);
            let show = |out: &mut String, time: f32, caption: &str| -> std::fmt::Result {
                out.push_str("<figure>");
                render(out, film.at(time), get("command.run"))?;
                write!(
                    out,
                    "<figcaption><time>{time:.1}</time> {}</figcaption></figure>",
                    escape(caption)
                )
            };
            if matches!(film.at(end - 0.05).stage, Stage::Terminal { .. }) {
                show(out, end - 1.7, &step.caption)?;
                show(out, end - 0.05, "")?;
            } else {
                show(out, end - 0.05, &step.caption)?;
            }
        }
        out.push_str("</div></article>");
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let input = PathBuf::from(args.next().unwrap_or_else(|| "../texts.txt".into()));
    let lang = PathBuf::from(args.next().unwrap_or_else(|| "../../lang".into()));
    let source = std::fs::read_to_string(input)?;
    let read = |tag: &'static str, korean: bool| -> Result<Language, Box<dyn std::error::Error>> {
        let mut texts: BTreeMap<String, String> =
            serde_json::from_str(&std::fs::read_to_string(lang.join(format!("{tag}.json")))?)?;
        for line in source.lines() {
            let parts: Vec<_> = line.split('¦').map(str::trim).collect();
            if let [key, en, ko, _] = &parts[..] {
                texts.insert(
                    (*key).to_owned(),
                    (if korean { *ko } else { *en }).to_owned(),
                );
            }
        }
        Ok(Language {
            tag,
            words: if korean { Words::KO } else { Words::EN },
            texts,
        })
    };
    let ko = read("ko", true)?;
    let en = read("en", false)?;
    let mut out = String::from(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Firecrab</title>
<style>
*{box-sizing:border-box}body{background:#f5f4f0;color:#24231e;margin:20px;font:14px system-ui,sans-serif}
header,section{display:grid;grid-template-columns:1fr 1fr;gap:16px;min-width:1980px}h1,h2,h3,figure,pre{margin:0}
h1{font-size:22px}h2{font:600 13px monospace;color:#635e54;margin:21px 0 7px}
article{padding:14px;background:white;border-radius:12px;min-width:0}article:lang(ko){word-break:keep-all}h3{font-size:17px;margin:0 0 9px}
h3 small{font:12px monospace;color:#736f66;float:right}.strip{display:flex;gap:8px}
figure{flex:1;min-width:0;overflow-wrap:anywhere}figure:has(pre){flex:1.46}figure:has(.table){flex:1.55}
.scene,.form,pre,.table{min-height:178px;border-radius:6px;background:#f5f4f0;padding:9px;display:flex;align-items:center;justify-content:center}
.scene{gap:4px}.item{flex:1;min-width:0;text-align:center}.item b,.item small,strong,svg{display:block}
.item b{font-size:12px;margin-top:6px}.item small{color:#635e54;margin-top:4px}i{font:18px monospace;color:#938b7a}
strong,svg{font-size:26px;height:30px;width:30px;line-height:30px;margin:auto}.Gone,.Off{color:#706c64;filter:grayscale(1)}.Gone b{text-decoration:line-through}.New,.On{color:#155d49}.Busy{color:#995315}
.form{flex-direction:column;align-items:stretch;justify-content:center;gap:5px;font-size:12px}.field small{display:block;color:#625d54;font-size:11px}
.field{border-left:2px solid transparent;padding-left:4px}.active{border-color:#e25a23}span{display:inline-block;min-height:17px;padding:1px 4px;background:white;border-radius:4px;margin:1px 2px 1px 0}
span:empty{width:85%}.lit{background:#24231e;color:white}span svg{display:inline-block;vertical-align:middle;width:13px;height:13px;margin-right:3px}
.button{align-self:flex-end;padding:4px 8px;background:white;border-radius:5px}.Down{background:#24231e;color:#fff}
pre{display:block;white-space:pre-wrap;font:11px/1.4 ui-monospace,monospace;background:#24231e;color:#dbd6c8;tab-size:2;word-break:break-all}
pre b{color:white}.table{justify-content:flex-start;overflow:auto}table{font:11px/1.45 ui-monospace,monospace;border-collapse:collapse;table-layout:auto}
td{padding:3px;border-bottom:1px solid #ddd9d0;white-space:pre-wrap}tr:first-child{font-weight:600}time{font:11px monospace;color:#757066}
figcaption{font-size:13px;line-height:1.4;margin-top:8px;padding:0 2px}
</style><body>"#,
    );
    write!(
        out,
        "<header><h1 lang=ko>Firecrab · {}</h1><h1>Firecrab · {}</h1></header>",
        ko.texts["demo.title"], en.texts["demo.title"]
    )?;
    let mut seen = BTreeSet::new();
    for (system, pages) in [
        ("macos", include_str!("../tests/help/macos-next.txt")),
        ("windows", include_str!("../tests/help/windows.txt")),
        ("linux", include_str!("../tests/help/linux.txt")),
        ("macos", include_str!("../tests/help/macos-0.4.3.txt")),
    ] {
        let catalog = Catalog::from_pages(system, pages)?;
        for command in catalog.groups.iter().flat_map(|g| &g.commands) {
            let variant = format!("{system}:{}", command.path);
            let key = if en.texts.contains_key(&format!("demo.{variant}.after")) {
                variant
            } else {
                command.path.clone()
            };
            if !seen.insert(key.clone()) {
                continue;
            }
            write!(out, "<main><h2>{}</h2><section>", escape(&key))?;
            ko.strip(&mut out, system, command)?;
            en.strip(&mut out, system, command)?;
            out.push_str("</section></main>\n");
        }
    }
    println!("{out}</body></html>");
    Ok(())
}
