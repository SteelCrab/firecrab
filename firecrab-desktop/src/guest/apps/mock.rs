use super::{Act, App, Changes, Family, Found, Package, Plan, Problem, Run, check, prepare, shelf};
use crate::words::Words;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Switch {
    #[default]
    Ready,
    Never,
    Slow,
    Asleep,
    NoPodbag,
    Kernel,
    Changed,
}

pub struct Mock {
    pub family: Family,
    pub switch: Switch,
    pub on: bool,
    pub prepared: bool,
    pub needs_repair: bool,
    pub now: u64,
    rows: Vec<App>,
    words: Words,
    revised: bool,
}

const MB: u64 = 1_000_000;

impl Mock {
    pub fn sample(vm: &str, ko: bool, now: u64) -> Self {
        let words = if ko { Words::KO } else { Words::EN };
        let mut mock = Self {
            family: match vm {
                "web-test" => Family::Dnf5,
                "build" => Family::Apk3,
                _ => Family::Apt,
            },
            on: vm != "legacy",
            prepared: matches!(vm, "dev" | "web-test"),
            needs_repair: false,
            switch: Switch::Ready,
            rows: Vec::new(),
            words,
            revised: false,
            now,
        };
        let rows: &[_] = match vm {
            "dev" => &[
                (
                    "org.gnome.TextEditor",
                    words.t("apps_editor_name"),
                    "gnome-text-editor",
                    "",
                    4,
                    true,
                    12,
                    74,
                ),
                ("gimp", "GIMP", "gimp", "3.0", 312, true, 0, 0),
                ("xterm", "XTerm", "xterm", "398", 1, false, 0, 0),
                (
                    "libreoffice-writer",
                    "LibreOffice Writer",
                    "libreoffice-writer",
                    "26.2.1",
                    780,
                    false,
                    0,
                    0,
                ),
                (
                    "org.gnome.Calculator",
                    words.t("apps_calculator_name"),
                    "gnome-calculator",
                    "",
                    3,
                    false,
                    0,
                    0,
                ),
            ],
            "web-test" => &[
                (
                    "org.inkscape.Inkscape",
                    "Inkscape",
                    "inkscape",
                    "1.4",
                    402,
                    false,
                    60,
                    318,
                ),
                (
                    "org.gnome.Loupe",
                    words.t("apps_viewer_name"),
                    "loupe",
                    "",
                    16,
                    false,
                    0,
                    0,
                ),
            ],
            _ => &[],
        };
        for &(id, name, package, version, size, pinned, minutes, memory) in rows {
            mock.rows.push(App {
                id: id.into(),
                name: name.into(),
                package: Some(package.into()),
                version: (!version.is_empty()).then(|| version.into()),
                bytes: Some(size * MB),
                ours: Some(true),
                since: Some(now.saturating_sub(86400)),
                in_launcher: pinned,
                categories: if id == "xterm" {
                    vec!["System".into(), "TerminalEmulator".into()]
                } else {
                    Vec::new()
                },
                runs: (minutes > 0).then(|| Run {
                    since: now.saturating_sub(minutes * 60),
                    memory: memory * MB,
                    windows: Some(1),
                }),
                update: (package == "libreoffice-writer").then(|| "26.2.3".into()),
                ..App::default()
            });
        }
        mock
    }

    fn ready(&self) -> Result<(), Problem> {
        if !self.on {
            return Err(Problem::Off);
        }
        match self.switch {
            Switch::Never => return Err(Problem::NoAnswer),
            Switch::Slow => std::thread::sleep(std::time::Duration::from_secs(5)),
            _ => {}
        }
        Ok(())
    }

    pub fn installed(&self) -> Result<Vec<App>, Problem> {
        self.ready()?;
        Ok(self.rows.clone())
    }

    pub fn find(&self, text: &str) -> Result<Vec<Found>, Problem> {
        self.ready()?;
        let mut found = Vec::new();
        for item in shelf()? {
            let Some(name) = item.packages.get(&self.family) else {
                continue;
            };
            if !super::search::matches(
                text,
                &format!("{} {name} {}", item.name, self.words.t(item.kind)),
            ) {
                continue;
            }
            let size = match item.key.as_str() {
                "gimp" => 312,
                "inkscape" => 402,
                "calc" => 760,
                "browser" => 96,
                "files" => 28,
                "pdf" => 19,
                "editor" => 4,
                "calculator" => 3,
                "viewer" => 16,
                "writer" => 780,
                _ => 12,
            };
            found.push(Found {
                shelf: None,
                package: Package {
                    name: name.clone(),
                    version: "1.0".into(),
                    bytes: Some(size * MB),
                },
                about: self.words.t(item.kind).into(),
                has_window: true,
                snap: false,
            });
        }
        Ok(found)
    }

    pub fn updates(&self) -> Result<Vec<Package>, Problem> {
        self.ready()?;
        Ok(self
            .rows
            .iter()
            .filter_map(|app| {
                Some(Package {
                    name: app.package.clone()?,
                    version: app.update.clone()?,
                    bytes: Some(41 * MB),
                })
            })
            .collect())
    }

    pub fn plan(&self, act: &Act) -> Result<Plan, Problem> {
        check(self.family, act)?;
        if self.needs_repair && !matches!(act, Act::Repair) {
            return Err(Problem::RepairNeeded);
        }
        let mut changes = Changes::default();
        match act {
            Act::Install(_) | Act::Shelf { .. } => {
                let requested = act.names(self.family)?;
                let (name, extras) = requested.split_first().ok_or(Problem::Invalid)?;
                let hit = self
                    .find(name)?
                    .into_iter()
                    .find(|p| p.package.name == *name)
                    .ok_or(Problem::Missing)?;
                changes.download = hit.package.bytes;
                changes.disk = hit.package.bytes.map(|n| n as i64);
                changes.packages.push(hit.package);
                changes.packages.extend(extras.iter().map(|name| Package {
                    name: name.clone(),
                    ..Package::default()
                }));
            }
            Act::Update(name) => {
                changes.packages = self
                    .updates()?
                    .into_iter()
                    .filter(|p| name.as_ref().is_none_or(|n| n == &p.name))
                    .collect();
                changes.download = changes.packages.iter().map(|p| p.bytes).sum();
            }
            _ => {
                self.ready()?;
                match act {
                    Act::PrepareWindows => {
                        changes.packages = prepare(self.family)
                            .split_whitespace()
                            .map(|name| Package {
                                name: name.into(),
                                ..Package::default()
                            })
                            .collect()
                    }
                    Act::Remove(name) => {
                        let row = self
                            .rows
                            .iter()
                            .find(|a| a.package.as_ref() == Some(name))
                            .ok_or(Problem::Missing)?;
                        changes.goes.push(Package {
                            name: name.clone(),
                            version: row.version.clone().unwrap_or_default(),
                            bytes: row.bytes,
                        });
                        changes.disk = row.bytes.map(|n| -(n as i64));
                    }
                    Act::Launch(id) | Act::Close(id) | Act::Launcher { id, .. }
                        if !self.rows.iter().any(|a| &a.id == id) =>
                    {
                        return Err(Problem::Missing);
                    }
                    _ => {}
                }
            }
        }
        if self.revised && !changes.packages.is_empty() {
            changes.packages[0].version.push_str("-1");
        }
        Ok(Plan {
            act: act.clone(),
            changes,
            free: Some(4096 * MB),
        })
    }

    pub fn apply(&mut self, plan: &Plan) -> Result<(), Problem> {
        let mut current = self.plan(&plan.act)?;
        if self.switch == Switch::Changed {
            self.switch = Switch::Ready;
            if let Some(row) = self
                .rows
                .iter_mut()
                .find(|a| a.package == current.changes.goes.first().map(|p| p.name.clone()))
            {
                row.version = Some("4.0".into());
                current = self.plan(&plan.act)?;
            } else {
                self.revised = !self.revised;
                current = self.plan(&plan.act)?;
            }
        }
        if &current != plan {
            return Err(Problem::Changed(Box::new(current)));
        }
        match &plan.act {
            Act::PrepareWindows => self.prepared = true,
            Act::Repair => self.needs_repair = false,
            Act::Install(_) | Act::Shelf { .. } => {
                let name = &plan.changes.packages.first().ok_or(Problem::Invalid)?.name;
                let item = shelf()?
                    .into_iter()
                    .find(|i| i.packages.get(&self.family) == Some(name))
                    .ok_or(Problem::Missing)?;
                if !self.rows.iter().any(|a| a.package.as_ref() == Some(name)) {
                    let display = item.title(self.words);
                    self.rows.push(App {
                        id: name.clone(),
                        name: display.into(),
                        package: Some(name.clone()),
                        version: plan.changes.packages.first().map(|p| p.version.clone()),
                        bytes: plan.changes.disk.map(i64::unsigned_abs),
                        ours: Some(true),
                        since: Some(self.now),
                        ..App::default()
                    });
                }
            }
            Act::Remove(name) => self.rows.retain(|a| a.package.as_ref() != Some(name)),
            Act::Update(name) => {
                for row in &mut self.rows {
                    if name
                        .as_ref()
                        .is_none_or(|n| Some(n) == row.package.as_ref())
                        && row.update.is_some()
                    {
                        row.version = row.update.take();
                    }
                }
            }
            Act::Launch(id) | Act::Close(id) | Act::Launcher { id, .. } => {
                let row = self
                    .rows
                    .iter_mut()
                    .find(|a| &a.id == id)
                    .ok_or(Problem::Missing)?;
                match plan.act {
                    Act::Launch(_) => {
                        row.runs = Some(Run {
                            since: self.now,
                            memory: 74 * MB,
                            windows: Some(1),
                        })
                    }
                    Act::Close(_) => row.runs = None,
                    Act::Launcher { put, .. } => row.in_launcher = put,
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
