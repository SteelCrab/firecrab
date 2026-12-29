use serde::Deserialize;
use serde_json::{Value, json};

use crate::guest::apps::Act as App;
use crate::guest::podbag::{self, Act as Pod, Compose, Port};
use crate::session::inside::{Act, Draft, Key, Pages};
use crate::web::{State, commands};
use crate::words::Words;

use super::{Event, Inside};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    inside: Option<serde_json::Number>,
    outside: Option<serde_json::Number>,
}

// Zero lets Draft report a port problem in the form's language.
fn port(input: Option<serde_json::Number>) -> u16 {
    input
        .and_then(|n| n.as_u64())
        .and_then(|n| n.try_into().ok())
        .unwrap_or_default()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::web) struct Settings {
    name: String,
    ports: Vec<Mapping>,
    data_at: Option<String>,
    memory: Option<u32>,
    #[serde(default)]
    environment: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    pub vm: String,
    image: String,
    fields: Option<Settings>,
}

fn draft(pages: &Pages, vm: &str, image: String, fields: Option<Settings>) -> Draft {
    let mut draft = pages.draft(vm);
    draft.typed(image);
    if let Some(settings) = fields {
        let fields = draft.fields_mut();
        fields.name = settings.name;
        fields.ports = settings
            .ports
            .into_iter()
            .map(|p| Port::tcp(port(p.outside), port(p.inside)))
            .collect();
        fields.data_at = settings.data_at;
        fields.memory_mib = settings.memory.map(|n| n.to_string()).unwrap_or_default();
        fields.environment = settings.environment;
    }
    draft
}

impl Edit {
    pub(super) fn answer(self, pages: &Pages, words: Words) -> Value {
        let draft = draft(pages, &self.vm, self.image, self.fields);
        let fields = draft.fields();
        let ports = fields
            .ports
            .iter()
            .map(|p| json!({"inside":p.inside,"outside":p.outside}))
            .collect::<Vec<_>>();
        let suggestions = draft
            .suggestions()
            .iter()
            .take(8)
            .map(|row| commands::suggestion(row, words))
            .collect::<Vec<_>>();
        json!({"summary":draft.summed(),"problems":draft.problems(),"suggestions":suggestions,
            "fields":{"name":fields.name,"ports":ports,"dataAt":fields.data_at,"memory":fields.limit_mib()}})
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::web) enum Task {
    Refresh {},
    Measure {},
    Check {},
    Create {
        image: String,
        fields: Option<Settings>,
    },
    Start {
        name: String,
    },
    Stop {
        name: String,
    },
    Restart {
        name: String,
    },
    Remove {
        name: String,
    },
    Address {
        name: String,
        port: u16,
        browser: bool,
    },
    Terminal {
        name: String,
    },
    TerminalWindow {
        name: String,
    },
    Processes {
        name: String,
    },
    Pull {
        name: String,
    },
    RemoveImage {
        name: String,
    },
    CreateVolume {
        name: String,
    },
    RemoveVolume {
        name: String,
    },
    RemoveNetwork {
        name: String,
    },
    Clean {
        what: String,
    },
    Up {
        name: String,
        file: String,
    },
    Down {
        name: String,
        file: String,
    },
    StopProject {
        name: String,
    },
    RemoveProjectData {
        name: String,
    },
    Prepare {},
    Update {},
    AutoStart {
        on: bool,
    },
    PrepareWindows {},
    Repair {},
    Launch {
        name: String,
    },
    LaunchWindow {
        name: String,
    },
    Close {
        name: String,
    },
    Install {
        name: String,
    },
    Shelf {
        key: String,
    },
    Uninstall {
        name: String,
    },
    Launcher {
        name: String,
        put: bool,
    },
    Upgrade {
        name: Option<String>,
    },
    Find {
        name: String,
    },
    Data {
        id: u64,
        ticket: u64,
        on: bool,
    },
    Go {
        id: u64,
        ticket: u64,
    },
    Cancel {
        id: u64,
    },
    Dismiss {
        id: u64,
    },
}

impl Task {
    fn offered(&self, pages: &Pages, vm: &str) -> bool {
        use Task::*;
        use podbag::State::{Running, Stopped};
        let containers = || pages.containers(vm).known().unwrap_or_default();
        let apps = || pages.apps(vm).known().unwrap_or_default();
        match self {
            Start { name } => containers()
                .iter()
                .any(|c| c.name == *name && matches!(c.state, Stopped { .. })),
            Stop { name } | Terminal { name } | TerminalWindow { name } => containers()
                .iter()
                .any(|c| c.name == *name && c.state == Running),
            Restart { name } | Remove { name } | Processes { name } => containers()
                .iter()
                .any(|c| c.name == *name && !name.is_empty()),
            Launch { name } => apps().iter().any(|a| a.id == *name),
            LaunchWindow { name } => apps().iter().any(|a| a.id == *name && a.is_terminal()),
            Close { name } => apps().iter().any(|a| a.id == *name && a.runs.is_some()),
            Launcher { name, put } => apps()
                .iter()
                .any(|a| a.id == *name && a.in_launcher != *put),
            Uninstall { name } => apps().iter().any(|a| a.package.as_ref() == Some(name)),
            Upgrade { name: Some(name) } => {
                apps()
                    .iter()
                    .any(|a| a.package.as_ref() == Some(name) && a.update.is_some())
                    || pages
                        .updates(vm)
                        .known()
                        .is_some_and(|rows| rows.iter().any(|p| p.name == *name))
            }
            Upgrade { name: None } => pages
                .updates(vm)
                .known()
                .is_some_and(|rows| !rows.is_empty()),
            Install { name } => pages
                .apps(vm)
                .known()
                .is_some_and(|rows| !rows.iter().any(|a| a.package.as_ref() == Some(name))),
            _ => true,
        }
    }

    fn act(self) -> Option<Act> {
        use Task::*;
        Some(match self {
            Start { name } => Pod::Start(name).into(),
            Stop { name } => Pod::Stop(name).into(),
            Restart { name } => Pod::Restart(name).into(),
            Remove { name } => Pod::Remove { name, data: false }.into(),
            Terminal { name } | TerminalWindow { name } => Act::Terminal(name),
            Processes { name } => Act::Processes(name),
            Pull { name } => Pod::Pull(name).into(),
            RemoveImage { name } => Pod::RemoveImage(name).into(),
            CreateVolume { name } => Pod::CreateVolume(name).into(),
            RemoveVolume { name } => Pod::RemoveVolume(name).into(),
            RemoveNetwork { name } => Pod::RemoveNetwork(name).into(),
            Clean { what } => Pod::Clean(match what.as_str() {
                "containers" => podbag::What::Containers,
                "images" => podbag::What::Images,
                "volumes" => podbag::What::Volumes,
                "networks" => podbag::What::Networks,
                _ => return None,
            })
            .into(),
            Up { name, file } => Pod::Up(Compose { name, file }).into(),
            Down { name, file } => Pod::Down(Compose { name, file }).into(),
            StopProject { name } => Pod::StopProject(name).into(),
            RemoveProjectData { name } => Pod::RemoveProjectData(name).into(),
            Check {} => Pod::Check.into(),
            Prepare {} => Pod::Prepare.into(),
            Update {} => Pod::Update.into(),
            AutoStart { on } => Pod::StartWithSandbox(on).into(),
            PrepareWindows {} => App::PrepareWindows.into(),
            Repair {} => App::Repair.into(),
            Launch { name } | LaunchWindow { name } => App::Launch(name).into(),
            Close { name } => App::Close(name).into(),
            Install { name } => App::Install(name).into(),
            Uninstall { name } => App::Remove(name).into(),
            Launcher { name, put } => App::Launcher { id: name, put }.into(),
            Upgrade { name } => App::Update(name).into(),
            Find { name } => Act::Find(name),
            _ => return None,
        })
    }
}

impl State {
    pub(in crate::web) fn guest(&mut self, tab: &str, vm: &str, task: Task) -> Result<Value, u16> {
        if !matches!(
            task,
            Task::Dismiss { .. } | Task::Cancel { .. } | Task::Go { .. } | Task::Data { .. }
        ) && (self
            .session
            .vm(vm)
            .is_none_or(|sandbox| sandbox.state != crate::host::VmState::Running)
            || !task.offered(&self.session.inside, vm))
        {
            return Err(409);
        }
        if let Task::Address { name, port, .. } = &task
            && matches!(name.as_str(), "127.0.0.1" | "::1")
        {
            let vm = self.session.vm(vm).ok_or(409_u16)?;
            if !self.session.port_rows(vm).iter().any(|row| {
                row.local == Some(name.as_str()) && row.guest == *port && row.rule.is_none()
            }) {
                return Err(409);
            }
        }
        if matches!(task, Task::Launch { .. } | Task::Terminal { .. })
            && !self.inside.tabs.contains_key(tab)
        {
            return Err(409);
        }
        if let Task::Launch { name } = &task
            && self
                .session
                .inside
                .apps(vm)
                .known()
                .is_some_and(|rows| rows.iter().any(|app| app.id == *name && app.is_terminal()))
        {
            return self.show_terminal(vm, crate::terminals::Kind::Shell);
        }
        if let Task::Terminal { name } = &task
            && !self.session.terminals.ready()
        {
            return Ok(json!({"terminal":{"vm":vm,"container":name}}));
        }
        if matches!(task, Task::TerminalWindow { .. }) {
            if self.session.terminals.ready() {
                return Err(409);
            }
            self.inside.sample = self.host.guests().sample_podbag().is_some();
        }
        let answer = self
            .inside
            .run(&mut self.session.inside, tab, vm, task, self.session.words);
        self.publish();
        answer
    }
}

fn has_port(pages: &Pages, vm: &str, name: &str, port: u16) -> bool {
    pages
        .containers(vm)
        .known()
        .unwrap_or_default()
        .iter()
        .filter(|row| row.name == name && row.state == podbag::State::Running)
        .flat_map(|row| row.ports.iter().flatten())
        .any(|p| p.protocol == "tcp" && p.outside == port && port != 0)
}

impl Inside {
    fn event(&mut self, vm: &str, id: u64) -> Result<&mut Event, u16> {
        self.events
            .iter_mut()
            .find(|e| e.id == id && e.key.vm == vm)
            .ok_or(409)
    }

    fn plan(&mut self, tab: &str, vm: &str, id: u64, ticket: u64) -> Result<&mut Event, u16> {
        let event = self.event(vm, id)?;
        if event.owner.as_deref() != Some(tab)
            || event.answer["ticket"] != ticket
            || event.answer["type"] != "plan"
        {
            return Err(409);
        }
        Ok(event)
    }

    fn watch(&mut self, tab: &str, key: Key, window: bool) -> u64 {
        if key.reads_processes() {
            self.events
                .retain(|e| e.key.vm != key.vm || e.key.name != key.name);
        }
        if key.name == "@find" {
            for event in &mut self.events {
                if event.key.vm == key.vm && event.key.name == key.name && event.answer.is_null() {
                    event.answer = json!({"type":"found","rows":[]});
                }
            }
        }
        self.serial += 1;
        self.events.push_back(Event {
            owner: Some(tab.into()),
            window,
            id: self.serial,
            key,
            answer: Value::Null,
        });
        self.serial
    }

    fn run(
        &mut self,
        pages: &mut Pages,
        tab: &str,
        vm: &str,
        task: Task,
        words: Words,
    ) -> Result<Value, u16> {
        use Task::*;
        let window = matches!(task, TerminalWindow { .. });
        let act = match task {
            Measure {}
                if !self.tabs.values().any(|watch| {
                    watch.what == super::What::Podbag(crate::nav::Tab::Volumes)
                        && watch.vm.as_deref().is_none_or(|id| id == vm)
                }) =>
            {
                return Err(409);
            }
            Refresh {} | Measure {} => {
                pages.refresh(vm);
                return Ok(Value::Null);
            }
            Cancel { id } | Dismiss { id } => {
                let event = self.event(vm, id)?;
                if matches!(task, Cancel { .. }) {
                    if event.owner.as_deref() != Some(tab)
                        || !(event.answer["type"] == "plan" || pages.checking_packages(&event.key))
                    {
                        return Err(409);
                    }
                    pages.stop(&event.key);
                } else if event.answer.is_null() || event.answer["type"] == "plan" {
                    return Err(409);
                }
                pages.dismiss(&event.key);
                self.events.retain(|e| e.id != id);
                return Ok(Value::Null);
            }
            Data { id, ticket, on } => {
                let event = self.plan(tab, vm, id, ticket)?;
                let Some(key) = pages.data(&event.key, on) else {
                    pages.stop(&event.key);
                    self.events.retain(|e| e.id != id);
                    return Err(409);
                };
                event.key = key;
                event.answer = Value::Null;
                return Ok(json!({"id":id}));
            }
            Go { id, ticket } => {
                let event = self.plan(tab, vm, id, ticket)?;
                if !pages.go(&event.key) {
                    pages.stop(&event.key);
                    self.events.retain(|e| e.id != id);
                    return Err(409);
                }
                event.answer = Value::Null;
                return Ok(json!({"id":id}));
            }
            Create { image, fields } => match draft(pages, vm, image, fields).finish() {
                Ok(act) => act,
                Err(problems) => return Ok(json!({"problems":problems})),
            },
            Address {
                name,
                port,
                browser,
            } => {
                if !matches!(name.as_str(), "127.0.0.1" | "::1")
                    && !has_port(pages, vm, &name, port)
                {
                    return Err(409);
                }
                Act::Address {
                    name,
                    port,
                    browser,
                }
            }
            Shelf { key } => {
                let programs = pages
                    .programs(vm, crate::nav::Shelf::Add)
                    .known()
                    .ok_or(409_u16)?;
                let card = programs
                    .shelf
                    .iter()
                    .flatten()
                    .find(|card| card.key == key)
                    .ok_or(409_u16)?;
                let package = card.packages.get(&programs.family).ok_or(409_u16)?;
                if programs
                    .rows
                    .iter()
                    .any(|app| app.package.as_ref() == Some(package))
                {
                    return Err(409);
                }
                card.install(words.lang.tag()).into()
            }
            _ => task.act().ok_or(400_u16)?,
        };
        // The explicit window button is on the terminal tab, after leaving the container list.
        if tab.is_empty() || !window && !self.tabs.contains_key(tab) {
            return Err(409);
        }
        // Only the response to this request can contain a generated password.
        let secret = act.secret().map(|(_, value)| value.expose().to_owned());
        let preview = if let Act::Find(query) = &act {
            Some(super::news::hits(&pages.shelf_hits(vm, query)))
        } else {
            None
        };
        let key = pages.act(vm, act).ok_or(409_u16)?;
        let secret = secret.map(|value| json!({"value":value,"container":key.name}));
        Ok(json!({"id":self.watch(tab,key,window),"secret":secret,"preview":preview}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mock::Mock,
        session::{Jobs, Session},
    };

    fn sample() -> Pages {
        let mut session =
            Session::new(std::sync::Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        session.inside
    }

    #[test]
    fn dismissing_a_process_failure_does_not_uncover_an_older_list() {
        let pages = &mut sample();
        let mut inside = Inside::default();
        let key = pages.read_processes("1", "web").unwrap();
        let id = inside.watch("first", key, false);
        inside.event("1", id).unwrap().answer = json!({"type":"processes","lines":["PID 123"]});
        let key = pages.read_processes("1", "web").unwrap();
        let next = inside.watch("first", key, false);
        inside.event("1", next).unwrap().answer = json!({"type":"failed"});
        inside
            .run(pages, "first", "1", Task::Dismiss { id: next }, Words::EN)
            .unwrap();
        assert!(inside.events.is_empty());
    }

    #[test]
    fn replacing_a_search_completes_the_previous_waiter() {
        let pages = &mut sample();
        let mut inside = Inside::default();
        let key = pages.act("1", Act::Find("edit".into())).unwrap();
        let first = inside.watch("first", key.clone(), false);
        inside.watch("second", key, false);
        assert_eq!(inside.event("1", first).unwrap().answer["type"], "found");
    }

    #[test]
    fn only_the_owner_can_cancel_a_package_check_before_the_plan_arrives() {
        let pages = &mut sample();
        let mut inside = Inside::default();
        let key = pages.act("1", App::Install("foot".into())).unwrap();
        let id = inside.watch("one", key.clone(), false);
        assert_eq!(
            inside.run(pages, "other", "1", Task::Cancel { id }, Words::EN),
            Err(409)
        );
        assert!(pages.checking_packages(&key));
        inside
            .run(pages, "one", "1", Task::Cancel { id }, Words::EN)
            .unwrap();
        assert!(!pages.checking_packages(&key));
        assert!(inside.events.is_empty());
        assert!(pages.news().is_empty());
    }

    #[test]
    fn only_the_owner_can_clear_a_refused_plan() {
        let pages = &mut sample();
        let mut inside = Inside::default();
        let key = pages
            .plan(
                "1",
                Pod::Remove {
                    name: "db".into(),
                    data: false,
                },
            )
            .unwrap();
        let id = inside.watch("one", key.clone(), false);
        inside.event("1", id).unwrap().answer = json!({"type":"plan","ticket":7});
        pages.stop(&key);
        for tab in ["other", "one"] {
            assert!(inside.event("1", id).is_ok());
            assert_eq!(
                inside.run(pages, tab, "1", Task::Go { id, ticket: 7 }, Words::EN),
                Err(409)
            );
        }
        assert!(inside.event("1", id).is_err());
    }
}
