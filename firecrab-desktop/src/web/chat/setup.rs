use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ai::{Agent, Availability, Desk, News, Provider, StepState, View, setup, view};
use crate::guest::Place;
use crate::host::{Host, Vm, VmState};
use crate::session::Session;
use crate::words::Words;

use super::action::Task;

#[derive(Default)]
pub(super) struct Setup {
    next_tick: Option<Instant>,
    accounts: HashMap<(String, Provider), Account>,
}

#[derive(Default)]
struct Account {
    signing_in: bool,
    login: Option<Value>,
    steps: Vec<crate::ai::Step>,
    terminal: Option<Receiver<Result<(), String>>>,
    error: Option<String>,
}

impl Setup {
    pub(super) fn before(&mut self, task: &Task) {
        match task {
            Task::Credentials { vm, provider, .. } | Task::Login { vm, provider } => {
                let account = Account {
                    signing_in: true,
                    ..Account::default()
                };
                self.accounts.insert((vm.clone(), *provider), account);
            }
            Task::AddProvider { vm, provider }
            | Task::Prepare { vm, provider }
            | Task::Update { vm, provider } => {
                self.accounts
                    .insert((vm.clone(), *provider), Account::default());
            }
            Task::Cancel { vm, provider }
            | Task::Logout { vm, provider }
            | Task::Refresh { vm, provider } => {
                self.accounts.remove(&(vm.clone(), *provider));
            }
            _ => {}
        }
    }

    pub(super) fn hear(
        &mut self,
        news: News,
        words: Words,
        host: &Arc<dyn Host>,
        place: Option<Place>,
    ) -> Option<String> {
        match news {
            News::Login {
                vm,
                provider,
                url,
                code,
            } => {
                let account = self.accounts.get_mut(&(vm, provider))?;
                if !account.signing_in && account.steps.is_empty() {
                    return None;
                }
                account.signing_in = true;
                let sample =
                    url == "https://example.com/device" && host.guests().sample_podbag().is_some();
                if !sample && !setup::valid_url(provider, &url) {
                    account.login = None;
                    return Some(words.t("ai.login.failed").into());
                }
                account.login = Some(json!({"url":url,"code":code,"sample":sample}));
            }
            News::LoginFailed {
                vm,
                provider,
                reason,
            } => {
                let key = (vm, provider);
                let account = self.accounts.get_mut(&key)?;
                if !account.signing_in && account.steps.is_empty() {
                    return None;
                }
                let message = match reason.as_str() {
                    "ai.login.timeout" => words.t("ai.login.timeout"),
                    "ai.forwarding" => words.t("ai.forwarding"),
                    _ => words.t("ai.login.failed"),
                };
                *account = Account {
                    error: Some(message.into()),
                    ..Account::default()
                };
                return Some(message.into());
            }
            News::Terminal {
                vm,
                command,
                provider,
            } => {
                let account = self.accounts.get_mut(&(vm.clone(), provider))?;
                if !account.signing_in && account.steps.is_empty() {
                    return None;
                }
                account.signing_in = true;
                account.terminal = Some(terminal(host.clone(), place?, command, words));
            }
            News::LoggedIn { vm, provider } | News::LoginStopped { vm, provider } => {
                self.accounts.remove(&(vm, provider));
            }
            News::Prepared { vm, provider, step } => {
                let account = self.accounts.get_mut(&(vm, provider))?;
                if account.signing_in {
                    return None;
                }
                if let Some(row) = account.steps.iter_mut().find(|s| s.id == step.id) {
                    *row = step;
                } else {
                    account.steps.push(step);
                }
            }
            News::AiNeedsOn { vm } => self.accounts.retain(|(id, _), _| *id != vm),
            News::Problem(key) => return Some(words.t(key).into()),
            News::Program(message) => return Some(message),
            _ => {}
        }
        None
    }

    pub(super) fn tick(&mut self, session: &mut Session) -> bool {
        let count = self.accounts.len();
        let now = Instant::now();
        let mut changed = self.next_tick.is_none_or(|t| now >= t)
            && self
                .accounts
                .values()
                .any(|a| a.steps.iter().any(|s| s.state == StepState::Running));
        if changed {
            self.next_tick = Some(now + Duration::from_secs(1));
        }
        self.accounts.retain(|(vm, _), account| {
            if session.vm(vm).is_some_and(|v| v.state.turning_on()) {
                return true;
            }
            if session.vm(vm).is_none_or(|v| v.state != VmState::Running) {
                return false;
            }
            if let Some(terminal) = &account.terminal {
                let result = match terminal.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) => {
                        Err(session.words.t("ai.login.failed").into())
                    }
                };
                account.terminal = None;
                account.error = result.err();
                changed = true;
            }
            true
        });
        changed || count != self.accounts.len()
    }

    pub(super) fn agents(&mut self, desk: &mut Desk, vm: &Vm, words: Words) -> Value {
        let agents = desk.account_rows(&vm.id);
        let mut rows = Vec::new();
        let providers = match &agents {
            View::Ready(rows) => rows.iter().map(|a| a.provider).collect::<Vec<_>>(),
            _ => Provider::ALL.to_vec(),
        };
        for provider in providers {
            let key = (vm.id.clone(), provider);
            let agent = match &agents {
                View::Ready(all) => all.iter().find(|a| a.provider == provider),
                _ => None,
            };
            let mut row = status(vm, agent, &agents, words);
            row["gauges"] = json!([]);
            if vm.state == VmState::Running
                && agent.is_some_and(|a| matches!(a.state, Availability::Ready(_)))
            {
                if self.accounts.get(&key).is_some_and(|a| a.signing_in) {
                    self.accounts.remove(&key);
                }
                let choices = desk.models(&vm.id, provider);
                if matches!(choices, View::Failed(_)) {
                    row["modelsFailed"] = json!(words.t("ai.models_failed"));
                }
                row["modelsReady"] = matches!(choices, View::Ready(_)).into();
                if let View::Ready(models) = choices {
                    row["defaultModel"] = view::active_model(&models, None, None, words).into();
                    row["models"]=Value::Array(models.into_iter().map(|model|
                        json!({"id":model.id,"name":view::detail(&model.name),"standard":model.standard,"efforts":model.efforts})).collect());
                }
                let usage = desk.account_usage(&vm.id, provider);
                if let Some(Availability::Ready(version)) = agent.map(|a| &a.state) {
                    row["details"] = view::account_details(version, usage, words).into();
                }
                row["gauges"] = limits(desk, &vm.id, provider, words);
            }
            row["rejected"] = json!(desk.rejected_key(&vm.id, provider));
            row["provider"] = json!(provider);
            let entry = provider.entry();
            row["mark"] = json!(entry.mark);
            row["name"] = json!(provider.title(words));
            row["number"] = json!(provider.number());
            row["id"] = json!(provider.id());
            row["email"] = json!(agent.and_then(|a| a.email.as_ref()));
            row["extra"] = json!(!Provider::ALL[..10].contains(&provider.first()));
            row["method"] = json!(format!("{:?}", entry.sign_in));
            row["how"] = json!(entry.sign_in.label(words));
            row["keys"] = json!(entry.keys);
            row["region"] = json!(entry.ids.len() == 4 || provider.first() == Provider::Kimi);
            row["plan"] = json!(entry.ids.len() == 4);
            row["silent"] = json!(provider.program().silent);
            row["waiting"] =
                json!(desk.busy_signing_in(&vm.id, provider) || desk.preparing(&vm.id, provider));
            if desk.code_state(&vm.id, provider) == Some(crate::ai::CodeState::Rejected) {
                row["badCode"] = json!(words.t("ai.bad_code"));
            }
            if let Some(install) = setup::install(provider) {
                row["install"] = json!({
                    "program":install.program, "version":install.version, "size":install.size,
                    "host":install.host, "url":install.url
                });
                row["terms"] = install.terms.into();
            }
            if let Some(account) = self.accounts.get(&key) {
                row["login"] = account.login.clone().unwrap_or_default();
                row["signingIn"] = account.signing_in.into();
                row["error"] = account.error.clone().into();
                row["progress"] = Value::Array(
                    account
                        .steps
                        .iter()
                        .map(|step| {
                            let line = view::line(step, words);
                            json!({"label":line.label,"state":step.state,"took":line.took,
                                "meter":step.download_line(words)})
                        })
                        .collect(),
                );
            }
            rows.push(row);
        }
        Value::Array(rows)
    }
}

fn terminal(
    host: Arc<dyn Host>,
    vm: Place,
    line: String,
    words: Words,
) -> Receiver<Result<(), String>> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let result = if host.guests().sample_podbag().is_some() {
            Ok(())
        } else {
            setup::open_sign_in(host.as_ref(), &vm, &line, words)
        };
        let _ = send.send(result);
    });
    receive
}

fn status(vm: &Vm, agent: Option<&Agent>, agents: &View<Vec<Agent>>, words: Words) -> Value {
    let (state, label, tone) = if vm.state != VmState::Running {
        (
            "Off",
            agent.map_or_else(
                || words.t(crate::ai::AGENT_OFF).into(),
                |a| view::offline(a, words),
            ),
            view::Tone::Quiet,
        )
    } else if let Some(agent) = agent {
        let (label, tone) = view::agent(agent, words);
        let state = match agent.state {
            Availability::Ready(_) => "Ready",
            Availability::Unsupported => "Unsupported",
            Availability::Old => "Old",
            Availability::NoLogin => "NoLogin",
            Availability::Missing => "Missing",
            Availability::Unchecked => "Unchecked",
        };
        (state, label, tone)
    } else if let View::Failed(error) = agents {
        ("Failed", error.clone(), view::Tone::Bad)
    } else {
        (
            "Loading",
            words.t("guest.checking").into(),
            view::Tone::Quiet,
        )
    };
    let version = agent.and_then(|a| match &a.state {
        Availability::Ready(version) => Some(version),
        _ => None,
    });
    json!({"state":state,"label":label,"tone":format!("{tone:?}"),"version":version,
        "models":[],"login":null,"progress":[],"signingIn":false})
}

fn limits(desk: &Desk, vm: &str, provider: Provider, words: Words) -> Value {
    let usage = desk.account_usage(vm, provider);
    let Some(usage) = usage else {
        return json!([]);
    };
    let gauges = view::account_limits(usage, words);
    Value::Array(
        gauges
            .into_iter()
            .map(|g| {
                json!({
                    "label":g.label, "value":g.value, "percent":g.percent,
                    "reset":g.reset, "tone":format!("{:?}",g.tone)
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{Mock, vm};
    use std::time::SystemTime;

    #[test]
    fn only_an_active_sign_in_can_receive_an_address_and_cancel_clears_it() {
        let host: Arc<dyn Host> = Arc::new(Mock::sample());
        let mut setup = Setup::default();
        let mut desk = Desk::sample(false);
        let dev = vm("3", "web-test", "fedora", VmState::Running);
        let login = |url: &str| News::Login {
            vm: dev.id.clone(),
            provider: Provider::Codex,
            url: url.into(),
            code: None,
        };
        let show = |setup: &mut Setup, desk: &mut Desk| {
            setup.agents(desk, &dev, Words::EN)[0]["login"]["url"].is_string()
        };
        let url = "https://openai.com/";
        setup.hear(login(url), Words::EN, &host, None);
        assert!(!show(&mut setup, &mut desk));
        setup.before(&Task::Login {
            vm: dev.id.clone(),
            provider: Provider::Codex,
        });
        assert!(
            setup
                .hear(login("https://openai.com.invalid/"), Words::EN, &host, None)
                .is_some()
        );
        assert!(!show(&mut setup, &mut desk));
        setup.hear(login(url), Words::EN, &host, None);
        assert!(show(&mut setup, &mut desk));
        setup.before(&Task::Cancel {
            vm: dev.id.clone(),
            provider: Provider::Codex,
        });
        setup.hear(login(url), Words::EN, &host, None);
        assert!(!show(&mut setup, &mut desk));
    }

    #[test]
    fn a_quiet_login_stop_clears_the_browser_indicator() {
        let host: Arc<dyn Host> = Arc::new(Mock::sample());
        let mut setup = Setup::default();
        let vm = "3".to_owned();
        let provider = Provider::Claude;
        setup.before(&Task::Login {
            vm: vm.clone(),
            provider,
        });
        assert!(setup.accounts[&(vm.clone(), provider)].signing_in);
        assert!(
            setup
                .hear(News::LoginStopped { vm, provider }, Words::EN, &host, None)
                .is_none()
        );
        assert!(setup.accounts.is_empty());
    }

    #[test]
    fn sign_in_timeouts_use_the_language_of_the_page() {
        let host: Arc<dyn Host> = Arc::new(Mock::sample());
        let mut setup = Setup::default();
        let vm = "3".to_owned();
        let provider = Provider::Codex;
        setup.before(&Task::Login {
            vm: vm.clone(),
            provider,
        });
        let failed = News::LoginFailed {
            vm,
            provider,
            reason: "ai.login.timeout".into(),
        };
        assert_eq!(
            setup.hear(failed, Words::KO, &host, None).as_deref(),
            Some(Words::KO.t("ai.login.timeout"))
        );
        assert_eq!(
            setup.accounts[&("3".into(), provider)].error.as_deref(),
            Some(Words::KO.t("ai.login.timeout"))
        );
        setup.before(&Task::Refresh {
            vm: "3".into(),
            provider,
        });
        assert!(setup.accounts.is_empty());
    }

    #[test]
    fn both_sample_modes_keep_terminal_sign_in_on_the_page() {
        for mock in [Mock::interactive(), Mock::sample()] {
            let host = Arc::new(mock);
            let result = terminal(host.clone(), Place::default(), String::new(), Words::EN);
            assert!(result.recv().unwrap().is_ok());
            assert!(host.asked().is_empty());
        }
    }

    #[test]
    fn an_unchecked_account_is_distinct_from_a_failed_discovery_and_a_stopped_sandbox() {
        let mut sandbox = vm("1", "dev", "ubuntu", VmState::Running);
        let account = Agent {
            provider: Provider::Codex,
            known: SystemTime::UNIX_EPOCH,
            path: None,
            state: Availability::Unchecked,
            email: None,
        };
        let row = status(&sandbox, Some(&account), &View::Ready(vec![]), Words::EN);
        assert_eq!(row["state"], "Unchecked");
        assert_eq!(row["label"], Words::EN.t("ai.accounts.unchecked"));
        let failure = View::Failed("unreachable".into());
        assert_eq!(
            status(&sandbox, None, &failure, Words::EN)["state"],
            "Failed"
        );
        sandbox.state = VmState::Stopped;
        let row = status(&sandbox, None, &View::Off, Words::EN);
        assert_eq!(row["state"], "Off");
        assert_eq!(row["label"], Words::EN.t(crate::ai::AGENT_OFF));
    }

    #[test]
    fn each_install_step_updates_its_own_row_and_disappears_on_cancel() {
        let host: Arc<dyn Host> = Arc::new(Mock::sample());
        let mut setup = Setup::default();
        let mut desk = Desk::sample(false);
        let dev = vm("1", "dev", "ubuntu", VmState::Running);
        let provider = Provider::Claude;
        setup.before(&Task::Prepare {
            vm: dev.id.clone(),
            provider,
        });
        for (id, state) in [
            ("check", StepState::Running),
            ("check", StepState::Done),
            ("download", StepState::Running),
        ] {
            use crate::ai::{SetupPhase, What};
            let phase = if id == "check" {
                SetupPhase::Check
            } else {
                SetupPhase::Download
            };
            let mut step = crate::ai::Step::new(id, What::Setup(phase));
            step.at = SystemTime::now() - std::time::Duration::from_secs(5);
            step.state = state;
            let news = News::Prepared {
                vm: dev.id.clone(),
                provider,
                step,
            };
            setup.hear(news, Words::EN, &host, None);
        }
        let agents = setup.agents(&mut desk, &dev, Words::EN);
        let progress = agents[1]["progress"].as_array().unwrap();
        assert_eq!(progress.len(), 2);
        assert_eq!(progress[0]["state"], "Done");
        assert_eq!(progress[1]["label"], Words::EN.t("ai.install.download"));
        assert!(progress[1]["took"].is_string());
        setup.before(&Task::Cancel {
            vm: dev.id.clone(),
            provider,
        });
        let agents = setup.agents(&mut desk, &dev, Words::EN);
        assert!(agents[1]["progress"].as_array().unwrap().is_empty());
    }
}
