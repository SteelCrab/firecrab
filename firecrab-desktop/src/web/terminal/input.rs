//! What a page sends to a terminal, in its order. The server makes the bytes.
use super::super::{State, lock};
use crate::host::VmState;
use crate::terminals::{At, Button, Key, Kind, Mouse, Name, Press, Select, Size};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Instant;

/// A paste, in bytes of UTF-8.
pub(in crate::web) const PASTE: usize = 1024 * 1024;
const TEXT: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    vm: String,
    #[serde(default)]
    id: Option<Key>,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Event {
    /// A new shell, or one in a container, at the page's size.
    Open {
        #[serde(default)]
        container: Option<String>,
        rows: u16,
        cols: u16,
    },
    /// The same program again, after it ended.
    Again {},
    Close {},
    Key {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        char: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
        /// The system of the page, which can differ from the server's behind a tunnel.
        #[serde(default)]
        mac: Option<bool>,
    },
    Text {
        text: String,
    },
    Paste {
        text: String,
    },
    Wheel {
        lines: i32,
        row: u16,
        col: u16,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Pointer {
        button: String,
        down: bool,
        motion: bool,
        row: u16,
        col: u16,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Select {
        row: u16,
        col: u16,
        right: bool,
        how: Option<String>,
    },
    Unselect {},
    /// Back to the end of the history, where the text being composed is drawn.
    End {},
    Size {
        rows: u16,
        cols: u16,
    },
}

fn name(key: &str) -> Option<Name> {
    Some(match key {
        "Enter" => Name::Enter,
        "Tab" => Name::Tab,
        "Backspace" => Name::Backspace,
        "Escape" => Name::Escape,
        "ArrowUp" => Name::Up,
        "ArrowDown" => Name::Down,
        "ArrowLeft" => Name::Left,
        "ArrowRight" => Name::Right,
        "Home" => Name::Home,
        "End" => Name::End,
        "PageUp" => Name::PageUp,
        "PageDown" => Name::PageDown,
        "Insert" => Name::Insert,
        "Delete" => Name::Delete,
        _ => {
            let n: u8 = key.strip_prefix('F')?.parse().ok()?;
            (1..=12).contains(&n).then_some(Name::F(n))?
        }
    })
}

fn one(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

fn button(name: &str) -> Option<Button> {
    match name {
        "left" => Some(Button::Left),
        "middle" => Some(Button::Middle),
        "right" => Some(Button::Right),
        _ => None,
    }
}

fn how(name: Option<&str>) -> Option<Option<Select>> {
    match name {
        None => Some(None),
        Some("cells") => Some(Some(Select::Cells)),
        Some("words") => Some(Some(Select::Words)),
        Some("lines") => Some(Some(Select::Lines)),
        Some(_) => None,
    }
}

impl Event {
    fn valid(&self) -> bool {
        let place = |row: u16, col: u16| row < 1000 && col < 1000;
        match self {
            Self::Open {
                container,
                rows,
                cols,
            } => {
                (2..=500).contains(rows)
                    && (10..=1000).contains(cols)
                    && container
                        .as_deref()
                        .is_none_or(crate::guest::podbag::valid_name)
            }
            Self::Size { rows, cols } => (2..=500).contains(rows) && (10..=1000).contains(cols),
            Self::Key {
                name: key,
                char,
                text,
                ..
            } => {
                let named = key.as_deref().map(name);
                let typed = char.as_deref().map(one);
                matches!(
                    (named, typed),
                    (Some(Some(_)), None) | (None, Some(Some(_)))
                ) && text
                    .as_ref()
                    .is_none_or(|t| t.chars().count() <= 16 && !t.contains('\0'))
            }
            Self::Text { text } => text.chars().count() <= TEXT && !text.contains('\0'),
            Self::Paste { text } => text.len() <= PASTE,
            Self::Wheel {
                lines, row, col, ..
            } => (-1000..=1000).contains(lines) && place(*row, *col),
            Self::Pointer {
                button: b,
                row,
                col,
                ..
            } => button(b).is_some() && place(*row, *col),
            Self::Select {
                row, col, how: h, ..
            } => how(h.as_deref()).is_some() && place(*row, *col),
            Self::Again {} | Self::Close {} | Self::Unselect {} | Self::End {} => true,
        }
    }
}

pub(in crate::web) fn request(
    state: &Mutex<State>,
    tab: &str,
    body: &[u8],
    until: Instant,
) -> Result<Value, u16> {
    let Input { vm, id, events } = serde_json::from_slice(body).map_err(|_| 400_u16)?;
    if tab.is_empty() || events.is_empty() || events.len() > 64 || !events.iter().all(Event::valid)
    {
        return Err(400);
    }
    let mut locked = lock(state);
    let state = &mut *locked;
    if Instant::now() >= until {
        return Err(503);
    }
    if vm == super::COMMAND {
        if events.iter().any(|event| {
            matches!(
                event,
                Event::Open { .. } | Event::Again {} | Event::Close {}
            )
        }) {
            return Err(409);
        }
    } else if !state.session.terminals.ready() || state.session.vm(&vm).is_none() {
        return Err(409);
    }
    let answer = apply(state, &vm, id, events, tab);
    // The page's own changes (a selection, the history, a size) wake no terminal: its
    // painter looks again here.
    state.terms.painter.bell().ring();
    answer
}

fn apply(
    state: &mut State,
    vm: &str,
    id: Option<Key>,
    events: Vec<Event>,
    tab: &str,
) -> Result<Value, u16> {
    let vm = vm.to_owned();
    let mut answer = json!({});
    let mut key = id;
    for event in events {
        if let Event::Open {
            container,
            rows,
            cols,
        } = event
        {
            if state
                .session
                .vm(&vm)
                .is_none_or(|v| v.state != VmState::Running)
            {
                return Err(409);
            }
            state.terms.last.insert(vm.clone(), Size { rows, cols });
            let kind = container.map_or(Kind::Shell, Kind::Container);
            let opened = state.open_terminal(&vm, kind)?;
            answer["id"] = opened.into();
            key = Some(opened);
            continue;
        }
        let Some(id) = key else {
            return Err(400);
        };
        let Some(row) = state.terminal_row(&vm, id) else {
            return Err(409);
        };
        let terminals = &mut state.session.terminals;
        match event {
            Event::Open { .. } => (),
            Event::Close {} => {
                terminals.close(id);
                if state.terms.sign_in.as_ref().is_some_and(|s| s.2 == id) {
                    state.terms.sign_in = None;
                    if let Some(desk) = &mut state.session.ai {
                        desk.refresh_agents(&vm);
                    }
                }
            }
            Event::Again {} => {
                let kind = row.kind.clone();
                terminals.close(id);
                let opened = match kind {
                    crate::terminals::Kind::SignIn(provider) => {
                        state.terminal_sign_in(&vm, provider);
                        state.terms.opened.take().and_then(|(_, key)| key)
                    }
                    kind => state.open_terminal(&vm, kind).ok(),
                };
                answer["id"] = json!(opened);
                key = opened;
            }
            Event::Key {
                name: n,
                char,
                text,
                shift,
                ctrl,
                alt,
                meta,
                mac,
            } => {
                let name = match (n.as_deref().and_then(name), char.as_deref().and_then(one)) {
                    (Some(named), _) => named,
                    (None, Some(c)) => Name::Char(c),
                    (None, None) => return Err(400),
                };
                let press = Press {
                    name,
                    text,
                    shift,
                    ctrl,
                    alt,
                    command: meta,
                    mac: mac.unwrap_or(cfg!(target_os = "macos")),
                };
                terminals.press(id, &press);
                state.terminal_typed(id, tab);
            }
            Event::Text { text } => {
                terminals.text(id, &text);
                state.terminal_typed(id, tab);
            }
            Event::Paste { text } => {
                terminals.paste(id, &text);
                state.terminal_typed(id, tab);
            }
            Event::Wheel {
                lines,
                row,
                col,
                shift,
                alt,
                ctrl,
            } => {
                let mouse = Mouse {
                    button: Button::WheelUp,
                    down: true,
                    motion: false,
                    shift,
                    alt,
                    ctrl,
                };
                let at = At {
                    row,
                    col,
                    right: false,
                };
                terminals.wheel(id, lines, at, mouse);
            }
            Event::Pointer {
                button: b,
                down,
                motion,
                row,
                col,
                shift,
                alt,
                ctrl,
            } => {
                let mouse = Mouse {
                    button: button(&b).ok_or(400_u16)?,
                    down,
                    motion,
                    shift,
                    alt,
                    ctrl,
                };
                let at = At {
                    row,
                    col,
                    right: false,
                };
                terminals.pointer(id, at, mouse);
            }
            Event::Select {
                row,
                col,
                right,
                how: h,
            } => {
                let how = how(h.as_deref()).ok_or(400_u16)?;
                terminals.select(id, At { row, col, right }, how);
            }
            Event::Unselect {} => terminals.unselect(id),
            Event::End {} => terminals.show_end(id),
            Event::Size { rows, cols } => {
                state.terminal_size(&vm, id, tab, Size { rows, cols });
            }
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(event: Value) -> Option<bool> {
        let input: Input =
            serde_json::from_value(json!({"vm":"1","id":1,"events":[event]})).ok()?;
        Some(input.events.iter().all(Event::valid))
    }

    #[test]
    fn every_field_is_known_and_every_value_has_its_limits() {
        for good in [
            json!({"type":"key","name":"Enter"}),
            json!({"type":"key","name":"F12","shift":true}),
            json!({"type":"key","char":"c","ctrl":true}),
            json!({"type":"key","char":"å","text":"å","alt":true}),
            json!({"type":"text","text":"안녕"}),
            json!({"type":"paste","text":"x".repeat(PASTE)}),
            json!({"type":"size","rows":2,"cols":10}),
            json!({"type":"size","rows":500,"cols":1000}),
            json!({"type":"select","row":1,"col":2,"right":true,"how":"words"}),
            json!({"type":"select","row":1,"col":2,"right":false,"how":null}),
            json!({"type":"pointer","button":"left","down":true,"motion":false,"row":0,"col":0}),
            json!({"type":"wheel","lines":-3,"row":0,"col":0}),
            json!({"type":"open","rows":24,"cols":80,"container":"web"}),
        ] {
            assert_eq!(parse(good.clone()), Some(true), "{good}");
        }
        for bad in [
            json!({"type":"key","name":"Enter","extra":1}),
            json!({"type":"key","name":"F13"}),
            json!({"type":"key","name":"Meta"}),
            json!({"type":"key","char":"ab"}),
            json!({"type":"key","char":"a","name":"Enter"}),
            json!({"type":"key"}),
            json!({"type":"text","text":"x".repeat(TEXT + 1)}),
            json!({"type":"paste","text":"x".repeat(PASTE + 1)}),
            json!({"type":"size","rows":1,"cols":80}),
            json!({"type":"size","rows":501,"cols":80}),
            json!({"type":"size","rows":24,"cols":9}),
            json!({"type":"size","rows":24,"cols":1001}),
            json!({"type":"select","row":1,"col":2,"right":true,"how":"all"}),
            json!({"type":"pointer","button":"back","down":true,"motion":false,"row":0,"col":0}),
            json!({"type":"wheel","lines":5000,"row":0,"col":0}),
            json!({"type":"open","rows":24,"cols":80,"container":"../x"}),
            json!({"type":"run","command":"ls"}),
        ] {
            assert_ne!(parse(bad.clone()), Some(true), "{bad}");
        }
    }
}
