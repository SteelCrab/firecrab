use super::{Event, Said, Tail, model::private_debug, talk::MAX_TEXT};
use serde_json::Value;

#[derive(Default)]
pub struct Out {
    pub send: Vec<Value>,
    pub events: Vec<Event>,
}
private_debug!(Out);
impl Out {
    pub(super) fn send(line: Value) -> Self {
        Self {
            send: vec![line],
            events: vec![],
        }
    }
    pub(super) fn event(event: Event) -> Self {
        Self {
            send: vec![],
            events: vec![event],
        }
    }
}
pub(super) fn text(value: &Value) -> String {
    let s = value.as_str().unwrap_or_default();
    s[..s.floor_char_boundary(MAX_TEXT)].to_owned()
}
pub(super) fn string(value: &Value) -> Option<String> {
    value.as_str().map(|_| text(value))
}
pub(super) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn message(id: String, value: &Value, thought: bool, replace: bool) -> Event {
    let raw = value.as_str().unwrap_or_default();
    let add = text(value);
    if replace || add.len() < raw.len() {
        let cut = raw.len() - add.len();
        return Event::Message {
            said: Said { id, text: add, cut },
            thought,
            replace,
        };
    }
    if thought {
        Event::Thought { id, add }
    } else {
        Event::Text { id, add }
    }
}

pub(super) fn output(id: String, tail: Tail) -> Event {
    if tail.cut == 0 {
        Event::StepOutput { id, add: tail.text }
    } else {
        Event::StepTail { id, tail }
    }
}

pub(super) fn command_line(value: &Value, fallback: &str) -> String {
    let raw = value.as_str().unwrap_or(fallback);
    raw[..raw.ceil_char_boundary(super::MAX_COMMAND + 1)].to_owned()
}
