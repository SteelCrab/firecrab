use super::*;

fn screen_name(call: &Value) -> Option<&str> {
    let mcp = &call["_meta"]["mcp"];
    let name = call["_meta"]["toolName"]
        .as_str()
        .or_else(|| call["name"].as_str());
    let (name, explicit) = match mcp.get("server") {
        Some(server) if server == "screen" => (mcp["tool"].as_str().or(name)?, true),
        Some(_) => return None,
        None => (name?, false),
    };
    let tool = name
        .strip_prefix("screen_")
        .or_else(|| name.strip_prefix("mcp__screen__"))
        .or(explicit.then_some(name))?;
    matches!(
        tool,
        "look" | "click" | "drag" | "type" | "key" | "scroll" | "open" | "windows" | "wait"
    )
    .then_some(tool)
}

pub(super) fn is_command(call: &Value) -> bool {
    call["kind"] == "execute" || call["rawInput"].get("command").is_some()
}

fn command_line(value: &Value) -> Option<String> {
    if let Some(line) = value.as_str() {
        return (!line.trim().is_empty()).then(|| driver::command_line(value, ""));
    }
    let args = value.as_array()?;
    if args.first()?.as_str()?.trim().is_empty() {
        return None;
    }
    let mut line = String::new();
    for arg in args {
        let word = arg.as_str()?;
        // Keep one byte past the limit so a partial command never gets approved.
        if line.len() > MAX_COMMAND {
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        let word = &word[..word.ceil_char_boundary(MAX_COMMAND + 1 - line.len())];
        if !word.is_empty()
            && word
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(&c))
        {
            line.push_str(word);
        } else {
            line.push_str(&wire::quote(word));
        }
    }
    line.truncate(line.ceil_char_boundary(MAX_COMMAND + 1));
    Some(line)
}

pub(super) fn unreadable(call: &Value) -> What {
    let title = text(&call["title"]);
    if title.trim().is_empty() {
        What::Tool {
            server: String::new(),
            name: String::new(),
        }
    } else {
        What::CommandTitle {
            title,
            folder: text(&call["rawInput"]["cwd"]),
        }
    }
}

pub(super) fn what(call: &Value, screen_registered: bool) -> What {
    let kind = call["kind"].as_str();
    let raw = &call["rawInput"];
    if is_command(call) {
        return match command_line(&raw["command"]) {
            Some(line) => What::Command {
                line,
                folder: text(&raw["cwd"]),
            },
            None => unreadable(call),
        };
    }
    let title = text(&call["title"]);
    match kind {
        Some("read" | "search") => return What::Search(string(&raw["path"]).unwrap_or(title)),
        Some("fetch") => return What::Fetch(string(&raw["url"]).unwrap_or(title)),
        _ => {}
    }
    let changes = list(&call["content"])
        .iter()
        .filter(|v| v["type"] == "diff")
        .map(diff)
        .collect::<Vec<_>>();
    if !changes.is_empty() {
        return What::Files(changes);
    }
    if screen_registered
        && (call["kind"].is_null() || matches!(kind, Some("other" | "think")))
        && let Some(tool) = screen_name(call)
    {
        return screen::tool(tool, raw, &call["_meta"]);
    }
    match kind {
        Some("edit" | "delete" | "move") => What::Files(vec![Change {
            path: string(&raw["filePath"])
                .or_else(|| string(&raw["path"]))
                .or_else(|| string(&call["locations"][0]["path"]))
                .unwrap_or(title),
            kind: if call["kind"] == "delete" {
                Kind::Removed
            } else {
                Kind::Changed
            },
            plus: 0,
            minus: 0,
            diff: Tail::default(),
        }]),
        _ => What::Tool {
            server: String::new(),
            name: title,
        },
    }
}
fn diff(value: &Value) -> Change {
    let old = text(&value["oldText"]);
    let new = text(&value["newText"]);
    let mut diff = Tail::default();
    for (sign, body) in [("-", old.as_str()), ("+", new.as_str())] {
        for line in body.lines() {
            diff.push(sign);
            diff.push(line);
            diff.push("\n");
        }
    }
    Change {
        path: text(&value["path"]),
        kind: if value["oldText"].is_null() {
            Kind::Added
        } else {
            Kind::Changed
        },
        plus: new.lines().count(),
        minus: old.lines().count(),
        diff,
    }
}
pub(super) fn step(update: &Value, what: Option<What>) -> Vec<Event> {
    let id = text(&update["toolCallId"]);
    let mut events = vec![];
    if let Some(what) = what {
        events.push(Event::Step(Step::new(id.clone(), what)));
    }
    for content in list(&update["content"]) {
        if content["type"] == "content" && content["content"]["type"] == "text" {
            events.push(Event::StepOutput {
                id: id.clone(),
                add: text(&content["content"]["text"]),
            });
        }
    }
    let state = match update["status"].as_str() {
        Some("completed") => StepState::Done,
        Some("failed") => StepState::Failed,
        Some("cancelled") => StepState::Unknown,
        _ => return events,
    };
    events.push(Event::StepEnd {
        id,
        state,
        code: None,
        took: None,
    });
    events
}
pub(super) fn questions(params: &Value) -> What {
    let input = params.get("args").unwrap_or(params);
    let questions = list(&input["questions"])
        .iter()
        .enumerate()
        .map(|(i, q)| Query {
            id: string(&q["id"]).unwrap_or_else(|| i.to_string()),
            head: text(&q["header"]),
            text: string(&q["prompt"]).unwrap_or_else(|| text(&q["question"])),
            many: q["allow_multiple"] == true || q["multiSelect"] == true,
            free: q["allow_other"] == true,
            options: list(&q["options"])
                .iter()
                .filter_map(|o| {
                    let label = string(&o["label"]).or_else(|| string(o))?;
                    Some((string(&o["id"]).unwrap_or_else(|| label.clone()), label))
                })
                .collect(),
            secret: false,
        })
        .collect();
    What::Question(questions)
}
