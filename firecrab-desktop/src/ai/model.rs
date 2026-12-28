use std::fmt;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// Payloads can include terminal output or a person's reply.
macro_rules! private_debug {
    ($($kind:ty),+) => {$(
        impl std::fmt::Debug for $kind {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($kind)).finish_non_exhaustive()
            }
        }
    )+};
}
pub(super) use private_debug;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum Provider {
    Codex,
    Claude,
    Gemini,
    Grok,
    OpenCode,
    Copilot,
    Cursor,
}

impl Provider {
    pub const ALL: [Self; 7] = [
        Self::Codex,
        Self::Claude,
        Self::Gemini,
        Self::Grok,
        Self::OpenCode,
        Self::Copilot,
        Self::Cursor,
    ];
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ChatId(String);

impl ChatId {
    pub fn new() -> std::io::Result<Self> {
        let mut name = String::new();
        while name.len() < 16 {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(|_| std::io::ErrorKind::Other)?;
            for n in bytes.into_iter().filter(|n| *n < 208) {
                let base = if n % 52 < 26 { b'a' } else { b'A' };
                name.push(char::from(base + n % 26));
                if name.len() == 16 {
                    break;
                }
            }
        }
        Ok(Self(name))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ChatId {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        if s.len() == 16 && s.bytes().all(|c| c.is_ascii_alphabetic()) {
            Ok(Self(s))
        } else {
            Err("invalid chat id")
        }
    }
}
impl fmt::Display for ChatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    #[serde(alias = "Held")]
    Working,
    Asking,
    Ended(EndOf),
}

impl Phase {
    pub fn running(&self) -> bool {
        matches!(self, Self::Starting | Self::Working | Self::Asking)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndOf {
    Done,
    Stopped,
    Failed(String),
    Lost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Holder {
    #[default]
    Nobody,
    Agent,
    Person,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reach {
    Screen,
    Command,
    File,
    Container,
    App,
    Internet,
    Port,
    Sandbox,
}

impl Reach {
    pub const ALL: [Self; 8] = [
        Self::Screen,
        Self::Command,
        Self::File,
        Self::Container,
        Self::App,
        Self::Internet,
        Self::Port,
        Self::Sandbox,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rule {
    Allow,
    Ask,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rights(pub(super) [Rule; 8]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    LookOnly,
    Ask,
    Approve,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepState {
    Waiting,
    Running,
    Done,
    Failed,
    Refused,
    Unknown,
}

impl StepState {
    pub fn active(self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tail {
    pub text: String,
    pub cut: usize,
}

impl Tail {
    pub const LIMIT: usize = 64 * 1024;
    pub(super) fn limit(&mut self, bytes: usize) {
        if self.text.len() > bytes {
            self.append("", bytes);
            self.text.shrink_to_fit();
        }
    }
    pub fn push(&mut self, add: &str) {
        self.append(add, Self::LIMIT);
    }
    pub(super) fn append(&mut self, add: &str, limit: usize) {
        let remove = (self.text.len() + add.len()).saturating_sub(limit);
        if remove >= self.text.len() {
            let start = add.ceil_char_boundary(remove - self.text.len());
            self.cut = self.cut.saturating_add(start + self.text.len());
            self.text.clear();
            self.text.push_str(&add[start..]);
        } else {
            if remove > 0 {
                let start = self.text.ceil_char_boundary(remove);
                self.cut = self.cut.saturating_add(start);
                self.text.drain(..start);
            }
            self.text.push_str(add);
        }
    }
}

impl From<&str> for Tail {
    fn from(s: &str) -> Self {
        let mut t = Self::default();
        t.push(s);
        t
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub at: SystemTime,
    pub reach: Reach,
    pub state: StepState,
    pub what: What,
    pub output: Tail,
    pub took: Option<Duration>,
    pub code: Option<i32>,
}

impl Step {
    pub fn new(id: impl Into<String>, what: What) -> Self {
        Self {
            id: id.into(),
            at: SystemTime::UNIX_EPOCH,
            reach: what.reach(),
            state: StepState::Running,
            what,
            output: Tail::default(),
            took: None,
            code: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerKind {
    #[default]
    Container,
    Image,
    Volume,
    Network,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetupPhase {
    Check,
    Waiting,
    Download,
    Install,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Setup(SetupPhase),
    Command {
        line: String,
        folder: String,
    },
    Files(Vec<Change>),
    Container {
        #[serde(default)]
        kind: ContainerKind,
        name: String,
        act: String,
    },
    App {
        id: String,
    },
    Screen(ScreenAct),
    Search(String),
    Fetch(String),
    Tool {
        server: String,
        name: String,
    },
    Question(Vec<Query>),
    Grant {
        folders: Vec<String>,
        internet: bool,
        reason: String,
    },
    Plan(String),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub kind: Kind,
    pub plus: usize,
    pub minus: usize,
    pub diff: Tail,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Added,
    Changed,
    Removed,
}
pub use super::screen::ScreenAct;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub id: String,
    pub head: String,
    pub text: String,
    pub options: Vec<(String, String)>,
    pub many: bool,
    pub free: bool,
    pub secret: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Person(Said),
    Agent(Said),
    Thought(Said),
    Step(Step),
    Plan(Vec<PlanLine>),
    Ask(Ask),
    Note(Note),
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub id: String,
    pub text: String,
    pub cut: usize,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLine {
    pub text: String,
    pub state: StepState,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Note {
    StartFailed,
    RightsChanged,
    Older(usize),
    Damaged(usize),
    Exited(Option<i32>),
    Lost,
    Off,
    Cut,
    #[serde(alias = "Held", alias = "Interrupted", alias = "Resumed")]
    LegacyControl,
    UnknownRequest,
    ProjectServers,
    NoIsolation,
    Program(String),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    pub reach: Reach,
    pub what: What,
    #[serde(default)]
    pub always: Vec<Reach>,
    pub choices: Vec<Choice>,
    pub state: AskState,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    Once,
    Always,
    No,
    NoAndStop,
    Told(Vec<(String, Vec<String>)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskState {
    Open,
    Allowed,
    Refused,
    Answered,
    Withdrawn,
    Unanswered,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub window: Option<u64>,
    pub cost: Option<f64>,
    pub limits: Vec<Limit>,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub id: String,
    pub used: Option<f64>,
    pub minutes: Option<u64>,
    pub resets: Option<u64>,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub items: Vec<Item>,
    pub phase: Phase,
    pub waiting: Vec<String>,
    #[serde(default)]
    pub unsent: bool,
    #[serde(default)]
    pub unsaved: bool,
    pub usage: Option<Usage>,
    pub touching: Option<What>,
    pub session: Option<String>,
    pub title: Option<String>,
    pub model: Option<String>,
    /// The agent's resolved id is for display only, never for a resume command.
    #[serde(skip)]
    pub running_model: Option<String>,
    pub effort: Option<String>,
    pub parents: std::collections::BTreeMap<String, String>,
    pub following: Option<String>,
}
impl Shown {
    pub fn asks(&self) -> impl Iterator<Item = &Ask> {
        self.items.iter().filter_map(|item| match item {
            Item::Ask(a) if a.state == AskState::Open => Some(a),
            _ => None,
        })
    }
}
private_debug!(
    EndOf, Tail, Step, What, Change, Query, Item, Said, PlanLine, Note, Ask, Choice, Usage, Limit,
    Shown
);

impl What {
    pub(super) fn limit_diffs(&mut self) {
        if let Self::Files(files) = self {
            let mut left = 1024 * 1024;
            for file in files {
                file.diff.limit(left.min(16 * 1024));
                left -= file.diff.text.len();
            }
        }
    }
}
