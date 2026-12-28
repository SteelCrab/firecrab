//! One ACP connection owns one sandbox session.
mod calls;
mod options;
#[cfg(test)]
mod tests;
mod tools;

use super::driver::{list, message, string, text};
use super::*;
pub use options::models;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub fn initialize() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{"auth":{"terminal":true}}}})
}
fn servers(rights: Rights) -> Value {
    let args = match rights[Reach::Screen] {
        Rule::Block => return json!([]),
        Rule::Ask => json!(["mcp", "--view-only"]),
        Rule::Allow => json!(["mcp"]),
    };
    json!([{"name":"screen","command":screen::PROGRAM,"args":args,"env":[]}])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Init,
    Auth,
    Open,
    Mode,
    VerifyMode,
    Model,
    Preview,
    Level,
    Prompt,
    None,
}
struct Question {
    id: Value,
    options: Value,
    cursor: bool,
}
struct Turn {
    text: String,
    model: Option<String>,
    effort: Option<String>,
}
pub struct Acp {
    provider: Provider,
    rights: Rights,
    folder: String,
    session: Option<String>,
    resume: bool,
    load: bool,
    waiting: Waiting,
    request: u64,
    retry: Option<Instant>,
    attempts: usize,
    calls: calls::Calls,
    questions: HashMap<String, Question>,
    next_ask: u64,
    options: Value,
    turn: Option<Turn>,
    part: u64,
    stopping: bool,
    screen_registered: bool,
    mode_confirmed: bool,
    pub(super) delete: bool,
}

impl Acp {
    pub fn new(provider: Provider, rights: Rights, folder: &str, session: Option<String>) -> Self {
        Self {
            provider,
            rights,
            folder: folder.to_owned(),
            session,
            resume: false,
            load: false,
            waiting: Waiting::Init,
            request: 1,
            retry: None,
            attempts: 0,
            calls: calls::Calls::default(),
            questions: HashMap::new(),
            next_ask: 0,
            options: Value::Null,
            turn: None,
            part: 0,
            stopping: false,
            screen_registered: false,
            mode_confirmed: false,
            delete: false,
        }
    }
    pub fn control(&mut self, rights: Rights) {
        self.rights = rights
    }
    fn rpc(&mut self, waiting: Waiting, method: &str, params: Value) -> Out {
        self.waiting = waiting;
        self.request += 1;
        Out::send(json!({"jsonrpc":"2.0","id":self.request,"method":method,"params":params}))
    }
    fn open(&mut self, waiting: Waiting) -> Out {
        self.calls.clear();
        self.screen_registered = self.rights[Reach::Screen] != Rule::Block;
        let mut params = json!({"cwd":self.folder,"mcpServers":servers(self.rights)});
        let method = if let Some(id) = &self.session {
            params["sessionId"] = json!(id);
            if self.resume {
                "session/resume"
            } else if self.load {
                "session/load"
            } else {
                return self.fail(Note::StartFailed);
            }
        } else {
            "session/new"
        };
        self.rpc(waiting, method, params)
    }
    pub(super) fn retry(&mut self, now: Instant) -> Option<Out> {
        if self.retry.is_some_and(|due| now >= due) {
            self.retry = None;
            return Some(self.open(Waiting::Open));
        }
        None
    }
    fn fail(&mut self, note: Note) -> Out {
        self.retry = None;
        self.waiting = Waiting::None;
        self.turn = None;
        let mut out = self.cancelled();
        out.events
            .extend([Event::Note(note), Event::End(EndOf::Failed(String::new()))]);
        out
    }
    fn configure(&mut self, result: &Value) -> Out {
        if let Some(id) = string(&result["sessionId"]).filter(|id| !id.is_empty()) {
            self.session = Some(id)
        }
        if self.session.is_none() {
            return self.fail(Note::StartFailed);
        }
        self.options = result.clone();
        let wanted = self.provider.program().mode;
        if wanted.is_empty() {
            return self.ready();
        }
        if let Some(mode) = options::mode(result, wanted) {
            let id = text(&mode["id"]);
            return self.set(Waiting::Mode, &id, wanted);
        }
        let modes = &result["modes"];
        if list(&modes["availableModes"])
            .iter()
            .any(|m| m["id"] == wanted)
        {
            if modes["currentModeId"] == wanted {
                return self.ready();
            }
            return self.rpc(
                Waiting::Mode,
                "session/set_mode",
                json!({"sessionId":self.session,"modeId":wanted}),
            );
        }
        self.fail(Note::AskingMode)
    }
    fn set(&mut self, waiting: Waiting, id: &str, value: &str) -> Out {
        self.rpc(
            waiting,
            "session/set_config_option",
            json!({"sessionId":self.session,"configId":id,"value":value}),
        )
    }
    fn ready(&mut self) -> Out {
        self.waiting = Waiting::None;
        let mut out = Out::event(Event::Models(models(&self.options)));
        out.events.push(Event::Ready {
            session: self.session.clone(),
            model: None,
            effort: None,
        });
        out
    }
    fn changed(&mut self, v: &Value) -> Out {
        if v["configOptions"].is_array() {
            self.options["configOptions"] = v["configOptions"].clone();
        }
        let wanted = self.provider.program().mode;
        if !wanted.is_empty()
            && let Some(mode) = options::mode(v, wanted)
            && mode["currentValue"] != wanted
        {
            return self.fail(Note::AskingMode);
        }
        Out::event(Event::Models(models(&self.options)))
    }
    fn level(&mut self) -> Out {
        if let Some(effort) = self.turn.as_mut().and_then(|t| t.effort.take())
            && let Some(option) = options::option(&self.options, "thought_level")
            && options::choices(option).any(|o| o["value"] == effort)
        {
            let id = text(&option["id"]);
            return self.set(Waiting::Level, &id, &effort);
        }
        self.prompt()
    }
    fn prompt(&mut self) -> Out {
        let Some(t) = self.turn.take() else {
            return Out::default();
        };
        self.part += 1;
        self.rpc(
            Waiting::Prompt,
            "session/prompt",
            json!({"sessionId":self.session,"prompt":[{"type":"text","text":t.text}]}),
        )
    }
    pub(super) fn preview(&mut self, model: &str) -> Option<Out> {
        let option = options::option(&self.options, "model")?;
        if option["currentValue"] == model
            || !options::choices(option).any(|choice| choice["value"] == model)
        {
            return None;
        }
        Some(self.set(Waiting::Preview, &text_id(option), model))
    }

    pub fn order(&mut self, order: Order) -> Out {
        match order {
            Order::Say {
                text,
                model,
                effort,
            } => {
                self.stopping = false;
                let model = model.or_else(|| {
                    options::option(&self.options, "model")
                        .and_then(|option| string(&option["currentValue"]))
                        .or_else(|| string(&self.options["models"]["currentModelId"]))
                        .filter(|id| !id.is_empty())
                });
                self.turn = Some(Turn {
                    text,
                    model,
                    effort,
                });
                if let Some(model) = self.turn.as_mut().and_then(|turn| turn.model.take()) {
                    if let Some(option) = options::option(&self.options, "model") {
                        return self.set(Waiting::Model, &text_id(option), &model);
                    }
                    return self.rpc(
                        Waiting::Model,
                        "session/set_model",
                        json!({"sessionId":self.session,"modelId":model}),
                    );
                }
                self.level()
            }
            Order::Add { text } => Out::event(Event::Deferred(text)),
            Order::Stop => {
                self.retry = None;
                self.turn = None;
                self.stopping = true;
                let mut out = self.cancelled();
                if self.waiting == Waiting::Prompt {
                    out.send.push(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.session}}));
                } else {
                    out.events.push(Event::End(EndOf::Stopped))
                }
                out
            }
            Order::Answer { id, choice } => {
                let Some(q) = self.questions.remove(&id) else {
                    return Out::default();
                };
                let stop = choice == Choice::NoAndStop;
                let mut out = Out::send(q.answer(Some(choice)));
                if stop {
                    let rest = self.order(Order::Stop);
                    out.send.extend(rest.send);
                    out.events.extend(rest.events);
                }
                out
            }
        }
    }
    fn cancelled(&mut self) -> Out {
        self.calls.clear();
        let mut out = Out::default();
        for (id, q) in self.questions.drain() {
            out.send.push(q.answer(None));
            out.events.push(Event::Withdrawn { id });
        }
        out
    }
    fn ask(&mut self, v: &Value, cursor: bool) -> Out {
        let params = &v["params"];
        let q = Question {
            id: v["id"].clone(),
            options: params["options"].clone(),
            cursor,
        };
        if self.stopping
            || self.waiting != Waiting::Prompt
            || params["sessionId"]
                .as_str()
                .is_some_and(|s| Some(s) != self.session.as_deref())
        {
            return Out::send(q.answer(None));
        }
        let (what, command, extra) = if cursor {
            (tools::questions(params), false, vec![])
        } else {
            self.calls
                .permission(&params["toolCall"], self.provider, self.screen_registered)
        };
        // The card carries one additional row. Keep the strictest one.
        let reach = extra
            .iter()
            .copied()
            .max_by_key(|&row| self.rights[row])
            .unwrap_or_else(|| what.reach());
        let manual = cursor || matches!(what, What::Tool { .. } | What::CommandTitle { .. });
        if manual {
            if (command && self.rights[Reach::Command] == Rule::Block)
                || self.rights.rule(&extra) == Rule::Block
            {
                return Out::send(q.answer(Some(Choice::No)));
            }
        } else {
            match decide(self.rights, &what, &extra) {
                Rule::Allow => return Out::send(q.answer(Some(Choice::Once))),
                Rule::Block => return Out::send(q.answer(Some(Choice::No))),
                Rule::Ask => {}
            }
        }
        self.next_ask += 1;
        let id = format!("acp-{}-{}", self.request, self.next_ask);
        self.questions.insert(id.clone(), q);
        // Two additional questions cannot both be remembered by a single card.
        let asks = extra
            .iter()
            .filter(|&&row| self.rights[row] == Rule::Ask)
            .count();
        Out::event(if manual || asks > 1 {
            Event::Interaction { id, what, reach }
        } else {
            Event::Asks { id, what, reach }
        })
    }
    pub fn line(&mut self, v: &Value) -> Out {
        if v == "unsafe-rules" {
            return self.fail(Note::AskingMode);
        }
        if let Some(method) = v["method"].as_str() {
            return match method {
                "session/update" => self.update(&v["params"]),
                "session/request_permission" => self.ask(v, false),
                "cursor/ask_question" => self.ask(v, true),
                _ if v.get("id").is_some() => Out::send(
                    json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Method not found"}}),
                ),
                _ => Out::default(),
            };
        }
        if v["id"] != self.request || self.waiting == Waiting::None {
            return Out::default();
        }
        // Discovery can finish after the first session request. Never replay a prompt.
        if self.waiting == Waiting::Open
            && v["error"]["data"]["errorName"] == "CatalogNotReady"
            && let Some(&delay) = [1, 3, 8, 20, 30].get(self.attempts)
        {
            self.waiting = Waiting::None;
            self.attempts += 1;
            self.retry = Some(Instant::now() + Duration::from_secs(delay));
            return Out::default();
        }
        if v["error"].is_object() || !v["result"].is_object() {
            let data = &v["error"]["data"];
            let note = if data["errorName"] == "provider.quota"
                || data["status"] == 429
                || data["statusCode"] == 429
                || data["code"] == 429
                || v["error"]["code"] == 429
            {
                Note::Quota
            } else if (v["error"]["code"] == -32000
                || data["errorName"] == "provider.auth"
                || data["status"] == 401
                || data["statusCode"] == 401)
                && matches!(
                    self.provider.entry().sign_in,
                    SignIn::Key | SignIn::DeviceOrKey
                )
            {
                Note::InvalidKey
            } else {
                match self.waiting {
                    Waiting::Init | Waiting::Auth | Waiting::Open => Note::StartFailed,
                    Waiting::Mode | Waiting::VerifyMode => Note::AskingMode,
                    _ => Note::RequestFailed,
                }
            };
            return self.fail(note);
        }
        let r = &v["result"];
        match self.waiting {
            Waiting::Init => {
                if r["protocolVersion"] != 1 {
                    return self.fail(Note::StartFailed);
                }
                let caps = &r["agentCapabilities"];
                self.resume = caps["sessionCapabilities"]["resume"].is_object();
                self.delete = caps["sessionCapabilities"]["delete"].is_object();
                self.load = caps["loadSession"] == true;
                if let Some(method) = self.provider.program().auth {
                    return self.rpc(Waiting::Auth, "authenticate", json!({"methodId":method}));
                }
                self.open(Waiting::Open)
            }
            Waiting::Auth => self.open(Waiting::Open),
            Waiting::Open => self.configure(r),
            Waiting::Mode | Waiting::VerifyMode => {
                let wanted = self.provider.program().mode;
                if let Some(mode) = options::mode(r, wanted) {
                    self.mode_confirmed = mode["currentValue"] == wanted;
                    self.options["configOptions"] = r["configOptions"].clone()
                } else if let Some(current) = r["modes"]["currentModeId"].as_str() {
                    self.mode_confirmed = current == wanted;
                } else if !self.mode_confirmed
                    && self.waiting == Waiting::Mode
                    && (self.resume || self.load)
                {
                    // Legacy set_mode replies may be empty even after a successful switch.
                    return self.open(Waiting::VerifyMode);
                }
                if !self.mode_confirmed {
                    return self.fail(Note::AskingMode);
                }
                self.ready()
            }
            Waiting::Preview => {
                let result = self.changed(r);
                if self.waiting == Waiting::None {
                    return result;
                }
                self.ready()
            }
            Waiting::Model | Waiting::Level => {
                let mut out = if r["configOptions"].is_array() {
                    self.changed(r)
                } else {
                    Out::default()
                };
                if self.waiting == Waiting::None {
                    return out;
                }
                let next = if self.waiting == Waiting::Model {
                    self.level()
                } else {
                    self.prompt()
                };
                out.send.extend(next.send);
                out.events.extend(next.events);
                out
            }
            Waiting::Prompt => {
                self.waiting = Waiting::None;
                let mut out = self.cancelled();
                let how = if self.stopping || r["stopReason"] == "cancelled" {
                    EndOf::Stopped
                } else {
                    EndOf::Done
                };
                out.events.push(Event::End(how));
                out
            }
            Waiting::None => Out::default(),
        }
    }
    fn update(&mut self, params: &Value) -> Out {
        // A load replays history. Only its final result can confirm the current mode.
        if self.waiting == Waiting::Open
            || (self.waiting == Waiting::VerifyMode && !self.resume)
            || params["sessionId"].as_str() != self.session.as_deref()
        {
            return Out::default();
        }
        let update = &params["update"];
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "config_option_update" => self.changed(update),
            "current_mode_update" if !self.provider.program().mode.is_empty() => {
                self.mode_confirmed = update["currentModeId"] == self.provider.program().mode;
                if !self.mode_confirmed {
                    return self.fail(Note::AskingMode);
                }
                Out::default()
            }
            _ if self.waiting != Waiting::Prompt || self.stopping => Out::default(),
            "agent_message_chunk" | "agent_thought_chunk"
                if update["content"]["type"] == "text" =>
            {
                Out::event(message(
                    format!("acp-{}", self.part),
                    &update["content"]["text"],
                    update["sessionUpdate"] == "agent_thought_chunk",
                    false,
                ))
            }
            "plan" => Out::event(Event::Plan(
                list(&update["entries"])
                    .iter()
                    .map(|e| PlanLine {
                        text: text(&e["content"]),
                        state: match e["status"].as_str() {
                            Some("completed") => StepState::Done,
                            Some("in_progress") => StepState::Running,
                            _ => StepState::Waiting,
                        },
                    })
                    .collect(),
            )),
            "tool_call" | "tool_call_update" => {
                self.part += 1;
                Out {
                    events: self.calls.step(update, self.screen_registered),
                    send: vec![],
                }
            }
            "session_info_update" if update["title"].is_string() => {
                Out::event(Event::Title(text(&update["title"])))
            }
            "usage_update" => Out::event(Event::Usage(Usage {
                input: update["used"].as_u64(),
                window: update["size"].as_u64(),
                cost: update["cost"]["amount"].as_f64(),
                ..Usage::default()
            })),
            _ => Out::default(),
        }
    }
}
fn text_id(option: &Value) -> String {
    text(&option["id"])
}
impl Question {
    fn answer(self, choice: Option<Choice>) -> Value {
        let result = if self.cursor {
            match choice {
                Some(Choice::Told(answers)) => {
                    json!({"answers":answers.into_iter().map(|(id,selected)|json!({"id":id,"selectedOptionIds":selected})).collect::<Vec<_>>()})
                }
                _ => json!({"cancelled":true}),
            }
        } else {
            let kind = match choice {
                Some(Choice::Once | Choice::Always) => "allow_once",
                Some(Choice::No | Choice::NoAndStop) => "reject_once",
                _ => "",
            };
            let selected = list(&self.options)
                .iter()
                .find(|o| o["kind"] == kind && o["optionId"].is_string() && !kind.is_empty());
            if let Some(option) = selected {
                json!({"outcome":{"outcome":"selected","optionId":option["optionId"]}})
            } else {
                json!({"outcome":{"outcome":"cancelled"}})
            }
        };
        json!({"jsonrpc":"2.0","id":self.id,"result":result})
    }
}
