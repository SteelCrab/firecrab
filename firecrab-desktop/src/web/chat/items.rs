//! The transcript is paged independently of the state shared by all tabs.
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::{Instant, UNIX_EPOCH};

use super::super::{State, lock};
use crate::ai::prose::{Block, Prose, Span};
use crate::ai::{Ask, ChatId, Item, Step, What, view};
use crate::words::Words;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    vm: String,
    chat: ChatId,
    before: Option<usize>,
}

pub(super) fn page(state: &Mutex<State>, read: Read, until: Instant) -> Result<Value, u16> {
    let s = lock(state);
    if Instant::now() >= until {
        return Err(503);
    }
    let desk = s.session.ai.as_ref().ok_or(409_u16)?;
    let vm = s.session.vm(&read.vm).ok_or(409_u16)?;
    if !desk.chats(&vm.id).iter().any(|head| head.chat == read.chat) {
        return Err(409);
    }
    let shown = desk.shown(&read.chat).ok_or(409_u16)?;
    let count = shown.items.len();
    let (start, items) = slice(&shown.items, read.before);
    let name = vm.name.clone();
    let words = s.session.words;
    let revision = desk.revision(read.chat.clone());
    let replies = s.chat.replies.clone();
    drop(s);
    let mut cache = lock(&replies);
    let rows: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(index, i)| {
            let mut value = item(i, &name, words, &mut cache, &read.chat, start + index);
            value["index"] = (start + index).into();
            value
        })
        .collect();
    Ok(json!({"start":start,"count": count,"revision":revision,"items":rows}))
}

fn slice(items: &[Item], before: Option<usize>) -> (usize, Vec<Item>) {
    let end = before.unwrap_or(items.len()).min(items.len());
    let start = end.saturating_sub(64);
    (start, items[start..end].to_vec())
}

fn multiline(value: &str) -> String {
    value
        .split('\n')
        .map(view::detail)
        .collect::<Vec<_>>()
        .join("\n")
}

fn spans(parts: &[Span]) -> Vec<Value> {
    parts
        .iter()
        .map(|s| {
            json!({"text":s.text,"bold":s.bold,"italic":s.italic,
        "code":s.code,"gone":s.gone,"link":s.link})
        })
        .collect()
}

fn blocks(content: &[Block]) -> Vec<Value> {
    content.iter().map(|block| match block {
        Block::Text(text) => json!({"type":"Text","spans":spans(text)}),
        Block::Title(level,text) => json!({"type":"Title","level":level,"spans":spans(text)}),
        Block::List{first,items} => json!({"type":"List","first":first,
            "items":items.iter().map(|i|blocks(i)).collect::<Vec<_>>()}),
        Block::Code{lang,text,open} => json!({"type":"Code","lang":lang,"text":text,"open":open}),
        Block::Quote(body) => json!({"type":"Quote","blocks":blocks(body)}),
        Block::Table{head,rows} => json!({"type":"Table","head":head.iter().map(|h|spans(h)).collect::<Vec<_>>(),
            "rows":rows.iter().map(|r|r.iter().map(|cell|spans(cell)).collect::<Vec<_>>()).collect::<Vec<_>>()}),
        Block::Line => json!({"type":"Line"}),
    }).collect()
}

fn file(f: &view::File) -> Value {
    let lines: Vec<_> = f
        .lines
        .iter()
        .map(|l| {
            json!({"kind":format!("{:?}",l.kind),
        "old":l.old,"new":l.new,"text":l.text})
        })
        .collect();
    json!({"name":f.name,"folder":f.folder,"kind":f.kind,"plus":f.plus,"minus":f.minus,"lines":lines,"cut":f.cut})
}

pub(super) fn card(ask: &Ask, vm: &str, w: Words) -> Value {
    let card = view::card(ask, vm, w);
    let body = match card.body {
        view::Body::None => json!({"type":"None"}),
        view::Body::Command { line, folder } => {
            json!({"type":"Command","line":line,"folder":folder})
        }
        view::Body::Grant(lines) => json!({"type":"Grant","lines":lines}),
        view::Body::Files(files) => {
            json!({"type":"Files","files":files.iter().map(file).collect::<Vec<_>>()})
        }
        view::Body::Address(address) => json!({"type":"Address","address":address}),
        view::Body::Choices(queries) => json!({"type":"Choices","queries":queries}),
    };
    json!({"id":ask.id,"title":card.title,"body":body,"detail":card.detail,"risk":card.risk,
        "why":card.why,"always":card.always,"buttons":card.buttons,"answer":card.answer})
}

pub(super) fn target(what: &What) -> Value {
    match what {
        What::Container { name, act, kind } => {
            json!({"type":"Container","kind":kind,"name":view::detail(name),"act":view::detail(act)})
        }
        What::App { id } => json!({"type":"App","name":view::detail(id)}),
        What::Screen(_) => json!({"type":"Screen"}),
        What::Files(_) => json!({"type":"File"}),
        What::Command { .. } => json!({"type":"Command"}),
        _ => Value::Null,
    }
}

pub(super) fn step(s: &Step, w: Words, full: bool) -> Value {
    let line = view::line(s, w);
    let mut value = json!({"type":"Step","id":s.id,"at":s.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "state":s.state,"active":s.state.active(),"screen":matches!(s.what, What::Screen(_)),"icon":format!("{:?}",line.icon),"label":line.label,
        "plus":line.plus,"minus":line.minus,"tone":format!("{:?}",line.tone),"took":line.took,"code":s.code});
    if full {
        let row = view::step_row(s, &line, w);
        value["row"] = json!({"title":row.title,"detail":row.detail,"tooltip":row.tooltip,"status":row.status,"command":row.command});
        value["mono"] = line.mono.into();
        value["output"] = multiline(&s.output.text).into();
        value["cut"] = s.output.cut.into();
        value["files"] = json!([]);
        match &s.what {
            What::Command { folder, line } => {
                value["folder"] = view::detail(folder).into();
                value["copy"] = if s.output.text.is_empty() {
                    line.clone()
                } else {
                    format!("{line}\n{}", s.output.text)
                }
                .into();
            }
            What::Files(changes) => {
                value["files"] =
                    Value::Array(changes.iter().map(|c| file(&view::file(c))).collect())
            }
            What::Screen(act) => value["window"] = json!(act.window()),
            What::Container { .. } => value["container"] = target(&s.what),
            _ => {}
        }
    }
    value
}

#[derive(Default)]
pub(super) struct Replies(std::collections::VecDeque<Reply>);

struct Reply {
    chat: ChatId,
    index: usize,
    prose: Prose,
    body: Vec<Value>,
}

impl Replies {
    fn blocks(&mut self, chat: &ChatId, index: usize, text: &str) -> Vec<Value> {
        let mut reply = self
            .0
            .iter()
            .position(|r| r.chat == *chat && r.index == index)
            .and_then(|at| self.0.remove(at))
            .unwrap_or_else(|| Reply {
                chat: chat.clone(),
                index,
                prose: Prose::default(),
                body: vec![],
            });
        let changed = reply.prose.set(text);
        reply.body.truncate(changed);
        reply.body.extend(blocks(&reply.prose.blocks()[changed..]));
        let result = reply.body.clone();
        self.0.push_front(reply);
        self.0.truncate(64);
        result
    }
}

fn item(i: &Item, vm: &str, w: Words, cache: &mut Replies, chat: &ChatId, index: usize) -> Value {
    match i {
        Item::Agent(s) | Item::Thought(s) => {
            let body = cache.blocks(chat, index, &s.text);
            let kind = if matches!(i, Item::Agent(_)) {
                "Agent"
            } else {
                "Thought"
            };
            json!({"type":kind,"id":s.id,"blocks":body,"cut":s.cut})
        }
        Item::Person(s) => json!({"type":"Person","id":s.id,"text":multiline(&s.text),"cut":s.cut}),
        Item::Step(s) => step(s, w, true),
        Item::Note(n) => json!({"type":"Note","text":n.words(w)}),
        Item::Plan(steps) => json!({"type":"Plan","lines":steps}),
        Item::Ask(a) => json!({"type":"Ask","id":a.id,"card":card(a,vm,w)}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{AskState, Choice, Reach, Said};

    #[test]
    fn the_step_and_its_row_share_the_localized_duration() {
        let mut command = Step::new(
            "run",
            What::Command {
                line: "ls".into(),
                folder: "/".into(),
            },
        );
        command.state = crate::ai::StepState::Done;
        command.took = Some(std::time::Duration::from_secs(2));
        for (words, expected) in [(Words::EN, "2 s"), (Words::KO, "2초")] {
            let value = step(&command, words, true);
            assert_eq!(value["took"], expected);
            assert_eq!(value["row"]["status"], expected);
        }
    }

    #[test]
    fn a_screen_step_links_to_the_window_it_showed_without_sending_typed_text() {
        use crate::ai::screen::tool;
        let shown = Step::new("show", tool("windows", &json!({"show":17}), &Value::Null));
        assert_eq!(step(&shown, Words::EN, true)["window"]["id"], 17);
        let typed = Step::new(
            "type",
            tool(
                "type",
                &json!({"text":"private"}),
                &json!({"title":"Notes"}),
            ),
        );
        let row = step(&typed, Words::EN, true);
        assert_eq!(row["window"]["title"], "Notes");
        assert!(!row.to_string().contains("private"));
    }

    #[test]
    fn a_volume_does_not_mark_a_container_with_the_same_name() {
        let target = target(&What::Container {
            kind: crate::ai::ContainerKind::Volume,
            name: "db".into(),
            act: "inspect".into(),
        });
        assert_eq!(target["kind"], "Volume");
    }

    #[test]
    fn a_long_transcript_opens_at_the_end_without_losing_large_messages() {
        let mut history = vec![Item::Person(Said::default()); 5000];
        let large = "A".repeat(200 * 1024);
        history[4935] = Item::Person(Said {
            text: large.clone(),
            ..Default::default()
        });
        let (start, recent) = slice(&history, None);
        assert_eq!((start, recent.len()), (4936, 64));
        let (start, previous) = slice(&history, Some(start));
        assert_eq!(start, 4872);
        let value = item(
            previous.last().unwrap(),
            "dev",
            Words::EN,
            &mut Replies::default(),
            &ChatId::new().unwrap(),
            0,
        );
        assert!(value["text"] == large);
        assert!(slice(&history, Some(0)).1.is_empty());
    }

    #[test]
    fn commands_keep_the_last_line_after_two_hundred_spaces_and_controls_are_visible() {
        let line = format!("<script>{}\nsecond", " ".repeat(200));
        let ask = Ask {
            id: "first".into(),
            state: AskState::Open,
            reach: Reach::Command,
            always: vec![],
            choices: vec![Choice::Once, Choice::No],
            what: What::Command {
                line: line.clone(),
                folder: "/root".into(),
            },
        };
        for w in [Words::EN, Words::KO] {
            assert!(card(&ask, "dev", w)["body"]["line"] == line);
            assert_eq!(multiline("a\x1b\nb\u{202e}c"), "a�\nb�c");
        }
    }
}
