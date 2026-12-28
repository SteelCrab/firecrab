//! Display text and presentation data shared by all chat views.

use std::time::{Duration, SystemTime};

use time::OffsetDateTime;
use unicode_segmentation::UnicodeSegmentation;

use super::model::private_debug;
use super::prose::{visible, website};
use super::*;
use crate::words::{Text, Words};

private_debug!(Line, Card, Body, Row, End, Gauge, File, DiffLine);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Terminal,
    File,
    Container,
    Image,
    Volume,
    Network,
    App,
    Globe,
    Search,
    Tool,
    Question,
    Plan,
    Screen,
    Pointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Now,
    Warn,
    Good,
    Bad,
    Quiet,
}

pub struct Line {
    pub icon: Icon,
    pub label: String,
    pub mono: Option<String>,
    pub plus: usize,
    pub minus: usize,
    pub tone: Tone,
    pub took: Option<String>,
}

pub struct StepRow {
    pub title: String,
    pub detail: String,
    pub tooltip: String,
    pub status: String,
    pub command: bool,
}

/// The same first line sits beside a message, in the browser, and in the terminal.
pub fn step_row(step: &Step, line: &Line, words: Words) -> StepRow {
    let mut title = line.label.clone();
    let mut detail = line.mono.clone().unwrap_or_default();
    let mut tooltip = title.clone();
    let command = matches!(step.what, What::Command { .. } | What::CommandTitle { .. });
    if command {
        tooltip = format!("{}\n{detail}", words.t("ai.step.command"));
        title = detail
            .split_once('\n')
            .map_or_else(|| detail.clone(), |(first, _)| format!("{first}…"));
        detail.clear();
    } else if let What::Files(changes) = &step.what {
        if let Some(change) = changes.first() {
            title = self::detail(parts(&change.path).1);
            if changes.len() > 1 {
                title.push_str(&format!(" +{}", changes.len() - 1));
            }
            tooltip = changes
                .iter()
                .map(|c| self::detail(&c.path))
                .collect::<Vec<_>>()
                .join("\n");
            detail = format!("+{} −{}", line.plus, line.minus);
        }
    } else {
        match &step.what {
            What::App { id } => {
                title = words.t("word.open").into();
                detail = self::detail(id);
            }
            What::Fetch(_) => title = words.t("word.open").into(),
            What::Tool { server, name: tool } => {
                title = name(server, words);
                detail = self::detail(tool);
                tooltip = words.fill(
                    "ai.step.tool",
                    &[("server", &self::detail(server)), ("name", &detail)],
                );
            }
            What::Container { kind, name, act } if !name.is_empty() => {
                title = container(*kind, "", act, None, words).text;
                detail = self::detail(name);
                if title == words.t("ai.step.container.other") {
                    detail = format!("{} {detail}", self::detail(act));
                }
            }
            _ => (),
        }
        if !detail.is_empty() && !tooltip.contains(&detail) {
            tooltip.push('\n');
            tooltip.push_str(&detail);
        }
        detail = detail.replace('\n', " ");
    }
    let status = match step.state {
        StepState::Failed => words.t("cell.failed").into(),
        StepState::Refused => words.t("ai.work.refused").into(),
        StepState::Unknown => words.t("ai.work.unknown").into(),
        _ => line.took.clone().unwrap_or_default(),
    };
    StepRow {
        title,
        detail,
        tooltip,
        status,
        command,
    }
}

#[derive(Default, Clone, Copy)]
pub struct StepGroup {
    pub earlier: usize,
    pub hidden: bool,
}

/// Keep the index of each item even when the prefix of its run is collapsed.
pub fn step_groups(items: &[Item], expanded: &std::collections::HashSet<usize>) -> Vec<StepGroup> {
    let mut groups = vec![StepGroup::default(); items.len()];
    let mut i = 0;
    while i < items.len() {
        if !matches!(items[i], Item::Step(_)) {
            i += 1;
            continue;
        }
        let start = i;
        while matches!(items.get(i), Some(Item::Step(_))) {
            i += 1;
        }
        if i - start <= 4 {
            continue;
        }
        for j in start..i - 3 {
            if matches!(&items[j],Item::Step(s) if matches!(s.state,StepState::Done|StepState::Unknown))
            {
                groups[start].earlier += 1;
                groups[j].hidden = !expanded.contains(&start);
            }
        }
    }
    groups
}

pub fn earlier(count: usize, words: Words) -> String {
    words.fill("ai.steps.before", &[("count", &count.to_string())])
}

pub struct Card {
    pub title: String,
    pub body: Body,
    /// Full names when the title had to shorten them.
    pub detail: Option<String>,
    pub risk: Option<Text>,
    pub why: Vec<Text>,
    pub always: Option<String>,
    pub buttons: Vec<(Choice, Text)>,
    pub answer: Option<Text>,
}

pub enum Body {
    None,
    Command { line: String, folder: String },
    Files(Vec<File>),
    Grant(Vec<String>),
    Address(String),
    Choices(Vec<Query>),
}

pub struct Row {
    pub title: String,
    pub line: String,
    pub tone: Tone,
}

pub struct End {
    pub text: String,
    pub detail: Option<String>,
    pub help: Option<Help>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    TurnOn,
    Restart,
    Reconnect,
    Login,
    Install,
    Again,
    Folder,
}

pub struct Gauge {
    pub label: String,
    pub value: String,
    pub percent: Option<f64>,
    pub reset: Option<String>,
    pub tone: Tone,
}

pub struct File {
    pub name: String,
    pub folder: String,
    pub kind: Kind,
    pub plus: usize,
    pub minus: usize,
    pub lines: Vec<DiffLine>,
    pub cut: bool,
}

pub struct DiffLine {
    pub kind: DiffKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Plain,
    Hunk,
    Context,
    Added,
    Removed,
}

/// Program data on a single line, without shortening it.
pub fn detail(value: &str) -> String {
    visible(value).replace('\n', "�")
}

pub fn active_model(
    models: &[Model],
    choice: Option<&str>,
    running: Option<&str>,
    words: Words,
) -> String {
    if let Some(id) = running.or(choice) {
        return model_name(models, Some(id), words);
    }
    Model::selected(models, None)
        .map(|m| detail(&m.name))
        .unwrap_or_default()
}

pub fn model_name(models: &[Model], id: Option<&str>, words: Words) -> String {
    let selected = Model::selected(models, id);
    if let Some(id) = id {
        return selected.map_or_else(|| detail(&claude::model_name(id, id)), |m| detail(&m.name));
    }
    let default = words.t("ai.default");
    selected.map_or_else(
        || default.into(),
        |m| format!("{default} · {}", detail(&m.name)),
    )
}

pub fn name(value: &str, words: Words) -> String {
    if value.trim().is_empty() {
        return words.t("ai.unnamed").into();
    }
    let full = detail(value);
    let mut letters = full.grapheme_indices(true);
    let Some((left, _)) = letters.nth(30) else {
        return full;
    };
    if letters.clone().nth(29).is_none() {
        return full;
    }
    let start = letters.rev().nth(28).map_or(left, |(at, _)| at);
    format!("{}…{}", &full[..left], &full[start..])
}

fn duration(took: Duration, words: Words) -> String {
    let seconds = took.as_secs();
    if seconds >= 60 {
        return words.count("unit.minutes", seconds / 60);
    }
    let n = if seconds == 0 {
        format!("{:.3}", took.as_secs_f64())
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    } else {
        seconds.to_string()
    };
    words.amount("unit.seconds", &n)
}

pub fn line(step: &Step, words: Words) -> Line {
    line_at(step, SystemTime::now(), words)
}

pub fn line_at(step: &Step, now: SystemTime, words: Words) -> Line {
    let action = caption(&step.what, step.reach, None, words);
    let mut mono = None;
    let mut plus = 0usize;
    let mut minus = 0usize;
    match &step.what {
        What::Screen(ScreenAct::Action(a)) => mono = Some(visible(&a.text)),
        What::Command { line, .. } | What::CommandTitle { title: line, .. } => {
            mono = Some(visible(line))
        }
        What::Search(query) | What::Fetch(query) => mono = Some(detail(query)),
        What::Files(changes) => {
            for change in changes {
                plus = plus.saturating_add(change.plus);
                minus = minus.saturating_add(change.minus);
            }
        }
        _ => {}
    }
    Line {
        icon: action.icon,
        label: action.text,
        mono,
        plus,
        minus,
        tone: match step.state {
            StepState::Waiting | StepState::Refused => Tone::Warn,
            StepState::Running => Tone::Now,
            StepState::Done => Tone::Good,
            StepState::Failed => Tone::Bad,
            StepState::Unknown => Tone::Quiet,
        },
        took: step
            .took
            .or_else(|| {
                if matches!(step.what, What::Setup(_)) && step.state == StepState::Running {
                    now.duration_since(step.at).ok()
                } else {
                    None
                }
            })
            .map(|d| duration(d, words)),
    }
}

struct Caption {
    icon: Icon,
    text: String,
    risk: Option<Text>,
}

impl Caption {
    fn new(icon: Icon, text: String) -> Self {
        Self {
            icon,
            text,
            risk: None,
        }
    }
}

// A step has a label. A request names the sandbox and asks a question.
fn caption(what: &What, reach: Reach, vm: Option<&str>, words: Words) -> Caption {
    let key = |label, question| if vm.is_some() { question } else { label };
    let here = |key| {
        if let Some(vm) = vm {
            words.fill(key, &[("vm", &name(vm, words))])
        } else {
            words.t(key).into()
        }
    };
    let (icon, text) = match what {
        What::Setup(phase) => (
            Icon::App,
            words
                .t(match phase {
                    SetupPhase::Check => INSTALL_CHECK,
                    SetupPhase::Waiting => "ai.install.wait",
                    SetupPhase::Download => INSTALL_DOWNLOAD,
                    SetupPhase::Install => INSTALL_PROGRAM,
                })
                .into(),
        ),
        What::Command { line, .. } => return command_caption(line, reach, vm, words),
        What::CommandTitle { .. } => (
            Icon::Terminal,
            here(key("ai.step.command", "ai.ask.command")),
        ),
        What::Grant { .. } => {
            return Caption {
                icon: Icon::Question,
                text: words.t("ai.ask.grant").into(),
                risk: Some(words.t("ai.risk.grant")),
            };
        }
        What::Container { kind, name, act } => return container(*kind, name, act, vm, words),
        What::Files(changes) => {
            let text = if let [change] = changes.as_slice() {
                let key = match change.kind {
                    Kind::Added => key("ai.step.file.add", "ai.ask.file.add"),
                    Kind::Changed => key("ai.step.file.change", "ai.ask.file.change"),
                    Kind::Removed => key("ai.step.file.remove", "ai.ask.file.remove"),
                };
                words.fill(key, &[("file", &name(parts(&change.path).1, words))])
            } else {
                words.count(key("ai.step.files", "ai.ask.files"), changes.len() as u64)
            };
            (Icon::File, text)
        }
        What::App { id } => (
            Icon::App,
            words.fill(
                key("ai.step.app", "ai.ask.app"),
                &[("name", &name(id, words))],
            ),
        ),
        What::Search(_) => (
            Icon::Search,
            words.t(key("ai.step.search", "ai.ask.search")).into(),
        ),
        What::Fetch(address) => {
            let url = website(address);
            let host = url
                .as_ref()
                .and_then(|url| url.host_str())
                .unwrap_or(address);
            (
                Icon::Globe,
                words.fill(
                    key("ai.step.fetch", "ai.ask.fetch"),
                    &[("host", &name(host, words))],
                ),
            )
        }
        What::Tool { server, name: id } => (
            Icon::Tool,
            words.fill(
                key("ai.step.tool", "ai.ask.tool"),
                &[("server", &name(server, words)), ("name", &name(id, words))],
            ),
        ),
        What::Screen(act) => {
            let id = match act {
                ScreenAct::See => "look",
                ScreenAct::Click => "click",
                ScreenAct::Type => "type",
                ScreenAct::Scroll => "scroll",
                ScreenAct::Action(a) => &a.name,
            };
            match id {
                "look" => (
                    Icon::Screen,
                    here(key("ai.step.screen.see", "ai.ask.screen.see")),
                ),
                "click" => (
                    Icon::Pointer,
                    here(key("ai.step.screen.click", "ai.ask.screen.click")),
                ),
                "type" => (
                    Icon::Screen,
                    here(key("ai.step.screen.type", "ai.ask.screen.type")),
                ),
                "scroll" => (
                    Icon::Pointer,
                    here(key("ai.step.screen.scroll", "ai.ask.screen.scroll")),
                ),
                "drag" => (
                    Icon::Pointer,
                    here(key("ai.step.screen.drag", "ai.ask.screen.drag")),
                ),
                "key" => (
                    Icon::Screen,
                    here(key("ai.step.screen.key", "ai.ask.screen.key")),
                ),
                "open" => (
                    if act.program() {
                        Icon::App
                    } else {
                        Icon::Globe
                    },
                    here(key("ai.step.screen.open", "ai.ask.screen.open")),
                ),
                "windows" => (
                    Icon::Screen,
                    here(key("ai.step.screen.windows", "ai.ask.screen.windows")),
                ),
                "windows_show" => (
                    Icon::Screen,
                    here(key(
                        "ai.step.screen.windows_show",
                        "ai.ask.screen.windows_show",
                    )),
                ),
                "windows_close" => (
                    Icon::Screen,
                    here(key(
                        "ai.step.screen.windows_close",
                        "ai.ask.screen.windows_close",
                    )),
                ),
                "wait" => (
                    Icon::Screen,
                    here(key("ai.step.screen.wait", "ai.ask.screen.wait")),
                ),
                _ => (
                    Icon::Tool,
                    words.fill(
                        key("ai.step.tool", "ai.ask.tool"),
                        &[("server", "screen"), ("name", &name(id, words))],
                    ),
                ),
            }
        }
        What::Question(queries) => {
            let user = vm
                .and_then(|_| queries.first())
                .map(|q| if q.text.is_empty() { &q.head } else { &q.text });
            (
                Icon::Question,
                user.filter(|s| !s.is_empty())
                    .map_or_else(|| words.t("ai.step.question").into(), |s| visible(s)),
            )
        }
        What::Plan(plan) => {
            let text = if vm.is_some() && !plan.is_empty() {
                visible(plan)
            } else {
                words.t("ai.step.plan").into()
            };
            (Icon::Plan, text)
        }
    };
    Caption::new(icon, text)
}

fn command_caption(line: &str, reach: Reach, vm: Option<&str>, words: Words) -> Caption {
    let cmd = command(line);
    let includes = |row| reach == row || cmd.reaches.contains(&row);
    let text = |label, question| match vm {
        Some(vm) => words.fill(question, &[("vm", &name(vm, words))]),
        None => words.t(label).into(),
    };
    if includes(Reach::Sandbox) {
        return Caption {
            icon: Icon::Terminal,
            text: text("scene.ctl.shutdown", "ai.ask.power"),
            risk: Some(words.t("ai.risk.power")),
        };
    }
    let mut result = match cmd.container {
        Some(What::Container { kind, name, act }) => container(kind, &name, &act, vm, words),
        _ => Caption::new(Icon::Terminal, text("ai.step.command", "ai.ask.command")),
    };
    if result.risk.is_none() && includes(Reach::Port) {
        result.risk = Some(words.t("ai.risk.port"));
    }
    result
}

fn container(kind: ContainerKind, id: &str, act: &str, vm: Option<&str>, words: Words) -> Caption {
    use ContainerKind::*;
    let icon = match kind {
        Container => Icon::Container,
        Image => Icon::Image,
        Volume => Icon::Volume,
        Network => Icon::Network,
    };
    let (label, question) = match (kind, act) {
        (Container, "prune") => ("ai.step.container.prune", "ai.ask.container.prune"),
        (Image, "prune") => ("ai.step.image.prune", "ai.ask.image.prune"),
        (Volume, "prune") => ("ai.step.volume.prune", "ai.ask.volume.prune"),
        (Network, "prune") => ("ai.step.network.prune", "ai.ask.network.prune"),
        (Container, "start") if id.trim().is_empty() => {
            ("ai.step.containers.start", "ai.ask.containers.start")
        }
        (Container, "stop") if id.trim().is_empty() => {
            ("ai.step.containers.stop", "ai.ask.containers.stop")
        }
        (Container, "restart") if id.trim().is_empty() => {
            ("ai.step.containers.restart", "ai.ask.containers.restart")
        }
        (Container, "kill") if id.trim().is_empty() => {
            ("ai.step.containers.kill", "ai.ask.containers.kill")
        }
        (Container, "pause") if id.trim().is_empty() => {
            ("ai.step.containers.pause", "ai.ask.containers.pause")
        }
        (Container, "run" | "create") if id.trim().is_empty() => {
            ("ai.step.containers.create", "ai.ask.containers.create")
        }
        (Container, "rm" | "remove") if id.trim().is_empty() => {
            ("ai.step.containers.remove", "ai.ask.containers.remove")
        }
        (Volume, "rm" | "remove") if id.trim().is_empty() => {
            ("ai.step.volumes.remove", "ai.ask.volumes.remove")
        }
        (Image, "rm" | "rmi" | "remove") if id.trim().is_empty() => {
            ("ai.step.images.remove", "ai.ask.images.remove")
        }
        (Network, "rm" | "remove") if id.trim().is_empty() => {
            ("ai.step.networks.remove", "ai.ask.networks.remove")
        }
        _ if id.trim().is_empty() => ("ai.step.container.other", "ai.ask.container.other"),
        (Container, "kill") => ("ai.step.container.kill", "ai.ask.container.kill"),
        (Container, "pause") => ("ai.step.container.pause", "ai.ask.container.pause"),
        (Container, "start") => ("ai.step.container.start", "ai.ask.container.start"),
        (Container, "stop") => ("ai.step.container.stop", "ai.ask.container.stop"),
        (Container, "restart") => ("ai.step.container.restart", "ai.ask.container.restart"),
        (Container, "run" | "create") => ("ai.step.container.create", "ai.ask.container.create"),
        (Container, "rm" | "remove") => ("ai.step.container.remove", "ai.ask.container.remove"),
        (Container, "exec") => ("ai.step.container.exec", "ai.ask.container.exec"),
        (Image, "pull") => ("ai.step.image.pull", "ai.ask.image.pull"),
        (Image, "build") => ("ai.step.image.build", "ai.ask.image.build"),
        (Image, "rm" | "rmi" | "remove") => ("ai.step.image.remove", "ai.ask.image.remove"),
        (Volume, "create") => ("ai.step.volume.create", "ai.ask.volume.create"),
        (Volume, "rm" | "remove") => ("ai.step.volume.remove", "ai.ask.volume.remove"),
        (Network, "create") => ("ai.step.network.create", "ai.ask.network.create"),
        (Network, "rm" | "remove") => ("ai.step.network.remove", "ai.ask.network.remove"),
        _ => ("ai.step.container.other", "ai.ask.container.other"),
    };
    let key = if vm.is_some() { question } else { label };
    let text = words.fill(
        key,
        &[
            ("name", &name(id, words)),
            ("vm", &vm.map(|v| name(v, words)).unwrap_or_default()),
        ],
    );
    let risk =
        matches!((kind, act), (Volume, "prune" | "rm" | "remove")).then(|| words.t("ai.risk.data"));
    Caption { icon, text, risk }
}

fn choices(queries: &[Query]) -> Vec<Query> {
    queries
        .iter()
        .map(|q| Query {
            id: q.id.clone(),
            head: detail(&q.head),
            text: visible(&q.text),
            options: q
                .options
                .iter()
                .map(|(label, description)| (detail(label), visible(description)))
                .collect(),
            many: q.many,
            free: q.free,
            secret: q.secret,
        })
        .collect()
}

fn full_name(what: &What, vm: &str, words: Words) -> Option<String> {
    let longer = |s: &str| detail(s) != name(s, words);
    match what {
        What::Tool { server, name } if longer(server) || longer(name) => {
            Some(format!("{}\n{}", detail(server), detail(name)))
        }
        What::App { id } | What::Container { name: id, .. } if longer(id) => Some(detail(id)),
        What::Screen(ScreenAct::Action(a)) if !a.title.is_empty() => Some(detail(&a.title)),
        What::Search(query) => Some(visible(query)),
        _ if longer(vm) => Some(detail(vm)),
        _ => None,
    }
}

pub fn card(ask: &Ask, vm: &str, words: Words) -> Card {
    let mut action = caption(&ask.what, ask.reach, Some(vm), words);
    if action.risk.is_none()
        && matches!(ask.what, What::Command { .. })
        && ask.always.contains(&Reach::Port)
    {
        action.risk = Some(words.t("ai.risk.port"));
    }
    let body = match &ask.what {
        What::Command { line, folder }
        | What::CommandTitle {
            title: line,
            folder,
        } => Body::Command {
            line: visible(line),
            folder: detail(folder),
        },
        What::Screen(ScreenAct::Action(a)) => Body::Command {
            line: visible(&a.text),
            folder: String::new(),
        },
        What::Files(changes) => Body::Files(changes.iter().map(file).collect()),
        What::Grant {
            folders,
            internet,
            reason,
        } => {
            let mut lines = folders
                .iter()
                .map(|path| words.fill("ai.ask.grant.folder", &[("path", &detail(path))]))
                .collect::<Vec<_>>();
            if *internet {
                lines.push(words.t("ai.ask.grant.internet").into());
            }
            if !reason.is_empty() {
                lines.push(format!("“{}”", detail(reason)));
            }
            Body::Grant(lines)
        }
        What::Fetch(url) => Body::Address(detail(url)),
        What::Question(q) => Body::Choices(choices(q)),
        _ => Body::None,
    };
    let answer = match ask.state {
        AskState::Open => None,
        AskState::Allowed => Some(words.t("ai.answer.allowed")),
        AskState::Refused => Some(words.t("ai.work.refused")),
        AskState::Answered => Some(words.t("ai.answer.told")),
        AskState::Withdrawn => Some(words.t("ai.answer.withdrawn")),
        AskState::Unanswered => Some(words.t("ai.answer.unanswered")),
    };
    let mut buttons = Vec::new();
    if answer.is_none() {
        for choice in &ask.choices {
            let key = match choice {
                Choice::Once => "scene.ctl.once",
                Choice::Always => "scene.ctl.always",
                Choice::No => "scene.ctl.deny",
                Choice::NoAndStop => "ai.deny_stop",
                Choice::Told(_) => "ai.send",
            };
            buttons.push((choice.clone(), words.t(key)));
        }
    }
    let mut why = vec![];
    for &r in ask.always.iter().chain([&ask.reach]) {
        let row = reach(r, words).0;
        if matches!(r, Reach::Internet | Reach::Port)
            && !matches!(
                ask.what,
                What::Fetch(_) | What::Search(_) | What::Grant { .. }
            )
            && !why.contains(&row)
        {
            why.push(row);
        }
    }
    let always = (answer.is_none()
        && ask.choices.contains(&Choice::Always)
        && !ask.always.is_empty())
    .then(|| {
        let rows = ask
            .always
            .iter()
            .map(|r| reach(*r, words).0)
            .collect::<Vec<_>>()
            .join(&format!("{} ", words.t("ai.comma")));
        words.fill("ai.always", &[("vm", &name(vm, words)), ("rows", &rows)])
    });
    Card {
        title: action.text,
        body,
        detail: full_name(&ask.what, vm, words),
        risk: action.risk,
        why,
        always,
        buttons,
        answer,
    }
}

pub fn reach(r: Reach, words: Words) -> (Text, Text) {
    let (label, meaning) = match r {
        Reach::Screen => ("scene.all.screen", "ai.mean.screen"),
        Reach::Command => ("scene.ctl.command", "ai.mean.command"),
        Reach::File => ("scene.ctl.file", "ai.mean.file"),
        Reach::Container => ("scene.ctl.container", "ai.mean.container"),
        Reach::App => ("sidebar.apps", "ai.mean.app"),
        Reach::Internet => ("option.--egress.label", "ai.mean.internet"),
        Reach::Port => ("ai.reach.port", "ai.mean.port"),
        Reach::Sandbox => ("scene.all.sandbox", "ai.mean.sandbox"),
    };
    (words.t(label), words.t(meaning))
}

pub fn rules(reach: Reach) -> [Rule; 3] {
    use Rule::*;
    if reach == Reach::Screen {
        [Allow, Ask, Block]
    } else {
        [Ask, Allow, Block]
    }
}

pub fn rule_of(reach: Reach, r: Rule, words: Words) -> Text {
    words.t(match r {
        Rule::Ask if reach == Reach::Screen => "ai.rule.look",
        Rule::Ask => "scene.ctl.ask",
        Rule::Allow => "scene.ctl.allow",
        Rule::Block => "scene.ctl.block",
    })
}

pub fn preset(p: Option<Preset>, words: Words) -> (Text, Text) {
    let (label, meaning) = match p {
        Some(Preset::LookOnly) => ("scene.ctl.view", "ai.preset.look"),
        Some(Preset::Ask) => ("scene.ctl.ask_first", "ai.preset.ask"),
        Some(Preset::Approve) => ("scene.ctl.approve", "ai.preset.approve"),
        Some(Preset::All) => ("scene.ctl.all", "ai.preset.all"),
        None => ("ai.custom", "ai.preset.custom"),
    };
    (words.t(label), words.t(meaning))
}

fn parts(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some(parts) => parts,
        None => ("", path),
    }
}

fn range(s: &str, sign: char) -> Option<(u32, u32)> {
    let digits = s.strip_prefix(sign)?;
    let (start, len) = digits.split_once(',').unwrap_or((digits, "1"));
    Some((start.parse().ok()?, len.parse().ok()?))
}

fn hunk(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let mut fields = line.strip_prefix("@@ ")?.split_ascii_whitespace();
    let old = range(fields.next()?, '-')?;
    let new = range(fields.next()?, '+')?;
    (fields.next()? == "@@").then_some((old, new))
}

fn advance((start, len): &mut (u32, u32)) -> Option<u32> {
    *len = len.checked_sub(1)?;
    let number = *start;
    *start = start.saturating_add(1);
    Some(number)
}

pub fn file(change: &Change) -> File {
    let (folder, name) = parts(&change.path);
    let mut old = (0, 0);
    let mut new = (0, 0);
    let mut lines = vec![];
    for line in change.diff.text.lines() {
        let (kind, before, after, text) = if let Some((a, b)) = hunk(line) {
            old = a;
            new = b;
            (DiffKind::Hunk, None, None, line)
        } else {
            match line.as_bytes().first() {
                Some(b'-') if old.1 > 0 => (DiffKind::Removed, advance(&mut old), None, &line[1..]),
                Some(b'+') if new.1 > 0 => (DiffKind::Added, None, advance(&mut new), &line[1..]),
                Some(b' ') if new.1 > 0 && old.1 > 0 => (
                    DiffKind::Context,
                    advance(&mut old),
                    advance(&mut new),
                    &line[1..],
                ),
                _ => {
                    if !line.starts_with("\\ ") {
                        old.1 = 0;
                        new.1 = 0;
                    }
                    (DiffKind::Plain, None, None, line)
                }
            }
        };
        lines.push(DiffLine {
            kind,
            old: before,
            new: after,
            text: detail(text),
        });
    }
    File {
        name: detail(name),
        folder: detail(folder),
        kind: change.kind,
        plus: change.plus,
        minus: change.minus,
        lines,
        cut: change.diff.cut > 0,
    }
}

pub fn provider(p: Provider) -> Text {
    p.entry().name
}

pub fn status(shown: &Shown, p: Provider, words: Words) -> String {
    let key = if shown.phase == Phase::Asking {
        "ai.status.asks"
    } else {
        "ai.status.working"
    };
    words.fill(key, &[("agent", provider(p))])
}

fn last_note(shown: &Shown) -> Option<&Note> {
    shown
        .items
        .iter()
        .rev()
        .take_while(|i| !matches!(i, Item::Person(_)))
        .find_map(|i| match i {
            Item::Note(n @ (Note::Off | Note::Exited(_) | Note::Lost)) => Some(n),
            _ => None,
        })
}

/// Compact marks for a conversation in the sidebar. The full line remains
/// available in the tooltip and the conversation list.
pub fn activity(head: &Head, shown: Option<&Shown>) -> Tone {
    let phase = shown.map_or(&head.phase, |s| &s.phase);
    if head.asks > 0 || matches!(phase, Phase::Asking) {
        Tone::Warn
    } else if phase.running() {
        Tone::Now
    } else if matches!(phase, Phase::Ended(EndOf::Failed(_) | EndOf::Lost))
        || matches!(shown.and_then(last_note), Some(Note::Exited(Some(n))) if *n != 0)
    {
        Tone::Bad
    } else {
        Tone::Quiet
    }
}

pub fn row(head: &Head, shown: Option<&Shown>, words: Words) -> Row {
    let title = shown
        .and_then(|s| s.title.as_deref())
        .unwrap_or(&head.title);
    let (line, tone) = summary(head, shown, words);
    Row {
        title: name(title, words),
        line,
        tone,
    }
}

fn summary(head: &Head, shown: Option<&Shown>, words: Words) -> (String, Tone) {
    if let Some(face) = shown.and_then(|s| s.following.as_deref()) {
        let key = match face {
            "web" | "browser" => "ai.following.browser",
            "tui" | "terminal" => "ai.following.terminal",
            _ => "ai.following",
        };
        return (words.t(key).into(), Tone::Quiet);
    }
    let (key, tone) = match shown.map_or(&head.phase, |s| &s.phase) {
        Phase::Idle => return (detail(&head.last.replace('\n', " ")), Tone::Quiet),
        Phase::Starting => ("service.starting", Tone::Now),
        Phase::Working => {
            if let Some(s) = shown {
                let active = s.touching.as_ref().or_else(|| {
                    s.items
                        .iter()
                        .rev()
                        .take_while(|i| !matches!(i, Item::Person(_)))
                        .find_map(|i| match i {
                            Item::Step(step) if step.state == StepState::Running => {
                                Some(&step.what)
                            }
                            _ => None,
                        })
                });
                if let Some(what) = active {
                    return (caption(what, what.reach(), None, words).text, Tone::Now);
                }
            }
            ("scene.all.thinking", Tone::Now)
        }
        Phase::Asking => {
            let question = shown
                .and_then(|s| s.asks().next())
                .is_some_and(|a| matches!(a.what, What::Question(_)));
            if question {
                ("ai.row.reply", Tone::Warn)
            } else {
                ("scene.all.permission", Tone::Warn)
            }
        }
        Phase::Ended(end) => match (shown.and_then(last_note), end) {
            (Some(Note::Off), _) => ("ai.row.off", Tone::Quiet),
            (Some(Note::Lost), _) => ("ai.row.lost", Tone::Quiet),
            (Some(Note::Exited(Some(n))), _) if *n != 0 => ("sidebar.error", Tone::Quiet),
            (Some(Note::Exited(_)), _) | (_, EndOf::Done) => ("ai.row.done", Tone::Quiet),
            (_, EndOf::Stopped) => ("ai.row.stopped", Tone::Quiet),
            (_, EndOf::Failed(_)) => ("sidebar.error", Tone::Quiet),
            (_, EndOf::Lost) => ("ai.row.lost", Tone::Quiet),
        },
    };
    (words.t(key).into(), tone)
}

impl Help {
    pub fn label(self, words: Words) -> Text {
        words.t(match self {
            Self::TurnOn => "ai.help.turn_on",
            Self::Restart => "containers.restart",
            Self::Reconnect => "ai.help.reconnect",
            Self::Login => "ai.login",
            Self::Install => "ai.install",
            Self::Again => "ai.help.again",
            Self::Folder => "keys.folder",
        })
    }
}

/// These come from the sandbox or its account, not from a program error string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    Login,
    Missing,
    Folder,
}

pub fn blocked(head: &Head, reason: Blocker, words: Words) -> End {
    let (key, help) = match reason {
        Blocker::Login => ("ai.end.login", Help::Login),
        Blocker::Missing => ("ai.end.missing", Help::Install),
        Blocker::Folder => ("ai.end.folder", Help::Folder),
    };
    let text = words.fill(
        key,
        &[
            ("vm", &name(&head.vm, words)),
            ("agent", provider(head.provider)),
            ("folder", &name(&head.folder, words)),
        ],
    );
    let detail = (reason == Blocker::Folder && detail(&head.folder) != name(&head.folder, words))
        .then(|| detail(&head.folder));
    End {
        text,
        detail,
        help: Some(help),
    }
}

pub(crate) fn combine_drafts(new: &str, old: &str) -> String {
    match (new, old) {
        ("", s) | (s, "") => s.to_owned(),
        _ => format!("{new}\n\n{old}"),
    }
}

pub fn end(shown: &Shown, head: &Head, words: Words) -> Option<End> {
    let Phase::Ended(how) = &shown.phase else {
        return None;
    };
    let cause = last_note(shown);
    let (text, detail, help) = match cause {
        Some(Note::Off) => (
            words.fill("ai.end.off", &[("vm", &name(&head.vm, words))]),
            None,
            Some(Help::TurnOn),
        ),
        Some(Note::Exited(code)) => (
            words.fill("ai.end.exited", &[("agent", provider(head.provider))]),
            code.map(|n| words.fill("ai.end.code", &[("code", &n.to_string())])),
            Some(Help::Restart),
        ),
        _ if matches!(cause, Some(Note::Lost)) || *how == EndOf::Lost => {
            (words.t("ai.lost").into(), None, Some(Help::Reconnect))
        }
        _ if *how == EndOf::Stopped => (words.t("ai.end.stopped").into(), None, None),
        _ => {
            if let Some(limit) = shown.usage.as_ref().and_then(|usage| {
                usage
                    .limits
                    .iter()
                    .find(|l| l.used.is_some_and(|p| p.is_finite() && p >= 100.0))
            }) {
                let time = limit
                    .resets
                    .and_then(|s| reset_time(s, SystemTime::now(), words));
                (
                    words.t("ai.end.limit").into(),
                    time.map(|s| words.fill("ai.end.reset", &[("time", &s)])),
                    None,
                )
            } else if let EndOf::Failed(error) = how {
                (
                    words.t("ai.end.failed").into(),
                    Some(visible(error)),
                    Some(Help::Again),
                )
            } else {
                return None;
            }
        }
    };
    Some(End { text, detail, help })
}

pub fn agent(a: &Agent, words: Words) -> (String, Tone) {
    let (key, tone) = match a.state {
        Availability::Unchecked => ("ai.accounts.unchecked", Tone::Warn),
        Availability::Missing => ("ai.accounts.missing", Tone::Quiet),
        Availability::Unsupported => ("ai.unsupported", Tone::Warn),
        Availability::Old => ("ai.accounts.old", Tone::Warn),
        Availability::NoLogin => ("ai.accounts.login", Tone::Warn),
        Availability::Ready(_) => ("scene.all.ready", Tone::Good),
    };
    (words.t(key).into(), tone)
}

fn elapsed(seconds: u64, words: Words) -> String {
    let (unit, size) = match seconds {
        31_536_000.. => ("year", 31_536_000),
        2_592_000.. => ("month", 2_592_000),
        604_800.. => ("week", 604_800),
        86_400.. => ("day", 86_400),
        3_600.. => ("hour", 3_600),
        60.. => ("minute", 60),
        _ => ("second", 1),
    };
    words.container_time(&format!("{} {unit}", seconds / size))
}

pub fn offline(a: &Agent, words: Words) -> String {
    offline_at(a, SystemTime::now(), words)
}

pub fn hit_time(hit: &Hit, now: SystemTime, words: Words) -> String {
    let Ok(age) = now.duration_since(hit.when) else {
        return String::new();
    };
    words.fill("ai.search.ago", &[("time", &elapsed(age.as_secs(), words))])
}

pub fn offline_at(a: &Agent, now: SystemTime, words: Words) -> String {
    if a.state == Availability::Unchecked {
        return words.t(AGENT_OFF).into();
    }
    let Ok(age) = now.duration_since(a.known) else {
        return words.t(AGENT_OFF).into();
    };
    if age.as_secs() < 60 {
        return words.t("ai.accounts.just_now").into();
    }
    words.fill(
        "ai.accounts.off",
        &[("time", &elapsed(age.as_secs(), words))],
    )
}

fn reset_time(stamp: u64, now: SystemTime, words: Words) -> Option<String> {
    OffsetDateTime::from_unix_timestamp(stamp.try_into().ok()?).ok()?;
    let seconds = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    (stamp > seconds).then(|| elapsed((stamp - seconds).max(60), words))
}

pub(crate) fn account_details(version: &str, usage: Option<&Usage>, w: Words) -> String {
    let mut details = Vec::new();
    if !version.is_empty() {
        details.push(format!("{} {version}", w.t("column.image list.VERSION")));
    }
    if let Some(usage) = usage {
        details.extend(
            gauges(usage, SystemTime::now(), w)
                .into_iter()
                .filter(|g| g.percent.is_none() && g.reset.is_none() && !g.value.is_empty())
                .map(|g| format!("{} {}", g.label, g.value)),
        );
    }
    details.join(" · ")
}

pub(crate) fn account_limits(usage: &Usage, w: Words) -> Vec<Gauge> {
    let mut rows = gauges(usage, SystemTime::now(), w);
    rows.retain(|g| g.percent.is_some() || g.reset.is_some());
    rows.sort_by_key(|g| g.label != w.t("ai.gauge.week"));
    rows
}

pub fn gauges(usage: &Usage, now: SystemTime, words: Words) -> Vec<Gauge> {
    let mut result = vec![];
    let mut number = |key, value| {
        result.push(Gauge {
            label: words.t(key).into(),
            value,
            percent: None,
            reset: None,
            tone: Tone::Plain,
        })
    };
    for (key, count) in [
        ("ai.gauge.input", usage.input),
        ("ai.gauge.output", usage.output),
        ("ai.gauge.window", usage.window),
    ] {
        if let Some(n) = count {
            number(key, n.to_string());
        }
    }
    if let Some(cost) = usage.cost.filter(|n| n.is_finite() && *n >= 0.0) {
        number("ai.gauge.cost", format!("{cost} USD"));
    }
    for limit in &usage.limits {
        let percent = limit.used.filter(|n| n.is_finite() && *n >= 0.0);
        let reset = limit
            .resets
            .and_then(|s| reset_time(s, now, words))
            .map(|time| words.fill("ai.gauge.reset", &[("time", &time)]));
        if percent.is_none() && reset.is_none() && limit.minutes.is_none() {
            continue;
        }
        let label = match limit.minutes {
            Some(10080) => words.t("ai.gauge.week").into(),
            Some(m) if m > 0 && m % 1440 == 0 => {
                words.container_time(&format!("{} days", m / 1440))
            }
            Some(m) if m > 0 && m % 60 == 0 => words.container_time(&format!("{} hours", m / 60)),
            Some(m) => words.container_time(&format!("{m} minutes")),
            None if !limit.id.is_empty() => name(&limit.id, words),
            None => words.t("ai.gauge.limit").into(),
        };
        let value = percent
            .map(|n| words.fill("ai.gauge.percent", &[("used", &n.to_string())]))
            .unwrap_or_default();
        let tone = match percent {
            Some(n) if n >= 80.0 => Tone::Warn,
            Some(_) => Tone::Good,
            None => Tone::Plain,
        };
        result.push(Gauge {
            label,
            value,
            percent,
            reset,
            tone,
        });
    }
    result
}
