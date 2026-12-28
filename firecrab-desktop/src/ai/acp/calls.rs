//! Partial ACP calls live only for the current prompt.
use super::*;
use std::collections::VecDeque;

const LIMIT: usize = 256;
const FIELDS: [&str; 6] = ["kind", "rawInput", "_meta", "name", "locations", "content"];

#[derive(Default)]
pub(super) struct Calls(VecDeque<(String, Call)>);

#[derive(Default)]
struct Call {
    fields: Value,
    omitted: Vec<&'static str>,
}

fn id(call: &Value) -> Option<&str> {
    call["toolCallId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= talk::MAX_TEXT)
}

// Count nested values too. A large array of empty strings must also be bounded.
fn size(value: &Value) -> usize {
    size_of::<Value>()
        + match value {
            Value::String(s) => s.len(),
            Value::Array(a) => a.iter().map(size).sum(),
            Value::Object(m) => m.iter().map(|(k, v)| k.len() + size(v)).sum(),
            _ => 0,
        }
}

fn has_diff(content: &Value) -> bool {
    list(content).iter().any(|entry| entry["type"] == "diff")
}

impl Call {
    fn update(&mut self, change: &Value, screen: bool) -> Vec<Event> {
        let mut redraw = change["sessionUpdate"] == "tool_call" || change.get("title").is_some();
        for field in FIELDS {
            let Some(value) = change.get(field) else {
                continue;
            };
            redraw |= field != "content" || has_diff(value) || has_diff(&self.fields[field]);
            let limit = if field == "rawInput" {
                MAX_COMMAND + talk::MAX_TEXT
            } else {
                talk::MAX_TEXT
            };
            self.omitted.retain(|&key| key != field);
            let too_long = field == "rawInput"
                && value["command"]
                    .as_str()
                    .is_some_and(|s| s.len() > MAX_COMMAND);
            self.fields[field] = if !too_long && size(value) <= limit {
                value.clone()
            } else {
                // Dropping a server or arguments must not turn a call into a screen read.
                self.omitted.push(field);
                if field == "rawInput" && value.get("command").is_some() {
                    json!({"command":null})
                } else {
                    Value::Null
                }
            };
        }
        if let Some(title) = change.get("title") {
            self.fields["title"] = Value::String(text(title));
        }
        let what = redraw.then(|| tools::what(&self.fields, screen && self.omitted.is_empty()));
        tools::step(change, what)
    }
}

impl Calls {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn step(&mut self, update: &Value, screen: bool) -> Vec<Event> {
        let Some(id) = id(update) else {
            return Call::default().update(update, screen);
        };
        let index = self.0.iter().position(|(key, _)| key == id);
        if matches!(
            update["status"].as_str(),
            Some("completed" | "failed" | "cancelled")
        ) {
            let mut call = index
                .and_then(|i| self.0.remove(i))
                .map(|(_, call)| call)
                .unwrap_or_default();
            return call.update(update, screen);
        }
        let index = index.unwrap_or_else(|| {
            if self.0.len() == LIMIT {
                self.0.pop_front();
            }
            self.0.push_back((id.to_owned(), Call::default()));
            self.0.len() - 1
        });
        self.0[index].1.update(update, screen)
    }

    pub(super) fn permission(
        &self,
        request: &Value,
        provider: Provider,
        screen: bool,
    ) -> (What, bool, Vec<Reach>) {
        let saved = id(request)
            .and_then(|id| self.0.iter().find(|(key, _)| key == id))
            .map(|(_, call)| call);
        let mut merged;
        let call = if let Some(saved) = saved {
            merged = request.clone();
            for field in FIELDS {
                if request.get(field).is_none()
                    && let Some(value) = saved.fields.get(field)
                {
                    merged[field] = value.clone();
                }
            }
            &merged
        } else {
            request
        };

        let previous = saved.and_then(|s| s.fields["kind"].as_str());
        let kind = call["kind"].as_str();
        let current_command = tools::is_command(call);
        let bash = if provider.first() == Provider::Kimi {
            kimi_bash(request, saved)
        } else {
            None
        };
        let command = previous == Some("execute") || current_command || bash.is_some();
        let omitted = saved.is_some_and(|s| s.omitted.iter().any(|key| request.get(key).is_none()));
        let what = if let Some(bash) = bash {
            bash
        } else if command
            && (!current_command
                || (request.get("rawInput").is_none()
                    && !shown(provider, request, &call["rawInput"]["command"])))
        {
            tools::unreadable(call)
        } else {
            tools::what(call, screen && !omitted && kind_row(previous).is_none())
        };
        let mut extra = Vec::new();
        for row in [kind, previous].into_iter().filter_map(kind_row) {
            if (command || row != what.reach()) && !extra.contains(&row) {
                extra.push(row);
            }
        }
        (what, command, extra)
    }
}

fn kind_row(kind: Option<&str>) -> Option<Reach> {
    match kind {
        Some("read" | "search" | "edit" | "delete" | "move") => Some(Reach::File),
        Some("fetch") => Some(Reach::Internet),
        _ => None,
    }
}

fn shown(provider: Provider, request: &Value, command: &Value) -> bool {
    let Some(line) = command.as_str().filter(|s| s.len() <= MAX_COMMAND) else {
        return false;
    };
    match provider.first() {
        Provider::Cursor => request["title"] == format!("`{}`", line.replace('`', "\\`")),
        // A lone block can confirm an earlier structured input.
        Provider::Kimi => match list(&request["content"]) {
            [block] => kimi_text(block) == Some(line),
            content => kimi_command(content).is_some_and(|(shown, ..)| shown == line),
        },
        _ => false,
    }
}

fn kimi_text(block: &Value) -> Option<&str> {
    if block["type"] == "content" && block["content"]["type"] == "text" {
        block["content"]["text"].as_str()
    } else {
        None
    }
}

fn kimi_command(content: &[Value]) -> Option<(&str, &str, &str)> {
    let (first, folder, prompt) = match content {
        [first, prompt] => (first, "", prompt),
        [first, cwd, prompt] => (
            first,
            kimi_text(cwd)?.strip_prefix("Working directory\n")?,
            prompt,
        ),
        _ => return None,
    };
    let prompt = kimi_text(prompt)?;
    let action = prompt.strip_prefix("Requesting approval to ").or_else(|| {
        prompt
            .split_once("\n\nRequesting approval to ")
            .map(|(_, action)| action)
    })?;
    if action.trim().is_empty() {
        return None;
    }
    Some((kimi_text(first)?, folder, action))
}

// Kimi abbreviates the description at 50 JavaScript string units. A
// contradictory preview can veto the first block, never replace it.
fn changed_preview(action: &str, line: &str) -> bool {
    let Some(preview) = action
        .strip_prefix("Running: ")
        .or_else(|| action.strip_prefix("Starting background: "))
    else {
        return false;
    };
    preview != line
        && !preview.strip_suffix('…').is_some_and(|prefix| {
            line.len() > prefix.len()
                && line.starts_with(prefix)
                && prefix.encode_utf16().count() == 50
        })
}

// Kimi 2.11.1 puts Bash's full display.command first, before a possibly
// shortened description. Server tools always have a qualified mcp__ name.
fn kimi_bash(request: &Value, saved: Option<&Call>) -> Option<What> {
    if request["title"] != "Bash"
        || request.get("kind").is_some()
        || request.get("rawInput").is_some()
    {
        return None;
    }
    id(request)?;
    let (line, folder, action) = kimi_command(list(&request["content"]))?;
    let conflicts = |fields: &Value| {
        fields.get("kind").is_some_and(|kind| kind != "execute")
            || fields
                .get("rawInput")
                .is_some_and(|raw| raw["command"] != line)
            || fields.get("name").is_some_and(|name| name != "Bash")
            || fields["_meta"].get("mcp").is_some()
            || fields["_meta"]
                .get("toolName")
                .is_some_and(|name| name != "Bash")
            || has_diff(&fields["content"])
    };
    if line.len() > MAX_COMMAND
        || line.trim().is_empty()
        || line.trim_end().ends_with('…')
        || line.trim_end().ends_with("...")
        || changed_preview(action, line)
        || conflicts(request)
        || saved.is_some_and(|call| !call.omitted.is_empty() || conflicts(&call.fields))
    {
        return Some(tools::unreadable(request));
    }
    Some(What::Command {
        line: line.to_owned(),
        folder: folder[..folder.floor_char_boundary(talk::MAX_TEXT)].to_owned(),
    })
}
