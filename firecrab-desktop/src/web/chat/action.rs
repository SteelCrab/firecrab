use std::collections::HashSet;
use std::ops::Range;
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai::{
    Availability, ChatId, Choice, Desk, NewChat, News, Preset, Provider, Reach, Rule, Shown, View,
};
use crate::session::Session;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::web) enum Task {
    Start {
        vm: String,
        provider: Provider,
        folder: String,
        text: String,
        model: Option<String>,
        effort: Option<String>,
    },
    Open {
        vm: String,
        chat: ChatId,
    },
    Say {
        chat: ChatId,
        text: String,
    },
    Answer {
        chat: ChatId,
        ask: String,
        key: usize,
        choice: Answer,
    },
    Stop {
        chat: ChatId,
    },
    Forget {
        chat: ChatId,
    },
    SendWaiting {
        chat: ChatId,
        expected: String,
    },
    Add {
        chat: ChatId,
        index: usize,
        expected: String,
    },
    RemoveWaiting {
        chat: ChatId,
        index: usize,
        expected: String,
    },
    Rename {
        chat: ChatId,
        title: String,
    },
    Scope {
        vm: String,
    },
    Rights {
        vm: String,
        preset: Option<Preset>,
        reach: Option<Reach>,
        rule: Option<Rule>,
    },
    StopAll {
        chats: Vec<ChatId>,
    },
    Prepare {
        vm: String,
        provider: Provider,
    },
    RefreshAccounts {
        vm: String,
    },
    RefreshModels {
        vm: String,
        provider: Provider,
    },
    LocalAddresses {
        vm: String,
    },
    AddProvider {
        vm: String,
        provider: Provider,
    },
    Another {
        vm: String,
        provider: Provider,
    },
    Credentials {
        vm: String,
        provider: Provider,
        value: String,
        china: bool,
        api: bool,
    },
    PreviewModel {
        vm: String,
        provider: Provider,
        model: String,
    },
    SelectModel {
        chat: ChatId,
        model: String,
        effort: Option<String>,
    },
    Login {
        vm: String,
        provider: Provider,
    },
    Logout {
        vm: String,
        provider: Provider,
    },
    Update {
        vm: String,
        provider: Provider,
    },
    Refresh {
        vm: String,
        provider: Provider,
    },
    Cancel {
        vm: String,
        provider: Provider,
    },
    Find {
        query: String,
    },
}

impl Task {
    pub(super) fn check(&self, session: &Session) -> Result<(), u16> {
        use Task::*;
        let vm = match self {
            Start { vm, .. }
            | Prepare { vm, .. }
            | PreviewModel { vm, .. }
            | RefreshAccounts { vm }
            | RefreshModels { vm, .. }
            | LocalAddresses { vm }
            | AddProvider { vm, .. }
            | Another { vm, .. }
            | Credentials { vm, .. }
            | Login { vm, .. }
            | Logout { vm, .. }
            | Update { vm, .. }
            | Refresh { vm, .. }
            | Cancel { vm, .. } => vm,
            Open { vm, .. } | Scope { vm } | Rights { vm, .. } => vm,
            Rename { chat, .. } | Forget { chat } => {
                let desk = session.ai.as_ref().ok_or(503_u16)?;
                if session.snapshot().is_some_and(|snapshot| {
                    snapshot
                        .vms
                        .iter()
                        .any(|vm| desk.chats(&vm.id).iter().any(|head| head.chat == *chat))
                }) || desk.deleted().any(|head| head.chat == *chat)
                {
                    return Ok(());
                }
                return Err(409);
            }
            _ => return Ok(()),
        };
        session.vm(vm).map(|_| ()).ok_or(409)
    }
}

fn local<'a>(desk: &'a Desk, chat: &ChatId) -> Result<&'a Shown, u16> {
    desk.shown(chat)
        .filter(|s| s.following.is_none())
        .ok_or(409)
}

fn start(desk: &mut Desk, vm: &str, mut new: NewChat) -> Result<(Value, Vec<News>), u16> {
    if new.first.trim().is_empty() || !new.folder.starts_with('/') || new.folder.contains('\0') {
        return Err(400);
    }
    if new.provider.own()
        && let View::Ready(rows) = desk.account_rows(vm)
        && !rows
            .iter()
            .any(|a| a.provider == new.provider && matches!(a.state, Availability::Ready(_)))
    {
        return Err(400);
    }
    if (new.model.is_some() || new.effort.is_some())
        && let View::Ready(models) = desk.models(vm, new.provider)
    {
        let model = crate::ai::Model::selected(&models, new.model.as_deref());
        if model.is_none() {
            new.model = None;
        }
        if let Some(effort) = &new.effort
            && model.as_ref().is_none_or(|m| !m.efforts.contains(effort))
        {
            new.effort = None;
        }
    }
    let previous = desk.chats(vm).first().map(|head| head.chat.clone());
    let news = desk.start(vm, new);
    let chat = desk
        .chats(vm)
        .first()
        .filter(|head| Some(&head.chat) != previous.as_ref());
    let result = chat.map_or_else(|| json!({}), |head| json!({"chat":head.chat}));
    Ok((result, news))
}

#[derive(Deserialize)]
pub(in crate::web) enum Answer {
    Once,
    Always,
    No,
    NoAndStop,
    Told(Vec<(String, Vec<Selection>)>),
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(in crate::web) enum Selection {
    Index(usize),
    Free(String),
}

impl Answer {
    fn choice(self, what: &crate::ai::What) -> Option<Choice> {
        Some(match self {
            Self::Once => Choice::Once,
            Self::Always => Choice::Always,
            Self::No => Choice::No,
            Self::NoAndStop => Choice::NoAndStop,
            Self::Told(answers) => {
                let crate::ai::What::Question(queries) = what else {
                    return None;
                };
                let mut told = Vec::new();
                for (id, selections) in answers {
                    let q = queries.iter().find(|q| q.id == id)?;
                    let mut values = Vec::new();
                    for item in selections {
                        values.push(match item {
                            Selection::Index(i) => q.options.get(i)?.0.clone(),
                            Selection::Free(value) if q.free => value,
                            _ => return None,
                        });
                    }
                    told.push((id, values));
                }
                Choice::Told(told)
            }
        })
    }
}

fn answer(
    desk: &mut Desk,
    chat: &ChatId,
    ask: &str,
    key: usize,
    choice: Answer,
) -> Result<Vec<News>, u16> {
    let Some(crate::ai::Item::Ask(open)) = local(desk, chat)?.items.get(key) else {
        return Err(409);
    };
    if open.id != ask || open.state != crate::ai::AskState::Open {
        return Err(409);
    }
    let choice = choice.choice(&open.what).ok_or(409_u16)?;
    let news = desk.answer(chat, ask, choice);
    // Desk validates offered choices, including each answer to a multi-part question.
    if local(desk, chat)?.asks().any(|q| q.id == ask) {
        return Err(409);
    }
    Ok(news)
}

fn queue(
    desk: &mut Desk,
    chat: &ChatId,
    index: usize,
    expected: &str,
    add: bool,
) -> Result<Vec<News>, u16> {
    let waiting = &local(desk, chat)?.waiting;
    if waiting.get(index).is_none_or(|text| text != expected) {
        return Err(409);
    }
    let count = waiting.len();
    let news = if add {
        desk.add(chat, index)
    } else {
        desk.remove_waiting(chat, index)
    };
    if local(desk, chat)?.waiting.len() == count {
        return Err(409);
    }
    Ok(news)
}

fn stop_all(desk: &mut Desk, chats: Vec<ChatId>) -> Result<Vec<News>, u16> {
    let mut running: HashSet<_> = desk.quit().into_iter().collect();
    if chats.is_empty() || !chats.iter().all(|chat| running.remove(chat)) {
        return Err(409);
    }
    Ok(chats.iter().flat_map(|id| desk.stop(id)).collect())
}

fn spans(text: &str, ranges: &[Range<usize>]) -> Vec<Value> {
    let mut parts = vec![];
    let mut at = 0;
    for range in ranges {
        let (Some(before), Some(matched)) = (text.get(at..range.start), text.get(range.clone()))
        else {
            continue;
        };
        if !before.is_empty() {
            parts.push(json!({"text":before}));
        }
        parts.push(json!({"text":matched,"matched":true}));
        at = range.end;
    }
    if at < text.len() {
        parts.push(json!({"text":&text[at..]}));
    }
    parts
}

fn find(desk: &Desk, query: &str, words: crate::words::Words) -> Value {
    let now = SystemTime::now();
    let hits = desk
        .find(query, 40)
        .into_iter()
        .map(|hit| {
            json!({
                "vm":hit.head.vm, "chat":hit.head.chat,
                "title":spans(&hit.head.title, &hit.title_ranges),
                "piece":spans(&hit.piece, &hit.ranges),
                "when":crate::commands::search::hit_time(&hit,now,words),
            })
        })
        .collect::<Vec<_>>();
    json!({"hits":hits})
}

pub(super) fn run(session: &mut Session, task: Task) -> Result<(Value, Vec<News>), u16> {
    use crate::session::AccountAction;
    use Task::*;
    let desk = session.ai.as_mut().ok_or(503_u16)?;
    let mut result = json!({});
    let news = match task {
        Start {
            vm,
            provider,
            folder,
            text,
            model,
            effort,
        } => {
            let mut new = NewChat::new(provider, text);
            new.folder = folder;
            new.model = model;
            new.effort = effort;
            let (answer, news) = start(desk, &vm, new)?;
            result = answer;
            news
        }
        Open { vm, chat } => {
            if !desk.chats(&vm).iter().any(|head| head.chat == chat) {
                return Err(409);
            }
            desk.open(&vm, &chat)
        }
        Say { chat, text } => {
            if text.trim().is_empty() {
                return Err(400);
            }
            local(desk, &chat)?;
            desk.say(&chat, &text)
        }
        Answer {
            chat,
            ask,
            key,
            choice,
        } => answer(desk, &chat, &ask, key, choice)?,
        Stop { chat } if local(desk, &chat)?.phase.running() => desk.stop(&chat),
        Stop { .. } => return Err(409),
        StopAll { chats } => stop_all(desk, chats)?,
        Add {
            chat,
            index,
            expected,
        } => queue(desk, &chat, index, &expected, true)?,
        RemoveWaiting {
            chat,
            index,
            expected,
        } => queue(desk, &chat, index, &expected, false)?,
        SendWaiting { chat, expected } => {
            let shown = local(desk, &chat)?;
            if shown.phase.running() || shown.waiting.first() != Some(&expected) {
                return Err(409);
            }
            desk.send_waiting(&chat)
        }
        Rename { chat, title } => {
            if title.trim().is_empty() {
                return Err(400);
            }
            if desk.shown(&chat).is_some_and(|s| s.following.is_some()) {
                return Err(409);
            }
            desk.rename(&chat, &title)
        }
        Forget { chat } => {
            if desk
                .shown(&chat)
                .is_some_and(|s| s.phase.running() || s.following.is_some())
            {
                return Err(409);
            }
            desk.forget(&chat)
        }
        Scope { vm } => {
            session.screen_in_scope(&vm);
            Vec::new()
        }
        Rights {
            vm,
            preset,
            reach,
            rule,
        } => {
            let table = match (preset, reach, rule) {
                (Some(preset), None, None) => preset.rights(),
                (None, Some(reach), Some(rule)) => {
                    let mut table = desk.rights(&vm);
                    table[reach] = rule;
                    table
                }
                _ => return Err(400),
            };
            desk.set_rights(&vm, table)
        }
        Prepare { vm, provider } | Update { vm, provider } => {
            session.account_action(&vm, provider, AccountAction::Install)
        }
        PreviewModel {
            vm,
            provider,
            model,
        } => {
            desk.preview_model(&vm, provider, &model);
            vec![]
        }
        RefreshAccounts { vm } => {
            if let View::Ready(rows) = desk.accounts(&vm)
                && rows.iter().any(|a| a.state == Availability::Unchecked)
            {
                desk.refresh_agents(&vm)
            } else {
                vec![]
            }
        }
        RefreshModels { vm, provider } => {
            desk.refresh_models(&vm, provider);
            vec![]
        }
        LocalAddresses { .. } => {
            result["addresses"] = json!(desk.local_addresses());
            vec![]
        }
        AddProvider { vm, provider } => desk.add_provider(&vm, provider),
        Another { vm, provider } => {
            let next = desk.another(&vm, provider).ok_or(409_u16)?;
            result["provider"] = json!(next);
            vec![]
        }
        Credentials {
            vm,
            provider,
            value,
            china,
            api,
        } => desk.sign_in(
            &vm,
            provider,
            crate::ai::setup::Credentials { value, china, api },
        ),
        SelectModel {
            chat,
            model,
            effort,
        } => {
            local(desk, &chat)?;
            if model.is_empty()
                || model.len() > 2048
                || effort.as_ref().is_some_and(|s| s.len() > 256)
            {
                return Err(400);
            }
            desk.select_model(&chat, Some(model), effort)
        }
        Login { vm, provider } => session.account_action(&vm, provider, AccountAction::Login),
        Logout { vm, provider } => session.account_action(&vm, provider, AccountAction::Logout),
        Refresh { vm, provider } => {
            if let View::Ready(rows) = desk.agents(&vm)
                && rows
                    .iter()
                    .any(|a| a.provider == provider && matches!(a.state, Availability::Ready(_)))
            {
                desk.refresh_models(&vm, provider);
            }
            desk.refresh_agents(&vm)
        }
        Cancel { vm, provider } => session.account_action(&vm, provider, AccountAction::Cancel),
        Find { query } => return Ok((find(desk, &query, session.words), Vec::new())),
    };
    for notice in &news {
        match notice {
            News::AiNeedsOn { .. } => result = json!({"needsOn":true}),
            News::Problem(key) => result = json!({"error":session.words.t(key)}),
            News::Program(text) => result = json!({"error":text}),
            _ => {}
        }
    }
    Ok((result, news))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_keeps_the_original_label_when_it_is_displayed_on_one_line() {
        let label = "예\n(권장)\u{200f}";
        let what = crate::ai::What::Question(vec![crate::ai::Query {
            id: "q".into(),
            options: vec![(label.into(), String::new())],
            ..Default::default()
        }]);
        let read = |v| {
            serde_json::from_value::<Answer>(json!({"Told":[["q",[v]]]}))
                .unwrap()
                .choice(&what)
        };
        assert!(matches!(read(json!(0)),Some(Choice::Told(rows)) if rows[0].1[0]==label));
        assert!(read(json!(1)).is_none());
        assert!(read(json!("other")).is_none());
    }

    #[test]
    fn starting_while_the_list_is_unavailable_keeps_the_model_and_level() {
        let mut d = Desk::sample(false);
        d.apply(crate::ai::Msg::Fault {
            vm: "1".into(),
            provider: Some(Provider::Codex),
            message: "failed".into(),
        });
        let mut new = NewChat::new(Provider::Codex, "hello");
        new.model = Some("chosen".into());
        new.effort = Some("high".into());
        start(&mut d, "1", new).unwrap();
        let head = &d.chats("1")[0];
        assert_eq!(head.model.as_deref(), Some("chosen"));
        assert_eq!(head.effort.as_deref(), Some("high"));
    }
}
