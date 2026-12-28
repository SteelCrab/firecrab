use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize)]
pub enum Family {
    Apt,
    Dnf4,
    Dnf5,
    Apk2,
    Apk3,
    Zypper,
    Pacman,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Run {
    /// Unix seconds.
    pub since: u64,
    pub memory: u64,
    pub windows: Option<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub about: String,
    /// SHA-256 of an icon held separately.
    pub icon: Option<String>,
    pub categories: Vec<String>,
    pub package: Option<String>,
    pub version: Option<String>,
    pub bytes: Option<u64>,
    pub since: Option<u64>,
    pub ours: Option<bool>,
    pub in_launcher: bool,
    pub runs: Option<Run>,
    pub update: Option<String>,
}

impl App {
    pub fn is_terminal(&self) -> bool {
        self.categories.iter().any(|c| c == "TerminalEmulator")
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub bytes: Option<u64>,
}

impl Package {
    pub fn update_label<'a>(&'a self, installed: &'a [App]) -> (&'a str, String) {
        let app = installed
            .iter()
            .find(|a| a.package.as_deref() == Some(self.name.as_str()));
        let name = app.map_or(self.name.as_str(), |a| a.name.as_str());
        let versions = match app
            .and_then(|a| a.version.as_deref())
            .filter(|v| !v.is_empty())
        {
            Some(current) if !self.version.is_empty() => format!("{current} → {}", self.version),
            Some(current) => current.into(),
            None => self.version.clone(),
        };
        (name, versions)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Found {
    pub shelf: Option<(String, String)>,
    pub package: Package,
    pub about: String,
    pub has_window: bool,
    pub snap: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Choice {
    pub key: String,
    pub name: String,
    pub logo: String,
    pub kind: &'static str,
    pub packages: BTreeMap<Family, String>,
    pub extras: BTreeMap<Family, Vec<String>>,
}

impl Choice {
    pub fn install(&self, language: &str) -> Act {
        Act::Shelf {
            key: self.key.clone(),
            language: language.to_owned(),
        }
    }

    pub fn title(&self, words: crate::words::Words) -> &str {
        match self.key.as_str() {
            "editor" => words.t("apps_editor_name"),
            "calculator" => words.t("apps_calculator_name"),
            "viewer" => words.t("apps_viewer_name"),
            "files" => words.t("apps_files_name"),
            "pdf" => words.t("apps_pdf_name"),
            _ => &self.name,
        }
    }
}

pub fn shelf() -> Result<Vec<Choice>, Problem> {
    serde_json::from_str(include_str!("../shelf.json")).map_err(|_| Problem::Invalid)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Act {
    PrepareWindows,
    Install(String),
    Shelf { key: String, language: String },
    Remove(String),
    Update(Option<String>),
    Repair,
    Launch(String),
    Close(String),
    Launcher { id: String, put: bool },
}

fn locale(family: Family, language: &str) -> Result<&str, Problem> {
    use Family::*;
    let variants = match language {
        "en" => return Ok(""),
        "ko" | "ja" | "es" | "fr" | "de" | "it" | "ru" | "pl" | "tr" | "vi" | "id" | "th"
        | "hi" | "ar" => return Ok(language),
        "zh-Hans" => ["zh-cn", "zh_cn", "zh_CN"],
        "zh-Hant" => ["zh-tw", "zh_tw", "zh_TW"],
        "pt-BR" => ["pt-br", "pt_br", "pt_BR"],
        _ => return Err(Problem::Invalid),
    };
    Ok(match family {
        Apt | Pacman => variants[0],
        Apk2 | Apk3 => variants[1],
        Zypper => variants[2],
        Dnf4 | Dnf5 => language,
    })
}

impl Act {
    pub(super) fn names(&self, family: Family) -> Result<Vec<String>, Problem> {
        match self {
            Self::Install(name) | Self::Remove(name) | Self::Update(Some(name)) => {
                Ok(vec![name.clone()])
            }
            Self::PrepareWindows => Ok(prepare(family)
                .split_whitespace()
                .map(str::to_owned)
                .collect()),
            Self::Shelf { key, language } => {
                let lang = locale(family, language)?;
                let choice = shelf()?
                    .into_iter()
                    .find(|item| item.key == *key)
                    .ok_or(Problem::Missing)?;
                let mut names = vec![
                    choice
                        .packages
                        .get(&family)
                        .ok_or(Problem::Missing)?
                        .clone(),
                ];
                if let Some(extras) = choice.extras.get(&family) {
                    for extra in extras {
                        if lang.is_empty() && extra.contains("{lang}") {
                            continue;
                        }
                        names.push(extra.replace("{lang}", lang));
                    }
                }
                if names.iter().any(|p| !valid_package(p)) {
                    return Err(Problem::Invalid);
                }
                Ok(names)
            }
            _ => Ok(Vec::new()),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Changes {
    pub packages: Vec<Package>,
    pub goes: Vec<Package>,
    pub download: Option<u64>,
    /// Negative when the change frees space.
    pub disk: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub act: Act,
    pub changes: Changes,
    pub free: Option<u64>,
}

impl Plan {
    pub fn warning(&self) -> Option<&'static str> {
        match self.act {
            Act::Close(_) => Some("apps_close_loss"),
            _ if !self.changes.goes.is_empty() => Some("apps_keeps_home"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Problem {
    Access(super::super::shell::Lack),
    Off,
    NoAnswer,
    Busy,
    Invalid,
    Missing,
    Protected(String),
    Snap(String),
    NoSpace,
    NoFile,
    WindowMissing,
    WindowLimit,
    Graphics,
    WindowInstall,
    WindowArchitecture,
    WindowClosed,
    AllOnly,
    RepairNeeded,
    Loading(super::Job),
    Working(super::Job),
    X11,
    Changed(Box<Plan>),
    /// The app stopped right after it opened. The lines are what it printed.
    Ended(Vec<String>),
    /// The app refuses to run as root, and the sandbox has no other account for it.
    Root(Vec<String>),
    Program(Vec<String>),
}

impl Problem {
    /// What the program printed. A person asks for it; it is not the message.
    pub fn details(&self) -> &[String] {
        match self {
            Self::Ended(lines) | Self::Root(lines) | Self::Program(lines) => lines,
            _ => &[],
        }
    }

    pub fn key(&self) -> Option<&'static str> {
        Some(match self {
            Self::Off => "guest.off",
            Self::NoAnswer => "apps_no_answer",
            Self::Busy => "apps_busy",
            Self::Loading(_) => "apps_loading",
            Self::Working(_) => "apps_working",
            Self::X11 => "apps_x11",
            Self::Invalid => "apps_invalid",
            Self::Missing => "guest.unknown",
            Self::Protected(_) => "apps_protected",
            Self::Snap(_) => "apps_snap",
            Self::NoSpace => "apps_space",
            Self::WindowMissing => "guest.window_missing",
            Self::WindowLimit => "guest.window_limit",
            Self::Graphics => "guest.window_graphics",
            Self::WindowInstall => "guest.window_install",
            Self::WindowArchitecture => "guest.window_arch",
            Self::WindowClosed => "guest.window_closed",
            Self::Ended(_) => "guest.window_ended",
            Self::Root(_) => "guest.window_root",
            Self::NoFile => "apps_no_file",
            Self::AllOnly => "apps_all_only",
            Self::RepairNeeded => "apps_repair",
            Self::Changed(_) => "apps_changed",
            Self::Access(_) | Self::Program(_) => return None,
        })
    }
}

pub fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub(super) fn valid_package(name: &str) -> bool {
    name.len() <= 200
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+._:-".contains(&b))
}

pub(super) fn prepare(family: Family) -> &'static str {
    match family {
        Family::Apt => "dbus fonts-noto-cjk fonts-noto-core adwaita-icon-theme",
        Family::Dnf4 | Family::Dnf5 => {
            "dbus-daemon google-noto-sans-fonts google-noto-sans-cjk-fonts google-noto-sans-arabic-fonts google-noto-sans-devanagari-fonts google-noto-sans-thai-fonts adwaita-icon-theme"
        }
        Family::Apk2 | Family::Apk3 => {
            "dbus font-noto font-noto-cjk font-noto-arabic font-noto-devanagari font-noto-thai adwaita-icon-theme"
        }
        Family::Zypper => {
            "dbus-1 google-noto-sans-fonts google-noto-sans-cjk-fonts google-noto-sans-arabic-fonts google-noto-sans-devanagari-fonts google-noto-sans-thai-fonts adwaita-icon-theme"
        }
        Family::Pacman => "dbus noto-fonts-cjk noto-fonts adwaita-icon-theme pacman-contrib",
    }
}

pub(super) fn protected(family: Family, name: &str) -> bool {
    let name = name.split(':').next().unwrap_or_default();
    matches!(
        name,
        "dbus"
            | "dbus-daemon"
            | "dbus-broker"
            | "dbus-user-session"
            | "dbus-x11"
            | "openssh"
            | "openssh-server"
            | "openssh-server-common"
            | "init"
            | "openrc"
            | "sysvinit"
            | "systemd"
            | "systemd-sysv"
            | "sh"
            | "dash"
            | "bash"
            | "busybox"
            | "apt"
            | "dpkg"
            | "dnf"
            | "dnf5"
            | "rpm"
            | "apk-tools"
            | "zypper"
            | "pacman"
            | "podbag"
            | "firecrab"
    ) || prepare(family).split_whitespace().any(|p| name == p)
}

pub(super) fn check(family: Family, act: &Act) -> Result<(), Problem> {
    match act {
        Act::Install(p) | Act::Remove(p) | Act::Update(Some(p)) if !valid_package(p) => {
            Err(Problem::Invalid)
        }
        Act::Remove(p) if protected(family, p) => Err(Problem::Protected(p.clone())),
        Act::Update(Some(_)) if family == Family::Pacman => Err(Problem::AllOnly),
        Act::Launch(id) | Act::Close(id) | Act::Launcher { id, .. } if !valid_id(id) => {
            Err(Problem::Invalid)
        }
        Act::Repair if !matches!(family, Family::Apt | Family::Pacman) => Err(Problem::Invalid),
        _ => Ok(()),
    }
}
