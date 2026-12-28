use super::driver::{list, message, output, string, text};
use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const DENY: &str = "The person said no. Do not try another way to the same end; ask or stop.";
pub fn uuid() -> std::io::Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| std::io::ErrorKind::Other)?;
    b[6] = b[6] & 15 | 64;
    b[8] = b[8] & 63 | 128;
    let s = format!("{:032x}", u128::from_be_bytes(b));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}
pub fn program(session: &str, resume: bool, model: Option<&str>, effort: Option<&str>) -> String {
    let mut line = String::from(
        "if [ -f /etc/alpine-release ]; then export USE_BUILTIN_RIPGREP=0; fi; exec env CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=true claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio --replay-user-messages --permission-mode default --strict-mcp-config",
    );
    for (flag, value) in [
        ("--model", model),
        ("--effort", effort),
        (
            if resume { "--resume" } else { "--session-id" },
            Some(session),
        ),
    ] {
        if let Some(s) = value {
            line.push_str(&format!(" {flag} {}", wire::quote(s)));
        }
    }
    format!("sh -c {}", wire::quote(&line))
}
pub fn initialize() -> Value {
    json!({"type":"control_request","request_id":"init","request":{"subtype":"initialize","hooks":{"PreToolUse":[{"hookCallbackIds":["check"],"onFailure":"block"}]}}})
}
pub(super) fn model_name(resolved: &str, display: &str) -> String {
    let Some((_, id)) = resolved.rsplit_once("claude-") else {
        return display.into();
    };
    let id = id.split(['[', ':']).next().unwrap_or_default();
    let mut parts = id.split('-').collect::<Vec<_>>();
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if parts.last().is_some_and(|p| p.len() == 8 && number(p)) {
        parts.pop();
    }
    if parts.len() < 2 {
        return display.into();
    }
    let index = if number(parts[0]) { parts.len() - 1 } else { 0 };
    let mut family = parts.remove(index).to_owned();
    if family.is_empty()
        || !family.bytes().all(|b| b.is_ascii_alphabetic())
        || !parts.iter().all(|p| p.len() < 8 && number(p))
    {
        return display.into();
    }
    family[..1].make_ascii_uppercase();
    let version = parts.join(".");
    if display != resolved && display.contains(&version) {
        return display.into();
    }
    let suffix = display.strip_prefix(&family).unwrap_or_default();
    format!("{family} {version}{suffix}")
}

pub fn models(result: &Value) -> Models {
    let rows = list(&result["models"]);
    let default = rows
        .iter()
        .find(|v| v["value"] == "default")
        .and_then(|v| v["resolvedModel"].as_str())
        .filter(|s| !s.is_empty());
    let standard = |v: &Value| default.is_some_and(|s| v["resolvedModel"] == s);
    let duplicate = rows
        .iter()
        .any(|v| v["value"].is_string() && v["value"] != "default" && standard(v));
    rows.iter()
        .filter(|v| !duplicate || v["value"] != "default")
        .filter_map(|v| {
            Some(Model {
                id: string(&v["value"])?,
                name: model_name(&text(&v["resolvedModel"]), &text(&v["displayName"])),
                standard: standard(v),
                efforts: list(&v["supportedEffortLevels"])
                    .iter()
                    .filter_map(string)
                    .collect(),
            })
        })
        .collect()
}
fn response(id: &str, result: Value) -> Value {
    json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":result}})
}
pub struct Claude {
    session: String,
    rights: Rights,
    requests: HashMap<String, Value>,
    seen: HashSet<String>,
    message: String,
    index: u64,
    inputs: HashMap<String, Value>,
    screens: HashMap<String, (String, Value)>,
    ready: bool,
    queued: Option<Order>,
    stopping: bool,
    ended: bool,
    pub unknown: usize,
    pub models: Models,
    pub version: Option<String>,
    pub mode: Option<String>,
}
impl Claude {
    pub fn new(session: String, rights: Rights) -> Self {
        Self {
            session,
            rights,
            requests: HashMap::new(),
            seen: HashSet::new(),
            message: String::new(),
            index: 0,
            inputs: HashMap::new(),
            screens: HashMap::new(),
            ready: false,
            queued: None,
            stopping: false,
            ended: false,
            unknown: 0,
            models: vec![],
            version: None,
            mode: None,
        }
    }
    pub fn start(&self) -> Out {
        Out::send(initialize())
    }
    pub fn control(&mut self, rights: Rights) {
        self.rights = rights;
    }
    pub fn order(&mut self, order: Order) -> Out {
        match order {
            Order::Say { .. } if !self.ready => {
                self.queued = Some(order);
                Out::default()
            }
            Order::Say { text, .. } => {
                self.stopping = false;
                self.ended = false;
                user(text, false)
            }
            Order::Add { text } if self.ended => Out::event(Event::Deferred(text)),
            Order::Stop if self.ended => Out::default(),
            Order::Add { text } => user(text, true),
            Order::Stop => {
                if self.queued.take().is_some() {
                    return Out::event(Event::End(EndOf::Stopped));
                }
                self.stopping = true;
                Out::send(
                    json!({"type":"control_request","request_id":"stop","request":{"subtype":"interrupt"}}),
                )
            }
            Order::Answer { id, choice } => {
                let Some(request) = self.requests.remove(&id) else {
                    return Out::default();
                };
                if choice == Choice::NoAndStop {
                    self.stopping = true;
                }
                Out::send(response(&id, answer(request, choice)))
            }
        }
    }
    pub fn line(&mut self, v: &Value) -> Out {
        match v["type"].as_str() {
            Some("control_response") if v["response"]["request_id"] == "init" => {
                let r = &v["response"]["response"];
                if v["response"]["subtype"] != "success"
                    || r["hooks_applied"] != true
                    || r["hook_on_failure_supported"] != true
                {
                    self.queued = None;
                    return Out::event(Event::End(EndOf::Failed(mask(&text(
                        &v["response"]["error"],
                    )))));
                }
                self.models = models(r);
                self.version = string(&r["claude_code_version"]);
                self.mode = string(&r["current_permission_mode"]);
                self.ready = true;
                let mut out = Out::event(Event::Ready {
                    session: Some(self.session.clone()),
                    model: None,
                    effort: None,
                });
                if let Some(order) = self.queued.take() {
                    out.send = self.order(order).send;
                }
                out
            }
            Some("control_request") => self.request(text(&v["request_id"]), &v["request"]),
            Some("control_cancel_request") => {
                let id = text(&v["request_id"]);
                self.seen.insert(id.clone());
                self.requests.remove(&id);
                Out::event(Event::Withdrawn { id })
            }
            Some("system") if v["subtype"] == "init" => {
                self.ended = false;
                let mut out = Out::default();
                if let Some(model) = string(&v["model"]) {
                    out.events.push(Event::Ready {
                        session: None,
                        model: Some(model),
                        effort: None,
                    });
                }
                out.events.push(Event::Turn);
                out
            }
            Some("assistant") => self.assistant(v),
            Some("user") => self.tool_results(v),
            Some("stream_event") => self.stream(&v["event"]),
            Some("result") => {
                self.ended = true;
                self.requests.clear();
                self.inputs.clear();
                self.screens.clear();
                let mut out = Out::default();
                if let Some(u) = v.get("usage") {
                    out.events.push(Event::Usage(Usage {
                        input: u["input_tokens"].as_u64(),
                        output: u["output_tokens"].as_u64(),
                        cost: v["total_cost_usd"].as_f64(),
                        ..Usage::default()
                    }));
                }
                let end = if std::mem::take(&mut self.stopping) {
                    EndOf::Stopped
                } else if v["is_error"] == true || v["subtype"] != "success" {
                    let msg = string(&v["result"]).unwrap_or_else(|| {
                        list(&v["errors"])
                            .iter()
                            .map(text)
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                    EndOf::Failed(mask(&msg))
                } else {
                    EndOf::Done
                };
                out.events.push(Event::End(end));
                out
            }
            Some("control_response" | "system" | "command_lifecycle") => Out::default(),
            _ => {
                self.unknown += 1;
                Out::default()
            }
        }
    }
    fn request(&mut self, id: String, r: &Value) -> Out {
        if !self.seen.insert(id.clone()) {
            return Out::default();
        }
        let input = &r["input"];
        match r["subtype"].as_str() {
            Some("hook_callback") => {
                let what = tool(&text(&input["tool_name"]), &input["tool_input"]);
                let decision = if self.ended {
                    Rule::Block
                } else if self.stopping {
                    Rule::Ask
                } else if matches!(&what, What::Tool{server,..} if server.is_empty())
                    || matches!(what, What::Plan(_))
                {
                    return Out::send(response(&id, json!({})));
                } else {
                    decide(self.rights, &what, &[])
                };
                let mut hook = json!({"hookEventName":"PreToolUse","permissionDecision":match decision{Rule::Ask=>"ask",Rule::Allow=>"allow",Rule::Block=>"deny"}});
                if decision == Rule::Block {
                    hook["permissionDecisionReason"] = json!(DENY);
                }
                let mut out = Out::send(response(&id, json!({"hookSpecificOutput":hook})));
                if decision == Rule::Block && !self.ended {
                    out.events.push(Event::StepEnd {
                        id: text(&input["tool_use_id"]),
                        state: StepState::Refused,
                        code: None,
                        took: None,
                    });
                }
                out
            }
            _ if self.ended => Out::send(response(&id, answer(r.clone(), Choice::No))),
            Some("can_use_tool") => {
                let what = tool(&text(&r["tool_name"]), input);
                let reach = what.reach();
                self.requests.insert(id.clone(), r.clone());
                if r["requires_user_interaction"] == true
                    || r["default_to_no"] == true
                    || r["suppress_always_allow_rule"] == true
                {
                    Out::event(Event::Interaction { id, what, reach })
                } else {
                    Out::event(Event::Asks { id, what, reach })
                }
            }
            _ => {
                self.unknown += 1;
                Out::event(Event::Note(Note::UnknownRequest))
            }
        }
    }
    fn stream(&mut self, e: &Value) -> Out {
        if e["type"] == "message_start" {
            self.message = text(&e["message"]["id"]);
            self.index = 0;
        }
        if let Some(i) = e["index"].as_u64() {
            self.index = i;
        }
        let id = format!("{}-{}", self.message, self.index);
        let d = &e["delta"];
        match d["type"].as_str() {
            Some("text_delta") => Out::event(message(id, &d["text"], false, false)),
            Some("thinking_delta") => Out::event(message(id, &d["thinking"], true, false)),
            _ => Out::default(),
        }
    }
    fn assistant(&mut self, v: &Value) -> Out {
        let mut out = Out::default();
        let m = &v["message"];
        for block in list(&m["content"]) {
            let id = format!("{}-{}", text(&m["id"]), self.index);
            match block["type"].as_str() {
                Some("text") => out.events.push(message(id, &block["text"], false, true)),
                Some("thinking") => out.events.push(message(id, &block["thinking"], true, true)),
                Some("tool_use") if block["name"] == "TodoWrite" => {
                    let plan = list(&block["input"]["todos"])
                        .iter()
                        .map(|todo| PlanLine {
                            text: text(&todo["content"]),
                            state: match todo["status"].as_str() {
                                Some("completed") => StepState::Done,
                                Some("in_progress") => StepState::Running,
                                Some("pending") => StepState::Waiting,
                                _ => StepState::Unknown,
                            },
                        })
                        .collect();
                    out.events.push(Event::Plan(plan));
                }
                Some("tool_use") => {
                    let id = text(&block["id"]);
                    let what = tool(&text(&block["name"]), &block["input"]);
                    if let What::Screen(ScreenAct::Action(a)) = &what {
                        self.screens
                            .insert(id.clone(), (a.name.clone(), block["input"].clone()));
                    }
                    if matches!(what, What::Files(_)) {
                        self.inputs.insert(id.clone(), block["input"].clone());
                    }
                    if let Some(parent) = string(&v["parent_tool_use_id"]) {
                        out.events.push(Event::Parent {
                            id: id.clone(),
                            parent,
                        });
                    }
                    out.events.push(Event::Step(Step::new(id, what)));
                }
                _ => self.unknown += 1,
            }
            self.index += 1;
        }
        out
    }
    fn tool_results(&mut self, v: &Value) -> Out {
        let mut out = Out::default();
        for block in list(&v["message"]["content"]) {
            if block["type"] != "tool_result" {
                continue;
            }
            let id = text(&block["tool_use_id"]);
            if let Some(input) = self.inputs.remove(&id) {
                let what = changes(&input, &v["tool_use_result"]["structuredPatch"]);
                out.events.push(Event::Step(Step::new(&id, what)));
            }
            let refused = list(&v["tool_result_meta"])
                .iter()
                .any(|m| m["id"] == id && m["permission_decision"]["decision"] == "reject");
            let state = if refused {
                StepState::Refused
            } else if block["is_error"] == true {
                StepState::Failed
            } else {
                StepState::Done
            };
            if let Some((name, args)) = self.screens.remove(&id) {
                let meta = &v["tool_use_result"]["structuredContent"];
                out.events.push(Event::Step(Step::new(
                    &id,
                    screen::tool(&name, &args, meta),
                )));
            } else {
                let mut tail = Tail::default();
                if let Some(s) = block["content"].as_str() {
                    tail.push(s);
                } else {
                    for (i, part) in list(&block["content"]).iter().enumerate() {
                        if i > 0 {
                            tail.push("\n");
                        }
                        tail.push(part["text"].as_str().unwrap_or_default());
                    }
                }
                out.events.push(output(id.clone(), tail));
            }
            out.events.push(Event::StepEnd {
                id,
                state,
                code: None,
                took: None,
            });
        }
        out
    }
}
fn user(text: String, next: bool) -> Out {
    let Ok(uuid) = uuid() else {
        return Out::event(Event::End(EndOf::Lost));
    };
    let mut v = json!({"type":"user","message":{"role":"user","content":text},"parent_tool_use_id":null,"uuid":uuid});
    if next {
        v["priority"] = json!("next");
    }
    Out::send(v)
}
fn answer(mut request: Value, choice: Choice) -> Value {
    let id = &request["tool_use_id"].clone();
    if matches!(choice, Choice::No | Choice::NoAndStop) {
        return json!({"behavior":"deny","toolUseID":id,"message":DENY,"interrupt":choice==Choice::NoAndStop});
    }
    let input = &mut request["input"];
    if let Choice::Told(rows) = choice {
        let mut answers = json!({});
        for (key, values) in rows {
            answers[&key] = json!(values.join(", "));
        }
        input["answers"] = answers;
    }
    json!({"behavior":"allow","toolUseID":id,"updatedInput":input})
}
fn tool(name: &str, input: &Value) -> What {
    match name {
        "Bash" | "BashOutput" | "KillShell" => What::Command {
            line: driver::command_line(&input["command"], name),
            folder: text(&input["cwd"]),
        },
        "Edit" | "Write" | "NotebookEdit" => changes(input, &Value::Null),
        "Read" | "Glob" | "Grep" => {
            What::Search(string(&input["file_path"]).unwrap_or_else(|| text(&input["pattern"])))
        }
        "WebFetch" | "WebSearch" => {
            What::Fetch(string(&input["url"]).unwrap_or_else(|| text(&input["query"])))
        }
        "AskUserQuestion" => What::Question(
            list(&input["questions"])
                .iter()
                .map(|q| Query {
                    id: text(&q["question"]),
                    head: text(&q["header"]),
                    text: text(&q["question"]),
                    many: q["multiSelect"] == true,
                    free: true,
                    secret: false,
                    options: list(&q["options"])
                        .iter()
                        .map(|o| (text(&o["label"]), text(&o["description"])))
                        .collect(),
                })
                .collect(),
        ),
        "ExitPlanMode" => What::Plan(text(&input["plan"])),
        _ => {
            let (server, name) = name
                .strip_prefix("mcp__")
                .and_then(|s| s.split_once("__"))
                .unwrap_or(("", name));
            if server == "screen" {
                return screen::tool(name, input, &Value::Null);
            }
            What::Tool {
                server: server.into(),
                name: name.into(),
            }
        }
    }
}
fn changes(input: &Value, patch: &Value) -> What {
    let mut diff = Tail::default();
    let (mut plus, mut minus) = (0, 0);
    for hunk in list(patch) {
        for s in list(&hunk["lines"]).iter().filter_map(Value::as_str) {
            plus += usize::from(s.starts_with('+'));
            minus += usize::from(s.starts_with('-'));
            diff.push(s);
            diff.push("\n");
        }
    }
    if diff.text.is_empty() {
        let old = text(&input["old_string"]);
        let new = string(&input["new_string"])
            .or_else(|| string(&input["content"]))
            .unwrap_or_else(|| text(&input["new_source"]));
        plus = new.lines().count();
        minus = old.lines().count();
        for s in old.lines() {
            diff.push("-");
            diff.push(s);
            diff.push("\n");
        }
        for s in new.lines() {
            diff.push("+");
            diff.push(s);
            diff.push("\n");
        }
    }
    let path = string(&input["file_path"]).unwrap_or_else(|| text(&input["notebook_path"]));
    What::Files(vec![Change {
        path,
        kind: Kind::Changed,
        plus,
        minus,
        diff,
    }])
}
