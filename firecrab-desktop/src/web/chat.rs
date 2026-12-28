//! The desk is shared by tabs. A tab asks separately for the transcript it has open.

mod action;
mod items;
mod setup;

use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::{State, lock};
use crate::ai::{self, Head, Item, Phase, Preset, Reach, Rights, Shown, view};
use crate::session::{News, Session};
use crate::words::Words;

#[derive(Default)]
pub(super) struct Chats {
    setup: setup::Setup,
    replies: std::sync::Arc<Mutex<items::Replies>>,
}

pub(super) fn request(state: &Mutex<State>, body: &[u8], until: Instant) -> Result<Value, u16> {
    let mut data: Value = serde_json::from_slice(body).map_err(|_| 400_u16)?;
    if data["op"] == "items" {
        data.as_object_mut().ok_or(400_u16)?.remove("op");
        let read = serde_json::from_value(data).map_err(|_| 400_u16)?;
        return items::page(state, read, until);
    }
    let task = serde_json::from_value(data).map_err(|_| 400_u16)?;
    let mut state = lock(state);
    if Instant::now() >= until {
        return Err(503);
    }
    if matches!(task, action::Task::Find { .. }) {
        return action::run(&mut state.session, task).map(|(hits, _)| hits);
    }
    task.check(&state.session)?;
    let running = match &task {
        action::Task::Login { vm, provider } => state
            .session
            .ai
            .as_ref()
            .is_some_and(|d| d.busy_signing_in(vm, *provider)),
        action::Task::Credentials {
            vm,
            provider,
            value,
            ..
        } if value.is_empty() => state
            .session
            .ai
            .as_ref()
            .is_some_and(|d| d.busy_signing_in(vm, *provider)),
        action::Task::AddProvider { vm, provider }
        | action::Task::Prepare { vm, provider }
        | action::Task::Update { vm, provider } => state
            .session
            .ai
            .as_ref()
            .is_some_and(|desk| desk.preparing(vm, *provider)),
        _ => false,
    };
    if !running {
        state.chat.setup.before(&task);
    }
    let (answer, news) = action::run(&mut state.session, task)?;
    state.terms.opened = None;
    for event in news {
        if let ai::News::AiNeedsOn { vm } = &event
            && state.session.vm(vm).is_some_and(|v| v.state.turning_on())
        {
            continue;
        }
        state.chat_news(event);
    }
    let mut answer = answer;
    if let Some((vm, id)) = state.terms.opened.take()
        && let Some(fields) = answer.as_object_mut()
    {
        fields.insert("terminal".into(), json!({"vm":vm,"id":id}));
    }
    state.publish();
    Ok(answer)
}

impl State {
    pub(super) fn chat_frame(&mut self) {
        let (changed, events) = self.session.ai_frame(Instant::now());
        self.screen_frame(Instant::now());
        let setup = self.chat.setup.tick(&mut self.session);
        if !changed && !setup && events.is_empty() {
            return;
        }
        for event in events {
            if let News::Ai(news) = event {
                self.chat_news(news);
            }
        }
        self.publish();
    }

    pub(super) fn sign_in_window(&mut self, vm: String) -> Result<Value, u16> {
        let sandbox = self.session.vm(&vm).ok_or(409_u16)?;
        if sandbox.state != crate::host::VmState::Running || self.session.terminals.ready() {
            return Err(409);
        }
        let (_, provider) = self
            .terms
            .login
            .take_if(|(id, _)| *id == vm)
            .ok_or(409_u16)?;
        let line = ai::setup::login_line(provider).ok_or(409_u16)?;
        let event = ai::News::Terminal {
            vm,
            provider,
            command: line,
        };
        if let Some(error) =
            self.chat
                .setup
                .hear(event, self.session.words, &self.host, Some(sandbox.into()))
        {
            self.say(error, true);
        }
        self.publish();
        Ok(Value::Null)
    }

    pub(super) fn chat_news(&mut self, event: ai::News) {
        match &event {
            ai::News::Terminal { vm, provider, .. } => {
                self.terminal_sign_in(vm, *provider);
                return;
            }
            ai::News::LoggedIn { vm, provider } => self.terminal_signed_in(vm, *provider),
            _ => (),
        }
        let words = self.session.words;
        if let Some(error) = self.chat.setup.hear(event, words, &self.host, None) {
            self.say(error, true);
        }
    }
}

impl Chats {
    pub(super) fn view(&mut self, session: &mut Session) -> Value {
        let w = session.words;
        let Some(snapshot) = session.snapshot() else {
            return Value::Null;
        };
        let vms = snapshot.vms.clone();
        let Some(desk) = session.ai.as_mut() else {
            return Value::Null;
        };
        let mut by_vm = json!({});
        let mut active = 0;
        for vm in vms {
            let agents = self.setup.agents(desk, &vm, w);
            let heads: Vec<_> = desk
                .chats(&vm.id)
                .iter()
                .map(|head| {
                    let shown = desk.shown(&head.chat);
                    if head.phase.running() && head.asks == 0 {
                        active += 1;
                    }
                    summary(head, shown, &vm.name, desk.revision(head.chat.clone()), w)
                })
                .collect();
            let mut data = json!({"heads":heads,"agents":agents,"rights":rights(desk.rights(&vm.id),w),"screenInstalled":desk.screens.installed(&vm.id),"screenKept":desk.screens.kept(&vm.id,w)});
            if let Some(removal) = desk.screens.removal(&vm.id, w) {
                use crate::ai::screen::Removal;
                match removal {
                    Removal::Running => data["screenRemoving"] = true.into(),
                    Removal::Waiting => {
                        data["screenRemoving"] = true.into();
                        data["screenWaiting"] = w.t("screen.package_busy").into();
                    }
                    Removal::Refused(key) => {
                        data["screenRefused"] = true.into();
                        data["screenRemovalError"] = w.t(key).into();
                    }
                    Removal::Failed(message) => data["screenRemovalError"] = message.into(),
                }
            }
            by_vm[&vm.id] = data;
        }
        let waiting = desk.waiting() as u64;
        let running = desk.quit().len() as u64;
        json!({"vms":by_vm,"waiting":waiting,"running":running,
            "confirm":w.count("ai.all.confirm", running),
            "waitingLabel":w.count("ai.all.waiting",waiting),"activeLabel":w.count("ai.all.active",active)})
    }
}

fn rights(rights: Rights, w: Words) -> Value {
    let preset = rights.preset();
    let (label, about) = view::preset(preset, w);
    let presets = [Preset::LookOnly, Preset::Ask, Preset::Approve, Preset::All].map(|p| {
        let (label, about) = view::preset(Some(p), w);
        json!({"preset":p,"label":label,"about":about})
    });
    let rows = Reach::ALL.map(|reach| {
        let (name, about) = view::reach(reach, w);
        let rules =
            view::rules(reach).map(|rule| json!({"rule":rule,"label":view::rule_of(reach,rule,w)}));
        json!({"reach":reach,"name":name,"about":about,"rule":rights[reach],"rules":rules})
    });
    json!({"preset":preset,"label":label,"about":about,"presets":presets,"rows":rows})
}

fn summary(head: &Head, shown: Option<&Shown>, vm: &str, revision: u64, w: Words) -> Value {
    let row = view::row(head, shown, w);
    let phase = match &head.phase {
        Phase::Ended(_) => json!("Ended"),
        phase => json!(phase),
    };
    let priority = head.phase.running() || head.asks > 0;
    let mut value = json!({"id":head.chat,"vm":head.vm,"provider":head.provider,"title":row.title,
        "activity":format!("{:?}",view::activity(head,shown)),
        "line":row.line,"tone":format!("{:?}",row.tone),"phase":phase,"running":head.phase.running(),
        "priority":priority,"asks":head.asks,"folder":head.folder,"model":head.model,"modelName":head.model.as_deref().map(|id|view::model_name(&[],Some(id),w)),"effort":head.effort,"revision":revision,
        "questions":[],"last":[],"count":0,"waiting":[],"loaded":shown.is_some()});
    let Some(s) = shown else { return value };
    if s.running_model.is_some() {
        value["runningModel"] = json!(view::active_model(
            &[],
            head.model.as_deref(),
            s.running_model.as_deref(),
            w
        ));
    }
    let questions: Vec<_> = s
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let Item::Ask(a) = item else { return None };
            if a.state != ai::AskState::Open {
                return None;
            }
            let mut card = items::card(a, vm, w);
            let mut step = ai::Step::new(&a.id, a.what.clone());
            step.state = ai::StepState::Waiting;
            step.reach = a.reach;
            card["key"] = index.into();
            card["step"] = items::step(&step, w, true);
            Some(card)
        })
        .collect();
    if let Some(usage) = &s.usage {
        let counts = ai::Usage {
            limits: vec![],
            ..usage.clone()
        };
        value["usage"] = view::gauges(&counts, std::time::SystemTime::now(), w)
            .into_iter()
            .map(|g| json!({"label":g.label,"value":g.value}))
            .collect();
    }
    let last: Vec<_> = s
        .items
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(index, i)| match i {
            Item::Step(step) => {
                let mut value = items::step(step, w, false);
                value["index"] = index.into();
                Some(value)
            }
            _ => None,
        })
        .take(3)
        .collect();
    value["status"] = view::status(s, head.provider, w).into();
    value["waiting"] = json!(s.waiting);
    value["unsent"] = s.unsent.into();
    value["unsaved"] = s.unsaved.into();
    value["canAdd"] = (!s.unsent && s.phase.running() && s.following.is_none()).into();
    value["following"] = json!(s.following);
    value["count"] = s.items.len().into();
    value["questions"] = Value::Array(questions);
    value["last"] = Value::Array(last);
    if let Some(what) = &s.touching {
        let mut target = items::target(what);
        if target.is_object() {
            target["label"] = row.line.into();
            value["touching"] = target;
        }
    }
    if let Phase::Ended(how) = &head.phase {
        let key = if *how == ai::EndOf::Done {
            "ai.notice.done"
        } else {
            "ai.notice.stop"
        };
        value["notice"] = w.fill(key, &[("vm", vm)]).into();
    }
    let mut display = head.clone();
    display.vm = vm.to_owned();
    if let Some(end) = view::end(s, &display, w) {
        value["end"] = json!({"text":end.text,"detail":end.detail,
            "help":end.help.map(|h|format!("{h:?}")),"label":end.help.map(|h|h.label(w))});
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{ChatId, EndOf, NewChat, Note, Provider};
    use std::time::SystemTime;

    #[test]
    fn stopping_a_sandbox_exiting_a_program_and_losing_a_connection_offer_different_help() {
        let mut head = Head::new(
            "1",
            ChatId::new().unwrap(),
            &NewChat::new(Provider::Codex, "x"),
            SystemTime::UNIX_EPOCH,
        );
        head.title = "<script>".repeat(1250);
        head.phase = Phase::Ended(EndOf::Lost);
        for w in [Words::EN, Words::KO] {
            let mut reasons = std::collections::HashSet::new();
            for (note, help) in [
                (Note::Off, "TurnOn"),
                (Note::Exited(Some(2)), "Restart"),
                (Note::Lost, "Reconnect"),
            ] {
                let shown = Shown {
                    items: vec![Item::Note(note)],
                    phase: head.phase.clone(),
                    ..Default::default()
                };
                let value = summary(&head, Some(&shown), "dev", 1, w);
                assert!(value["title"].as_str().unwrap().len() < 200);
                assert_eq!(value["end"]["help"], help);
                assert!(!value["end"]["label"].as_str().unwrap().is_empty());
                assert!(reasons.insert(value["end"]["text"].as_str().unwrap().to_owned()));
            }
        }
    }
}
