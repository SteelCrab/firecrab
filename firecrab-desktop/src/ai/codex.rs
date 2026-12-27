use super::driver::{list, message, output, string, text};
use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub fn mode(rights: Rights) -> &'static str {
    if [Reach::Command, Reach::File, Reach::Internet]
        .iter()
        .all(|&r| rights[r] == Rule::Allow)
    {
        "danger-full-access"
    } else {
        "read-only"
    }
}
pub fn rules(rights: Rights) -> String {
    let mut s = String::from("# Firecrab Desktop\n");
    for &(reach, words) in PROGRAMS {
        if rights[reach] == Rule::Allow {
            continue;
        }
        for word in words {
            for path in [
                "",
                "/bin/",
                "/usr/bin/",
                "/usr/local/bin/",
                "/sbin/",
                "/usr/sbin/",
            ] {
                for prefix in ["", "\"sudo\","] {
                    s.push_str(&format!(
                        "prefix_rule(pattern=[{prefix}\"{path}{word}\"], decision=\"prompt\")\n"
                    ));
                }
            }
        }
    }
    s
}
pub fn program(rights: Rights) -> String {
    let content = wire::quote(&rules(rights));
    let script = format!(
        r#"set -eu
umask 077
dir="${{CODEX_HOME:-$HOME/.codex}}/rules"
mkdir -p "$dir"
temp=$(mktemp "$dir/firecrab.XXXXXX")
trap 'rm -f "$temp"' EXIT
printf %s {content} > "$temp"
mv -f "$temp" "$dir/firecrab.rules"
exec codex app-server"#
    );
    format!("sh -c {}", wire::quote(&script))
}
pub fn initialize() -> Value {
    json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"firecrab","title":"Firecrab","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":false,"requestAttestation":false,"optOutNotificationMethods":["remoteControl/status/changed"]}}})
}
pub fn models(result: &Value) -> Models {
    list(&result["data"])
        .iter()
        .filter(|m| m["hidden"] != true)
        .filter_map(|m| {
            Some(Model {
                id: string(&m["id"])?,
                name: text(&m["displayName"]),
                efforts: list(&m["supportedReasoningEfforts"])
                    .iter()
                    .filter_map(|e| string(&e["reasoningEffort"]))
                    .collect(),
            })
        })
        .collect()
}

pub struct Codex {
    rights: Rights,
    folder: String,
    session: Option<String>,
    turn: Option<String>,
    ready: bool,
    items: HashMap<String, What>,
    pending: HashMap<String, Value>,
    seen: HashSet<String>,
    next: usize,
    steers: HashMap<usize, String>,
    queued: Option<Order>,
    interrupt: bool,
    starting: bool,
    interrupts: HashSet<usize>,
    usage: Usage,
    pub unknown: usize,
}
impl Codex {
    pub fn new(rights: Rights, folder: &str, session: Option<String>) -> Self {
        Self {
            rights,
            folder: folder.into(),
            session,
            turn: None,
            ready: false,
            items: HashMap::new(),
            pending: HashMap::new(),
            seen: HashSet::new(),
            next: 2,
            steers: HashMap::new(),
            queued: None,
            interrupt: false,
            starting: false,
            interrupts: HashSet::new(),
            usage: Usage::default(),
            unknown: 0,
        }
    }
    pub fn start(&self) -> Out {
        Out::send(initialize())
    }
    pub fn order(&mut self, order: Order) -> Out {
        self.next += 1;
        let id = self.next;
        match order {
            Order::Say { .. } if !self.ready => {
                self.queued = Some(order);
                Out::default()
            }
            Order::Say {
                text,
                model,
                effort,
            } => {
                self.starting = true;
                let mut params = json!({"threadId":self.session,"input":input(text)});
                if let Some(m) = model {
                    params["model"] = json!(m);
                }
                if let Some(e) = effort {
                    params["effort"] = json!(e);
                }
                Out::send(json!({"id":id,"method":"turn/start","params":params}))
            }
            Order::Answer { id, choice } => {
                let Some(request) = self.pending.remove(&id) else {
                    return Out::default();
                };
                let result = answer(&request, &choice);
                let mut out = Out::send(json!({"id":request["id"],"result":result}));
                if choice == Choice::NoAndStop
                    && matches!(
                        request["method"].as_str(),
                        Some(
                            "item/tool/requestUserInput"
                                | "item/permissions/requestApproval"
                                | "mcpServer/elicitation/request"
                        )
                    )
                {
                    out.send.extend(self.order(Order::Stop).send);
                }
                out
            }
            Order::Stop => {
                if self.queued.take().is_some() {
                    return Out::event(Event::End(EndOf::Stopped));
                }
                if self.turn.is_none() {
                    self.interrupt = self.starting;
                    return Out::default();
                }
                self.interrupts.insert(id);
                Out::send(
                    json!({"id":id,"method":"turn/interrupt","params":{"threadId":self.session,"turnId":self.turn}}),
                )
            }
            Order::Add { text } => {
                if self.turn.is_none() {
                    return Out::event(Event::Deferred(text));
                }
                self.steers.insert(id, text.clone());
                Out::send(
                    json!({"id":id,"method":"turn/steer","params":{"threadId":self.session,"expectedTurnId":self.turn,"input":input(text)}}),
                )
            }
        }
    }
    fn response(&mut self, v: &Value) -> Out {
        let id = v["id"].as_u64().unwrap_or_default() as usize;
        if self.interrupts.remove(&id) {
            return Out::default();
        }
        if let Some(text) = self.steers.remove(&id) {
            return if v.get("error").is_some() {
                Out::event(Event::Deferred(text))
            } else {
                Out::default()
            };
        }
        if let Some(error) = v.get("error") {
            self.starting = false;
            self.interrupt = false;
            return self.failure(&error["message"]);
        }
        let result = &v["result"];
        match id {
            1 => {
                let mut params = json!({"cwd":self.folder,"approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":mode(self.rights)});
                screen::codex(&mut params, self.rights);
                if self.rights[Reach::Command] == Rule::Block
                    && self.rights[Reach::Screen] != Rule::Block
                {
                    let server = &mut params["config"]["mcp_servers"]["screen"];
                    server["disabled_tools"] = json!(["open"]);
                    if let Some(tools) = server["tools"].as_object_mut() {
                        tools.remove("open");
                    }
                }
                let method = if let Some(session) = &self.session {
                    params["threadId"] = json!(session);
                    "thread/resume"
                } else {
                    "thread/start"
                };
                Out {
                    send: vec![
                        json!({"method":"initialized"}),
                        json!({"id":2,"method":method,"params":params}),
                    ],
                    events: vec![],
                }
            }
            2 => {
                let Some(session) = string(&result["thread"]["id"]) else {
                    return Out::event(Event::End(EndOf::Lost));
                };
                self.session = Some(session.clone());
                self.ready = true;
                let mut out = Out::event(Event::Ready {
                    session: Some(session),
                    model: string(&result["model"]),
                    effort: string(&result["reasoningEffort"]),
                });
                if let Some(order) = self.queued.take() {
                    out.send.extend(self.order(order).send);
                }
                out
            }
            _ => Out::default(),
        }
    }
    fn failure(&mut self, message: &Value) -> Out {
        let s = mask(&text(message));
        let mut out = Out::event(Event::End(EndOf::Failed(s.clone())));
        if mode(self.rights) == "read-only" && isolation(&s) {
            self.queued = None;
            self.ready = false;
            out.events.insert(0, Event::Note(Note::NoIsolation));
        }
        out
    }
    pub fn line(&mut self, v: &Value) -> Out {
        let Some(method) = v["method"].as_str() else {
            return self.response(v);
        };
        let p = &v["params"];
        if let Some(t) = p["turnId"].as_str()
            && Some(t) != self.turn.as_deref()
        {
            return Out::default();
        }
        if v.get("id").is_some() {
            return self.request(v, method);
        }
        let id = text(&p["itemId"]);
        match method {
            "turn/started" => {
                self.starting = false;
                self.turn = string(&p["turn"]["id"]);
                let mut out = Out::event(Event::Turn);
                if std::mem::take(&mut self.interrupt) {
                    out.send = self.order(Order::Stop).send;
                }
                out
            }
            "turn/completed" => {
                let t = &p["turn"];
                if self.turn.as_deref() != t["id"].as_str() {
                    return Out::default();
                }
                self.turn = None;
                self.pending.clear();
                self.items.clear();
                let end = match t["status"].as_str() {
                    Some("completed") => EndOf::Done,
                    Some("interrupted") => EndOf::Stopped,
                    Some("failed") => return self.failure(&t["error"]["message"]),
                    _ => EndOf::Lost,
                };
                Out::event(Event::End(end))
            }
            "item/started" | "item/completed" => self.item(&p["item"], method == "item/completed"),
            "item/agentMessage/delta" => Out::event(message(id, &p["delta"], false, false)),
            "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                Out::event(message(id, &p["delta"], true, false))
            }
            "item/commandExecution/outputDelta" => Out::event(output(
                id,
                Tail::from(p["delta"].as_str().unwrap_or_default()),
            )),
            "item/fileChange/patchUpdated" => {
                let what = files(&p["changes"]);
                self.items.insert(id.clone(), what.clone());
                Out::event(Event::Step(Step::new(id, what)))
            }
            "turn/plan/updated" => Out::event(Event::Plan(
                list(&p["plan"])
                    .iter()
                    .map(|v| PlanLine {
                        text: text(&v["step"]),
                        state: state(&v["status"]),
                    })
                    .collect(),
            )),
            "thread/name/updated" => string(&p["threadName"])
                .map(|name| Out::event(Event::Title(name)))
                .unwrap_or_default(),
            "thread/tokenUsage/updated" => {
                let u = &p["tokenUsage"];
                self.usage.input = u["total"]["inputTokens"].as_u64().or(self.usage.input);
                self.usage.output = u["total"]["outputTokens"].as_u64().or(self.usage.output);
                self.usage.window = u["modelContextWindow"].as_u64().or(self.usage.window);
                Out::event(Event::Usage(self.usage.clone()))
            }
            "account/rateLimits/updated" => {
                let rates = &p["rateLimits"];
                for key in ["primary", "secondary"] {
                    let part = &rates[key];
                    if !part.is_object() {
                        continue;
                    }
                    let id = format!("{}-{key}", text(&rates["limitId"]));
                    let mut limit = self
                        .usage
                        .limits
                        .iter()
                        .find(|l| l.id == id)
                        .cloned()
                        .unwrap_or_default();
                    limit.id = id;
                    limit.used = part["usedPercent"].as_f64().or(limit.used);
                    limit.minutes = part["windowDurationMins"].as_u64().or(limit.minutes);
                    limit.resets = part["resetsAt"].as_u64().or(limit.resets);
                    self.usage.limits.retain(|l| l.id != limit.id);
                    self.usage.limits.push(limit);
                }
                Out::event(Event::Usage(self.usage.clone()))
            }
            "serverRequest/resolved" => {
                let id = p["requestId"].to_string();
                self.pending.remove(&id);
                self.seen.insert(id.clone());
                Out::event(Event::Withdrawn { id })
            }
            "warning" | "error" => {
                let msg = if method == "warning" {
                    &p["message"]
                } else {
                    &p["error"]["message"]
                };
                if mode(self.rights) == "read-only" && isolation(&text(msg)) {
                    return self.failure(msg);
                }
                Out::event(Event::Note(Note::Program(mask(&text(msg)))))
            }
            "thread/status/changed" | "thread/started" => Out::default(),
            _ => {
                self.unknown += 1;
                Out::default()
            }
        }
    }
    fn request(&mut self, v: &Value, method: &str) -> Out {
        let id = v["id"].to_string();
        if !self.seen.insert(id.clone()) {
            return Out::default();
        }
        let p = &v["params"];
        let mut extra = None;
        let what = match method {
            "item/commandExecution/requestApproval" => {
                if p["networkApprovalContext"].is_object() {
                    extra = Some(Reach::Internet);
                }
                if p["command"].is_null() {
                    unknown_tool(method)
                } else {
                    shell(p)
                }
            }
            "item/fileChange/requestApproval" => self
                .items
                .get(&text(&p["itemId"]))
                .cloned()
                .unwrap_or(What::Files(vec![])),
            "item/permissions/requestApproval" => {
                let permissions = &p["permissions"];
                What::Grant {
                    folders: list(&permissions["fileSystem"]["write"])
                        .iter()
                        .filter_map(driver::string)
                        .collect(),
                    internet: permissions["network"]["enabled"] == true,
                    reason: text(&p["reason"]),
                }
            }
            "item/tool/requestUserInput" => What::Question(
                list(&p["questions"])
                    .iter()
                    .map(|q| Query {
                        id: text(&q["id"]),
                        head: text(&q["header"]),
                        text: text(&q["question"]),
                        secret: q["isSecret"] == true,
                        free: q["isOther"] == true,
                        many: false,
                        options: list(&q["options"])
                            .iter()
                            .map(|o| (text(&o["label"]), text(&o["description"])))
                            .collect(),
                    })
                    .collect(),
            ),
            "mcpServer/elicitation/request" if p["serverName"] == "screen" => {
                self.screen_request(p)
            }
            "mcpServer/elicitation/request" => elicitation(p),
            _ => {
                self.unknown += 1;
                return Out {
                    send: vec![
                        json!({"id":v["id"],"error":{"code":-32601,"message":"Method not found"}}),
                    ],
                    events: vec![Event::Note(Note::UnknownRequest)],
                };
            }
        };
        let reach = extra.unwrap_or_else(|| what.reach());
        self.pending.insert(id.clone(), v.clone());
        Out::event(Event::Asks { id, what, reach })
    }
    fn screen_request(&self, p: &Value) -> What {
        if !matches!(
            p["mode"].as_str(),
            Some("form" | "openai/form" | "openaiForm")
        ) || !p["requestedSchema"]["properties"]
            .as_object()
            .is_some_and(|fields| fields.is_empty())
        {
            return elicitation(p);
        }
        // There is no item id in an elicitation. Never guess which concurrent call to allow.
        let mut active = None;
        let mut several = false;
        for what in self
            .items
            .values()
            .filter(|what| matches!(what, What::Screen(act) if !act.reading()))
        {
            if decide(self.rights, what, &[]) == Rule::Block {
                return what.clone();
            }
            several |= active.replace(what).is_some();
        }
        match active {
            Some(what) if !several => what.clone(),
            _ => What::Plan(text(&p["message"])),
        }
    }
    fn item(&mut self, item: &Value, done: bool) -> Out {
        let id = text(&item["id"]);
        let what = match item["type"].as_str() {
            Some("agentMessage") if done => {
                return Out::event(message(id, &item["text"], false, true));
            }
            Some("userMessage" | "agentMessage" | "reasoning") => return Out::default(),
            Some("commandExecution") => shell(item),
            Some("fileChange") => files(&item["changes"]),
            Some("webSearch") => What::Fetch(text(&item["query"])),
            Some("mcpToolCall") if item["server"] == "screen" => screen::tool(
                &text(&item["tool"]),
                &item["arguments"],
                &item["result"]["structuredContent"],
            ),
            Some("mcpToolCall") => What::Tool {
                server: text(&item["server"]),
                name: text(&item["tool"]),
            },
            _ => {
                self.unknown += 1;
                return Out::default();
            }
        };
        if done && matches!(what, What::Screen(_)) {
            self.items.remove(&id);
        } else {
            self.items.insert(id.clone(), what.clone());
        }
        let mut step = Step::new(&id, what);
        if !matches!(step.what, What::Screen(_))
            && let Some(s) = item["aggregatedOutput"].as_str()
        {
            step.output.push(s);
        }
        let mut out = Out::event(Event::Step(step));
        if done {
            out.events.push(Event::StepEnd {
                id,
                state: state(&item["status"]),
                code: item["exitCode"].as_i64().and_then(|n| n.try_into().ok()),
                took: item["durationMs"].as_u64().map(Duration::from_millis),
            });
        }
        out
    }
}

fn isolation(s: &str) -> bool {
    let s = s.to_lowercase();
    s.contains("bwrap") || s.contains("bubblewrap") || s.contains("user namespace")
}
fn input(text: String) -> Value {
    json!([{"type":"text","text":text,"text_elements":[]}])
}
fn unknown_tool(method: &str) -> What {
    What::Tool {
        server: String::new(),
        name: method.into(),
    }
}
fn shell(v: &Value) -> What {
    What::Command {
        line: driver::command_line(&v["command"], ""),
        folder: text(&v["cwd"]),
    }
}
fn state(v: &Value) -> StepState {
    match v.as_str() {
        Some("completed") => StepState::Done,
        Some("failed") => StepState::Failed,
        Some("declined") => StepState::Refused,
        Some("inProgress") => StepState::Running,
        Some("pending") => StepState::Waiting,
        _ => StepState::Unknown,
    }
}
fn files(changes: &Value) -> What {
    What::Files(
        list(changes)
            .iter()
            .map(|c| {
                let kind = match c["kind"]["type"].as_str() {
                    Some("add") => Kind::Added,
                    Some("delete") => Kind::Removed,
                    _ => Kind::Changed,
                };
                let s = c["diff"].as_str().unwrap_or_default();
                let plus = s
                    .lines()
                    .filter(|l| {
                        kind == Kind::Added || (l.starts_with('+') && !l.starts_with("+++"))
                    })
                    .count();
                let minus = s
                    .lines()
                    .filter(|l| {
                        kind == Kind::Removed || (l.starts_with('-') && !l.starts_with("---"))
                    })
                    .count();
                Change {
                    path: text(&c["path"]),
                    kind,
                    plus,
                    minus,
                    diff: Tail::from(s),
                }
            })
            .collect(),
    )
}
fn elicitation(p: &Value) -> What {
    let Some(fields) = p["requestedSchema"]["properties"].as_object() else {
        return What::Plan(text(&p["message"]));
    };
    What::Question(
        fields
            .iter()
            .map(|(id, f)| Query {
                id: id.clone(),
                head: string(&f["title"]).unwrap_or_else(|| id.clone()),
                text: string(&f["description"]).unwrap_or_else(|| text(&p["message"])),
                options: list(&f["enum"])
                    .iter()
                    .map(|v| (text(v), String::new()))
                    .collect(),
                many: f["type"] == "array",
                free: f["enum"].is_null(),
                secret: f["format"] == "password",
            })
            .collect(),
    )
}
fn answer(v: &Value, choice: &Choice) -> Value {
    let decision = match choice {
        Choice::Once | Choice::Always | Choice::Told(_) => "accept",
        Choice::No => "decline",
        Choice::NoAndStop => "cancel",
    };
    match v["method"].as_str() {
        Some("item/permissions/requestApproval") => {
            let permissions = if decision == "accept" {
                v["params"]["permissions"].clone()
            } else {
                json!({})
            };
            json!({"permissions":permissions,"scope":"turn"})
        }
        Some("item/tool/requestUserInput") => {
            let mut answers = json!({});
            if let Choice::Told(rows) = choice {
                for (key, values) in rows {
                    answers[key] = json!({"answers":values});
                }
            }
            json!({"answers":answers})
        }
        Some("mcpServer/elicitation/request") => {
            let mut content = Value::Null;
            if let Choice::Told(rows) = choice {
                for (key, values) in rows {
                    content[key] = if values.len() == 1 {
                        json!(values[0])
                    } else {
                        json!(values)
                    };
                }
            }
            json!({"action":decision,"content":content,"_meta":null})
        }
        _ => json!({"decision":decision}),
    }
}
