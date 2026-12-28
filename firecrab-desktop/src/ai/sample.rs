use super::*;
use crate::words::Words;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Page,
    Volume,
    Refused,
    Lost,
    Long,
}

pub struct Sample {
    run: Run,
    words: Words,
    queue: VecDeque<Event>,
    next: Option<Instant>,
    turn: usize,
    waiting: bool,
}
impl Sample {
    pub fn new(run: Run, korean: bool) -> Self {
        Self {
            run,
            words: if korean { Words::KO } else { Words::EN },
            queue: VecDeque::new(),
            next: None,
            turn: 0,
            waiting: false,
        }
    }
    fn text(&self, key: &'static str) -> Event {
        Event::Text {
            id: format!("{}-{key}", self.turn),
            add: self.words.t(key).into(),
        }
    }
    fn volume(&self) -> What {
        What::Command {
            line: "podbag volume rm data".into(),
            folder: "/root".into(),
        }
    }
    fn step(&mut self, what: What, state: StepState) {
        let id = format!("{}-{}", self.turn, self.queue.len());
        self.queue.push_back(Event::Step(Step::new(&id, what)));
        self.queue.push_back(Event::StepEnd {
            id,
            state,
            code: None,
            took: None,
        });
    }
    fn begin(&mut self) {
        self.turn += 1;
        self.queue.clear();
        self.queue.push_back(Event::Turn);
        let start = match self.run {
            Run::Page => "ai.sample.start",
            Run::Volume => "ai.sample.volume_start",
            Run::Refused => "ai.sample.refused_start",
            Run::Lost => "ai.sample.lost_start",
            Run::Long => "ai.sample.long_start",
        };
        self.queue.push_back(self.text(start));
        match self.run {
            Run::Page => {
                self.queue.push_back(self.text("ai.sample.file"));
                self.step(
                    What::Files(vec![Change {
                        path: "src/cart/cart.css".into(),
                        kind: Kind::Changed,
                        plus: 1,
                        minus: 1,
                        diff: Tail::from("-  bottom: 0;\n+  bottom: var(--footer);"),
                    }]),
                    StepState::Done,
                );
                self.step(
                    What::Container {
                        kind: ContainerKind::Container,
                        name: "web".into(),
                        act: "restart".into(),
                    },
                    StepState::Done,
                );
                self.queue.push_back(self.text("ai.sample.done"));
            }
            Run::Lost => {
                self.queue.push_back(Event::Step(Step::new(
                    "logs",
                    What::Command {
                        line: "podbag logs api --tail 4".into(),
                        folder: "/root".into(),
                    },
                )));
                self.queue.push_back(Event::End(EndOf::Lost));
                return;
            }
            Run::Volume => {
                self.queue.push_back(Event::Asks {
                    id: format!("volume-{}", self.turn),
                    reach: Reach::Container,
                    what: self.volume(),
                });
                return;
            }
            Run::Refused => {
                self.step(self.volume(), StepState::Refused);
                self.queue.push_back(self.text("ai.sample.refused"));
            }
            Run::Long => {
                let Event::Text { id, add } = self.text("ai.sample.long") else {
                    return;
                };
                self.queue.push_back(Event::Text {
                    id,
                    add: format!("{add}\n").repeat(20000),
                });
            }
        }
        self.queue.push_back(Event::End(EndOf::Done));
    }
    pub fn order(&mut self, order: Order) {
        match order {
            Order::Say { .. } => {
                self.begin();
                self.next = None;
            }
            Order::Answer { choice, .. } if self.waiting => {
                self.waiting = false;
                let yes = matches!(choice, Choice::Once | Choice::Always);
                self.step(
                    self.volume(),
                    if yes {
                        StepState::Done
                    } else {
                        StepState::Refused
                    },
                );
                self.queue.push_back(self.text(if yes {
                    "ai.sample.removed"
                } else {
                    "ai.sample.refused"
                }));
                self.queue
                    .push_back(Event::End(if choice == Choice::NoAndStop {
                        EndOf::Stopped
                    } else {
                        EndOf::Done
                    }));
            }
            Order::Stop => {
                self.queue.clear();
                self.waiting = false;
                self.queue.push_back(Event::End(EndOf::Stopped));
                self.next = None;
            }
            _ => {}
        }
    }
    pub fn frame(&mut self, now: Instant) -> Option<Event> {
        if self.waiting || self.next.is_some_and(|next| now < next) {
            return None;
        }
        let event = self.queue.pop_front()?;
        self.waiting = matches!(event, Event::Asks { .. });
        self.next = Some(now + Duration::from_millis(400));
        Some(event)
    }
}

impl Desk {
    pub(crate) fn examples(words: Words) -> Desk {
        let mut desk = Desk::sample(words == Words::KO);
        for vm in ["1", "2", "3"] {
            desk.agents(vm);
        }
        desk.power("2", false);
        let today = SystemTime::now();
        let yesterday = today - Duration::from_secs(86400);
        for (vm, run, provider, prompt) in [
            ("3", Run::Long, Provider::Claude, "ai.sample.long_prompt"),
            ("3", Run::Lost, Provider::Codex, "ai.sample.lost_prompt"),
            (
                "1",
                Run::Refused,
                Provider::Claude,
                "ai.sample.refused_prompt",
            ),
            (
                "1",
                Run::Volume,
                Provider::Claude,
                "ai.sample.volume_prompt",
            ),
            ("1", Run::Page, Provider::Claude, "ai.sample.page_prompt"),
        ] {
            desk.sample_run(run);
            let made = match run {
                Run::Page | Run::Volume => today,
                Run::Refused | Run::Lost | Run::Long => yesterday,
            };
            desk.start_at(vm, NewChat::new(provider, words.t(prompt)), made);
        }
        desk
    }
}

use std::collections::HashMap;
use std::time::SystemTime;

pub(super) fn models(provider: Provider) -> Models {
    let (id, name, efforts) = match provider.first() {
        Provider::Codex => (
            "gpt-6.3-astra",
            "GPT-6.3-Astra",
            &["low", "medium", "high", "xhigh"][..],
        ),
        Provider::Claude => (
            "opus",
            "Opus 5.6",
            &["low", "medium", "high", "xhigh", "max"][..],
        ),
        _ => return vec![],
    };
    vec![Model {
        id: id.into(),
        standard: true,
        name: name.into(),
        efforts: efforts.iter().map(|s| s.to_string()).collect(),
    }]
}

pub(super) fn usage(provider: Provider, at: SystemTime) -> Usage {
    let time = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let limits = if provider == Provider::Claude {
        [
            ("weekly", 10080, 20., 3 * 86400),
            ("session", 300, 11., 7200),
        ]
        .into_iter()
        .map(|(id, minutes, used, after)| Limit {
            id: id.into(),
            minutes: Some(minutes),
            used: Some(used),
            resets: Some(time + after),
        })
        .collect()
    } else {
        vec![]
    };
    Usage {
        input: Some(1240),
        output: Some(318),
        limits,
        ..Usage::default()
    }
}

pub(super) fn agents(vm: &str, at: SystemTime) -> Vec<Agent> {
    [Provider::Codex, Provider::Claude]
        .into_iter()
        .map(|provider| {
            let state = match (vm, provider) {
                ("3" | "web-test", Provider::Codex) => Availability::NoLogin,
                ("3" | "web-test", Provider::Claude) => Availability::Missing,
                _ => Availability::Ready(versions::oldest(provider).unwrap_or_default().into()),
            };
            let known = if matches!(vm, "2" | "legacy") {
                at - Duration::from_secs(86400)
            } else {
                at
            };
            Agent {
                known,
                provider,
                path: None,
                email: matches!(state, Availability::Ready(_)).then(|| "me@example.com".into()),
                state,
            }
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Login,
    Install,
    Logout,
}

pub(super) struct Pending {
    action: Action,
    start: Option<Instant>,
    step: usize,
}

pub(super) type Tasks = HashMap<(String, Provider), Pending>;

impl Pending {
    pub fn signing_in(&self) -> bool {
        matches!(self.action, Action::Login)
    }
    pub fn installing(&self) -> bool {
        matches!(self.action, Action::Install)
    }
    pub fn new(action: Action, start: Option<Instant>) -> Self {
        Self {
            action,
            start,
            step: 0,
        }
    }
    pub fn advance(
        &mut self,
        vm: &str,
        agent: &mut Agent,
        now: Instant,
        news: &mut Vec<News>,
    ) -> bool {
        let seconds = now
            .saturating_duration_since(*self.start.get_or_insert(now))
            .as_secs();
        let provider = agent.provider;
        match self.action {
            Action::Login => {
                if self.step == 0 {
                    news.push(News::Login {
                        vm: vm.into(),
                        provider,
                        url: "https://example.com/device".into(),
                        code: (provider.entry().sign_in != SignIn::Paste)
                            .then(|| "ABCD-1234".into()),
                    });
                    self.step = 1;
                }
                if seconds < 4 {
                    return false;
                }
                agent.state =
                    Availability::Ready(versions::oldest(provider).unwrap_or_default().into());
                agent.email = Some("me@example.com".into());
                news.push(News::LoggedIn {
                    vm: vm.into(),
                    provider,
                });
            }
            Action::Install => {
                while self.step < 6 && self.step as u64 <= seconds {
                    let (name, phase) = [
                        ("check", SetupPhase::Check),
                        ("download", SetupPhase::Download),
                        ("install", SetupPhase::Install),
                    ][self.step / 2];
                    let mut step = Step::new(name, What::Setup(phase));
                    step.at = agent.known + Duration::from_secs((self.step / 2 * 2) as u64);
                    if self.step % 2 == 1 {
                        step.state = StepState::Done;
                        step.took = Some(Duration::from_secs(1));
                    }
                    news.push(News::Prepared {
                        vm: vm.into(),
                        provider,
                        step,
                    });
                    self.step += 1;
                }
                if self.step < 6 {
                    return false;
                }
                if !matches!(agent.state, Availability::Ready(_)) {
                    agent.state = Availability::NoLogin;
                }
            }
            Action::Logout => {
                if seconds < 1 {
                    return false;
                }
                agent.state = Availability::NoLogin;
                agent.email = None;
            }
        }
        agent.known += Duration::from_secs(seconds);
        true
    }
}
