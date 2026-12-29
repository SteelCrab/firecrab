//! Requests that may touch the disk. Only the session starts commands.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::create::Source;
use crate::folders;
use crate::host::{Action, Folder, Keep, NewSandbox, Trouble, short_path, valid_name};
use crate::session::key_of;

use super::{State, lock};

// Downloads use static references. Keep the exact versions from the offline index.
pub(super) fn download(reference: &str) -> Option<Source<'static>> {
    static LINUX: LazyLock<BTreeMap<String, &'static str>> = LazyLock::new(|| {
        let mut entries = BTreeMap::new();
        for image in crate::images::all() {
            if image.kind != crate::images::Kind::Linux || !image.fits(std::env::consts::ARCH) {
                continue;
            }
            entries.insert(image.reference.to_owned(), image.name);
            let repo = image
                .reference
                .rsplit_once(':')
                .map_or(image.reference, |(repo, _)| repo);
            for tag in &image.tags {
                entries.insert(format!("{repo}:{tag}"), image.name);
            }
        }
        entries
    });
    let (reference, name) = LINUX.get_key_value(reference)?;
    Some(Source::Download(name, reference))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Ask {
    Kernel {
        task: crate::session::kernels::Action,
    },
    ImportImage {
        reference: String,
    },
    DeleteImages {
        aliases: Vec<String>,
    },
    Ssh {
        task: crate::session::ssh::Act,
    },
    SaveNetwork {
        vm: String,
        form: crate::session::networks::Form,
    },
    RemoveNetwork {
        vm: String,
        network: String,
    },
    Publish {
        vm: String,
        old: Option<crate::session::ports::Rule>,
        new: Option<crate::session::ports::Rule>,
    },
    IgnorePort {
        vm: String,
        port: u16,
    },
    DismissNetworkWarning {
        vm: String,
    },
    EditLimits {},
    Rename {
        vm: String,
        ids: Vec<String>,
        original: String,
        name: String,
    },
    RestartSandbox {
        vm: String,
    },
    SaveEdit {
        draft: crate::session::edit::Draft,
    },
    UndoEdit {
        vm: String,
    },
    RestartEdit {
        vm: String,
    },
    Service {},
    SetupStart {},
    SetupStop {},
    SetupFix {},
    Guest {
        #[serde(skip)]
        tab: String,
        vm: String,
        task: super::inside::Task,
    },
    ChatWidth {
        width: u16,
    },
    Sidebar {
        width: u16,
        narrow: bool,
    },
    ManageMore {
        open: bool,
    },
    CommandLine {
        open: bool,
    },
    Films {
        on: bool,
    },
    Retry {},
    Language {
        tag: String,
    },
    Start {
        vm: String,
    },
    AnswerStop {
        number: u64,
        yes: bool,
    },
    Stop {
        vm: String,
        #[serde(default)]
        confirmed: bool,
    },
    Delete {
        vm: String,
    },
    StopAndDelete {
        vm: String,
        name: String,
    },
    SignInWindow {
        vm: String,
    },
    Terminal {
        vm: String,
        folder: Option<String>,
        /// The terminal of this computer, also where the app has its own.
        #[serde(default)]
        window: bool,
    },
    Connect {
        vm: String,
        path: String,
    },
    Disconnect {
        vm: String,
        folder: String,
    },
    Resolve {
        vm: String,
        folder: String,
        file: String,
        sandbox: bool,
    },
    Choices {},
    Create {
        name: String,
        cpu: u32,
        memory: Option<u32>,
        #[serde(rename = "ramMib")]
        ram_mib: Option<u32>,
        disk: u32,
        image: Option<String>,
        #[serde(default, deserialize_with = "network_id")]
        network: Option<String>,
    },
    Folders {
        path: String,
        #[serde(default)]
        keys: bool,
    },
    Dismiss {
        id: u64,
    },
    Guided {},
    Seen {
        key: String,
    },
    Fold {
        key: String,
        folded: bool,
    },
    Quit {
        id: u64,
        quit: bool,
    },
    Tips {
        on: bool,
    },
    ShowTip {
        open: bool,
    },
    Tip {
        back: bool,
    },
}

fn directory(path: &str) -> Option<PathBuf> {
    let folder = folders::typed(path);
    (!path.trim().is_empty()
        && folder.is_absolute()
        && !folder.components().any(|part| part == Component::ParentDir)
        && folder.is_dir())
    .then_some(folder)
}

// Settings changes are serialized on the action worker, including played films.
pub(super) fn settings(
    state: &Mutex<State>,
    until: Instant,
    change: impl FnOnce(&mut crate::settings::Settings),
) -> Result<Value, u16> {
    let mut state = lock(state);
    if Instant::now() >= until {
        return Err(503);
    }
    state.hints.store_mut().change(change);
    state.publish();
    Ok(Value::Null)
}

fn network_id<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

impl Ask {
    pub fn reads_folders(&self) -> bool {
        matches!(self, Self::Folders { .. } | Self::Connect { .. })
    }

    pub fn run(self, state: &Mutex<State>, until: Instant) -> Result<Value, u16> {
        match self {
            Self::Sidebar { width, narrow } => {
                use crate::nav::{Sidebar, WIDTH_MAX, WIDTH_MIN};
                if !(WIDTH_MIN..=WIDTH_MAX).contains(&width) {
                    return Err(400);
                }
                return settings(state, until, |now| now.sidebar = Sidebar { width, narrow });
            }
            Self::ChatWidth { width } => {
                if !(crate::nav::CHAT_MIN..=crate::nav::CHAT_MAX).contains(&width) {
                    return Err(400);
                }
                return settings(state, until, |now| now.chat_width = width);
            }
            Self::ManageMore { open } => {
                return settings(state, until, |now| now.manage_more = open);
            }
            Self::CommandLine { open } => {
                return settings(state, until, |now| now.command_line = open);
            }
            Self::Films { on } => return settings(state, until, |now| now.films = on),
            Self::Fold { key, folded } => {
                if !super::scene::known(&key) {
                    return Err(400);
                }
                return settings(state, until, |s| s.fold(key, folded));
            }
            Self::Seen { key } => {
                if !super::scene::known(&key) {
                    return Err(400);
                }
                if lock(state)
                    .hints
                    .store_mut()
                    .get()
                    .seen_films
                    .contains(&key)
                {
                    return Ok(Value::Null);
                }
                return settings(state, until, |now| {
                    now.seen_films.insert(key);
                });
            }
            _ => {}
        }
        if self.reads_folders()
            && !matches!(self, Self::Folders { keys: true, .. })
            && lock(state)
                .session
                .snapshot()
                .is_none_or(|snap| !snap.abilities.folder)
        {
            return Err(400);
        }
        let folder = match &self {
            Self::Folders { path, keys: true } => {
                return Ok(json!({"names":folders::key_paths(path)}));
            }
            Self::Folders { path, .. } => {
                let names = folders::inside(path);
                let folder = directory(path).as_deref().map(short_path);
                return Ok(json!({"names": names, "folder": folder}));
            }
            Self::Connect { path, .. } => directory(path),
            _ => None,
        };
        let mut state = lock(state);
        // The wait for a directory or the session may have used up the request.
        if Instant::now() >= until {
            return Err(503);
        }
        match self {
            Self::Connect { vm, .. } => state.connect(vm, folder),
            action => state.ask(action),
        }
    }
}

impl State {
    fn connect(&mut self, vm: String, folder: Option<PathBuf>) -> Result<Value, u16> {
        let folder = folder.ok_or(400_u16)?;
        let snap = self.session.snapshot().ok_or(409_u16)?;
        if !snap.abilities.folder
            || self.session.vm(&vm).is_none()
            || snap
                .folders
                .iter()
                .any(|row| row.vm_id == vm && row.folder == folder)
        {
            return Err(400);
        }
        self.act(Action::Connect { vm, folder })
    }

    fn ask(&mut self, ask: Ask) -> Result<Value, u16> {
        match &ask {
            Ask::Start { vm } if self.session.power_requested(vm, true) => return Ok(Value::Null),
            Ask::Stop { vm, .. } if self.session.power_requested(vm, false) => {
                return Ok(Value::Null);
            }
            _ => {}
        }
        if let Ask::Stop {
            vm,
            confirmed: false,
        } = &ask
            && let Some((title, text)) = self.session.stop_question(vm)
        {
            // The message list also reaches tabs that cannot ask the question.
            self.say(format!("{title} {text}"), true);
            self.publish();
            return Err(428);
        }
        if let Ask::Terminal {
            vm,
            folder,
            window: false,
        } = &ask
        {
            use crate::terminals::Kind;
            let kind = match folder {
                Some(path) => Kind::Folder(self.connected(vm, path).ok_or(400_u16)?.folder.clone()),
                None => Kind::Shell,
            };
            return self.show_terminal(vm, kind);
        }
        let s = &mut self.session;
        match ask {
            Ask::StopAndDelete { vm, name } => {
                let request = s
                    .deletion(&vm)
                    .filter(|r| r.stop && r.name == name)
                    .ok_or(400_u16)?;
                let news = s.confirm_delete(&request);
                self.notices(news);
            }
            Ask::AnswerStop { number, yes } => {
                if s.stop_prompt().is_none_or(|(n, ..)| n != number) {
                    return Err(409);
                }
                for news in s.answer_stop(number, yes) {
                    if let crate::session::News::Said(text, failed) = news {
                        self.say(text, failed);
                    }
                }
            }
            Ask::Stop {
                vm,
                confirmed: true,
            } if s.writing_packages(&vm) => {
                if !self.controls(self.session.vm(&vm).ok_or(400_u16)?).stop {
                    return Err(400);
                }
                let _ = self.session.confirmed_stop(&vm);
            }
            Ask::Kernel { task } => {
                let news = s.kernel_action(task);
                self.notices(news);
            }
            Ask::ImportImage { reference } => {
                if reference.len() > 1024
                    || reference.is_empty()
                    || reference.chars().any(char::is_control)
                {
                    return Err(400);
                }
                s.add_image(&reference);
            }
            Ask::DeleteImages { aliases } => {
                let rows = s.image_rows();
                if aliases.is_empty()
                    || !aliases
                        .iter()
                        .all(|a| rows.iter().any(|row| row.alias == *a && row.unused()))
                {
                    return Err(409);
                }
                s.delete_images(&aliases);
            }
            Ask::Ssh { task } => {
                if !s.ssh_act(task) {
                    return Err(409);
                }
            }
            Ask::SignInWindow { vm } => return self.sign_in_window(vm),
            Ask::Guest { tab, vm, task } => return self.guest(&tab, &vm, task),
            Ask::Language { tag } => {
                let choice = crate::lang::Choice::available()
                    .find(|choice| choice.tag() == tag)
                    .ok_or(400_u16)?;
                self.hints.store_mut().set_language(choice);
                s.set_words(crate::words::Words {
                    lang: choice.lang(),
                });
            }
            Ask::SetupStart {} | Ask::SetupStop {} | Ask::SetupFix {} => {
                let view = s.setup().ok_or(400_u16)?;
                match ask {
                    Ask::SetupStart {} if !view.running && view.button.is_some() => {
                        s.start_setup(false, false)
                    }
                    Ask::SetupStop {} if view.running => s.stop_setup(),
                    Ask::SetupFix {} if view.fix.is_some() => s.start_setup(false, true),
                    _ => return Err(400),
                }
            }
            Ask::SaveNetwork { vm, form } => {
                if s.network_problem(&vm, &form).is_some() {
                    return Err(400);
                }
                let _ = s.save_network(&vm, form);
            }
            Ask::RemoveNetwork { vm, network } => {
                let Some(sandbox) = s.vm(&vm) else {
                    return Err(400);
                };
                if s.network_form(&vm, Some(&network)).is_none()
                    || s.network_view(sandbox).rows.len() < 2
                {
                    return Err(400);
                }
                let _ = s.remove_network(&vm, &network);
            }
            Ask::Publish { vm, old, new } => {
                if !s.can_publish(&vm, old, new) {
                    return Err(400);
                }
                let _ = s.publish(&vm, old, new);
            }
            Ask::IgnorePort { vm, port } => {
                if !s.vm(&vm).is_some_and(|v| {
                    s.port_rows(v)
                        .iter()
                        .any(|r| r.rule.is_none() && r.guest == port)
                }) {
                    return Err(400);
                }
                s.ignore_port(&vm, port);
            }
            Ask::DismissNetworkWarning { vm } => {
                if s.vm(&vm).is_none() {
                    return Err(400);
                }
                s.dismiss_network_warning(&vm);
            }
            Ask::Rename {
                vm,
                ids,
                original,
                name,
            } => {
                let target = s.vm(&vm).ok_or(409_u16)?;
                if target.name != original || ids != s.sandbox_ids() || s.opening(&vm) {
                    return Err(409);
                }
                let mut draft = s.draft(target);
                draft.name = name;
                if !s.can_save_edit(&draft) {
                    return Err(400);
                }
                let news = s.rename(&draft);
                self.notices(news);
            }
            Ask::RestartSandbox { vm } => {
                let target = s.vm(&vm).ok_or(409_u16)?;
                if !s.sandbox_menu(target).iter().any(|entry| {
                    entry.name == crate::session::controls::Control::Restart && entry.enabled
                }) {
                    return Err(409);
                }
                let news = s.restart_sandbox(&vm);
                self.notices(news);
            }
            Ask::EditLimits {} => {
                let _ = s.load_limits();
            }
            Ask::SaveEdit { draft } => {
                if !s.can_save_edit(&draft) {
                    return Err(400);
                }
                let _ = s.save_edit(draft);
            }
            Ask::UndoEdit { vm } => {
                if s.vm(&vm).is_none() || s.is_busy(&vm) {
                    return Err(409);
                }
                s.undo_edit(&vm);
            }
            Ask::RestartEdit { vm } => {
                if !s.pending_edit(&vm) || s.is_busy(&vm) {
                    return Err(409);
                }
                let _ = s.restart_edit(&vm);
            }
            Ask::Retry {} => {
                let _ = s.refresh();
            }
            Ask::Dismiss { id } => self.messages.retain(|message| message.id != id),
            Ask::Guided {} => self.hints.end_guide(),
            Ask::Quit { id, quit } => {
                if self.quitting != Some(id) {
                    return Err(409);
                }
                self.quitting = None;
                self.quit = quit;
            }
            Ask::Tips { on } => self.hints.set_tips_at_start(on),
            Ask::ShowTip { open } => self.hints.show_tips(open),
            Ask::Tip { back } => {
                let place = self.place().ok_or(409_u16)?;
                self.hints.next_tip(&place, back);
            }
            Ask::Choices {} => {
                if s.snapshot().is_none() {
                    return Err(400);
                }
                if !self.loading {
                    self.loading = true;
                    let _ = s.new_sandbox_choices();
                }
            }
            other => return self.act(self.command(other).ok_or(400_u16)?),
        }
        self.publish();
        Ok(Value::Null)
    }

    fn act(&mut self, action: Action) -> Result<Value, u16> {
        if self.session.is_busy(&key_of(&action)) {
            return Err(409);
        }
        let creation = matches!(action, Action::Create(_)).then_some(self.creations + 1);
        let news = self.session.act(action);
        self.notices(news);
        self.publish();
        Ok(json!(creation))
    }

    fn connected(&self, vm: &str, folder: &str) -> Option<&Folder> {
        let snap = self.session.snapshot()?;
        if !snap.abilities.folder || self.session.vm(vm).is_none() {
            return None;
        }
        let row = snap
            .folders
            .iter()
            .find(|row| row.vm_id == vm && row.folder.to_str() == Some(folder))?;
        let action = Action::Disconnect {
            vm: vm.into(),
            folder: row.folder.clone(),
        };
        (!self.session.is_busy(&key_of(&action))).then_some(row)
    }

    fn command(&self, ask: Ask) -> Option<Action> {
        let s = &self.session;
        let can = |id: &str| s.vm(id).map(|vm| self.controls(vm));
        match ask {
            Ask::Service {}
                if matches!(s.state(), Some(Err(Trouble::ServiceOff)))
                    || self
                        .messages
                        .iter()
                        .any(|m| matches!(m.issue.repair, Some(crate::cli::Repair::Service)))
                    || self.commands.needs_service
                    || self.session.service_needed() =>
            {
                Some(Action::StartService)
            }
            Ask::Start { vm } if can(&vm)?.start => Some(Action::Start(vm)),
            Ask::Stop { vm, .. } if can(&vm)?.stop => Some(Action::Stop(vm)),
            Ask::Delete { vm } if can(&vm)?.delete => Some(Action::Delete(vm)),
            Ask::Terminal { vm, folder, .. } if can(&vm)?.terminal => {
                let folder = match folder {
                    Some(path) => Some(self.connected(&vm, &path)?.folder.clone()),
                    None => None,
                };
                Some(Action::Terminal { vm, folder })
            }
            Ask::Disconnect { vm, folder } => {
                let folder = self.connected(&vm, &folder)?.folder.clone();
                Some(Action::Disconnect { vm, folder })
            }
            Ask::Resolve {
                vm,
                folder,
                file,
                sandbox,
            } => {
                let row = self.connected(&vm, &folder)?;
                let path = &row.conflicts.first()?.path;
                if path != &file
                    || path.is_empty()
                    || !Path::new(path)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                {
                    return None;
                }
                let keep = if sandbox {
                    Keep::Sandbox
                } else {
                    Keep::Computer
                };
                Some(Action::Resolve {
                    vm,
                    file: row.folder.join(path),
                    keep,
                })
            }
            Ask::Create {
                name,
                cpu,
                memory,
                ram_mib,
                disk,
                image,
                network,
            } => {
                let ram_mib = match (memory, ram_mib) {
                    (Some(gb), None) => gb.checked_mul(1024)?,
                    (None, Some(mib)) => mib,
                    _ => return None,
                };
                let rules = s.sandbox_rules(1);
                if !valid_name(&name)
                    || s.is_taken(&name)
                    || !rules[0].accepts(cpu)
                    || !rules[1].accepts(ram_mib)
                    || !rules[2].accepts(disk)
                {
                    return None;
                }
                s.snapshot()?;
                let choices = self.choices.as_ref()?.as_ref().ok()?;
                let key = image.as_deref()?;
                let source = match key.strip_prefix("catalog:") {
                    Some(reference) => download(reference)?,
                    None => Source::find(&choices.images, key)?,
                };
                if disk < source.min_disk_gb() {
                    return None;
                }
                let network = match network {
                    Some(id) => {
                        choices.network(choices.networks.iter().position(|net| net.id == id)?)
                    }
                    None => None,
                };
                let image = Some(source.image());
                Some(Action::Create(NewSandbox {
                    name,
                    cpu,
                    ram_mib,
                    disk_gb: disk,
                    image,
                    network,
                }))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[test]
fn confirming_a_changed_sandbox_reports_the_error_and_clears_the_card() {
    use crate::session::{Jobs, Msg};
    use crate::words::Words;
    let mut state = State::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        crate::settings::Store::sample(),
        Words::KO,
    );
    let _ = state.session.refresh();
    let _ = state.session.load_catalog();
    let path = "vm stop";
    let mut form = crate::commands::Form::new(
        state
            .session
            .commands
            .catalog()
            .unwrap()
            .command(path)
            .unwrap(),
    );
    form.set("<VM>", "1");
    state.session.foreign_write("1", Some(form.line()));
    let (number, ..) = state.session.stop_prompt().unwrap();
    let mut snapshot = state.session.snapshot().unwrap().clone();
    snapshot.vms.retain(|vm| vm.id != "1");
    state.hear(Msg::Snapshot(Ok(snapshot)));
    state.ask(Ask::AnswerStop { number, yes: true }).unwrap();
    assert_eq!(
        state.view["messages"][0]["text"],
        Words::KO.fill("stop.changed", &[("sandbox", "dev")])
    );
    assert_eq!(state.view["messages"][0]["failed"], true);
    assert!(state.view["runs"][path].is_null());
    assert!(state.session.commands.can_run(path));
}

#[cfg(test)]
#[test]
fn only_a_confirmed_deletion_forgets_all_browser_tabs_for_that_sandbox() {
    use crate::nav::Section;
    let host = std::sync::Arc::new(crate::mock::Mock::sample());
    let mut state = State::new(
        host.clone(),
        crate::session::Jobs::Inline,
        crate::settings::Store::sample(),
        crate::words::Words::EN,
    );
    let _ = state.session.refresh();
    for tab in ["a", "b"] {
        state.tabs.open(tab.into()).show("2", Section::Images);
    }
    for (error, expected) in [
        (Some("busy".into()), Section::Images),
        (None, Section::Overview),
    ] {
        *host.failure.lock().unwrap() = error;
        state.ask(Ask::Delete { vm: "2".into() }).unwrap();
        for tab in ["a", "b"] {
            assert_eq!(state.tabs.open(tab.into()).section("2"), expected);
        }
    }
}

#[cfg(test)]
#[test]
fn the_page_validates_changes_and_waits_for_a_separate_restart() {
    let mut state = State::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        crate::session::Jobs::Inline,
        crate::settings::Store::sample(),
        crate::words::Words::EN,
    );
    let _ = state.session.refresh();
    state.publish();
    let ask = |a| serde_json::from_value(a).unwrap();
    let mut draft = state.view["vms"][0]["edit"]["draft"].clone();
    assert_eq!(draft["cpu"], 4);
    draft["name"] = "legacy".into();
    assert_eq!(
        state.ask(ask(json!({"action":"saveEdit","draft":draft}))),
        Err(400)
    );
    draft["name"] = "dev-next".into();
    draft["cpu"] = 2.into();
    state
        .ask(ask(json!({"action":"saveEdit","draft":draft})))
        .unwrap();
    assert_eq!(state.view["vms"][0]["edit"]["pending"], true);
    assert_eq!(state.session.vm("1").unwrap().name, "dev-next");
    assert_eq!(state.session.vm("1").unwrap().cpu, 4);
    state
        .ask(ask(json!({"action":"restartEdit","vm":"1"})))
        .unwrap();
    assert_eq!(state.session.vm("1").unwrap().cpu, 2);
    assert_eq!(state.view["vms"][0]["edit"]["pending"], false);
}

#[cfg(test)]
#[test]
fn the_page_refuses_an_invalid_or_unseen_port_and_publishes_without_a_restart() {
    let mut state = State::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        crate::session::Jobs::Inline,
        crate::settings::Store::sample(),
        crate::words::Words::EN,
    );
    let _ = state.session.refresh();
    state.publish();
    let ask = |old: Value, new: Value| {
        serde_json::from_value(json!({"action":"publish","vm":"1","old":old,"new":new})).unwrap()
    };
    let rule = json!({"hostPort":5167,"guestPort":80,"protocol":"tcp"});
    assert_eq!(state.ask(ask(rule.clone(), Value::Null)), Err(400));
    assert_eq!(
        state.ask(ask(Value::Null, json!({"hostPort":0,"guestPort":80}))),
        Err(400)
    );
    state.ask(ask(Value::Null, rule.clone())).unwrap();
    assert_eq!(state.view["vms"][0]["ports"][0]["rule"], rule);
    state.ask(ask(rule, Value::Null)).unwrap();
    assert!(state.session.vm("1").unwrap().port_forwards.is_empty());
}

#[cfg(test)]
#[test]
fn the_page_refuses_to_remove_the_last_network_and_stages_the_address_by_id() {
    let mut state = State::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        crate::session::Jobs::Inline,
        crate::settings::Store::sample(),
        crate::words::Words::EN,
    );
    let _ = state.session.refresh();
    let _ = state.session.watch_networks("1", std::time::Instant::now());
    state.publish();
    let ask = |a| serde_json::from_value(a).unwrap();
    let rows = &state.view["vms"][0]["networks"]["rows"];
    assert_eq!(rows[0]["name"], "sandbox");
    assert_eq!(
        state.ask(ask(
            json!({"action":"removeNetwork","vm":"1","network":"n1"})
        )),
        Err(400)
    );
    let form =
        json!({"old":"n1","network":"n1","name":"","address":"172.31.240.20","internet":false});
    state
        .ask(ask(json!({"action":"saveNetwork","vm":"1","form":form})))
        .unwrap();
    let row = &state.view["vms"][0]["networks"]["rows"][0];
    assert_eq!(row["address"], "172.31.240.20");
    assert_eq!(row["internet"], false);
    assert_eq!(row["pending"], true);
}

#[cfg(test)]
#[test]
fn the_page_receives_the_session_list_and_rejects_a_rename_from_an_old_list() {
    let mut state = State::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        crate::session::Jobs::Inline,
        crate::settings::Store::sample(),
        crate::words::Words::EN,
    );
    let _ = state.session.refresh();
    state.publish();
    let s = &state.session;
    for row in state.view["vms"].as_array().unwrap() {
        let vm = s.vm(row["id"].as_str().unwrap()).unwrap();
        assert_eq!(row["menu"], json!(s.sandbox_menu(vm)));
    }
    let rename = |ids: Vec<String>| {
        serde_json::from_value(json!({
            "action":"rename","vm":"1","original":"dev","name":"new-name","ids":ids
        }))
        .unwrap()
    };
    assert_eq!(state.ask(rename(vec!["1".into()])), Err(409));
    state.ask(rename(state.session.sandbox_ids())).unwrap();
    assert_eq!(state.session.vm("1").unwrap().name, "new-name");
}

#[cfg(all(test, feature = "window"))]
#[test]
fn the_window_and_terminal_show_every_page_action_in_session_order() {
    use crate::{app::Desktop, mock::Mock, session::Jobs, settings::Store, tui::Tui, words::Words};
    use podbag_ui::{Id, Point, testing::Harness, ui::UiView};
    use ratatui::{
        Terminal,
        backend::TestBackend,
        crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    };
    use std::sync::Arc;
    let host = Arc::new(Mock::sample());
    let mut page = State::new(host.clone(), Jobs::Inline, Store::sample(), Words::EN);
    let _ = page.session.refresh();
    page.publish();
    for row in page.view["vms"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        let vm = page.session.vm(id).unwrap();
        let menu = page.session.sandbox_menu(vm);
        assert_eq!(row["menu"], json!(menu));
        let desktop = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        let mut window = Harness::new(UiView::new(desktop), 1000., 800.);
        let target = window.hitbox(Id::of(("vm", id))).unwrap();
        window.right_click(Point::new(target.x + 12., target.y + 12.));
        let mut tui = Tui::new(host.clone(), Jobs::Inline, Store::sample(), Words::EN);
        let mut terminal = Terminal::new(TestBackend::new(140, 38)).unwrap();
        let mut draw = |tui: &mut Tui| {
            terminal.draw(|frame| tui.draw(frame)).unwrap();
            let buf = terminal.backend().buffer();
            (0..38)
                .map(|y| (0..140).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
        };
        let lines = draw(&mut tui);
        let y = lines
            .iter()
            .position(|s| s.chars().take(25).collect::<String>().contains(&vm.name))
            .unwrap();
        tui.event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 4,
            row: y as u16,
            modifiers: KeyModifiers::NONE,
        }));
        let lines = draw(&mut tui);
        let mut y = 0.;
        let mut at = 0;
        for (action, entry) in row["menu"].as_array().unwrap().iter().zip(menu) {
            let name = action["name"].as_str().unwrap();
            let key = entry.key;
            let item = match name {
                "delete" => Id::of("delete"),
                "copy" => Id::of("ssh-copy"),
                "icon" => Id::of(("sandbox-icon", id)).with("change"),
                _ => Id::of(format!("menu-{name}")),
            };
            let rect = window
                .hitbox(item)
                .unwrap_or_else(|| panic!("missing {id} {name}"));
            assert!(rect.y >= y);
            y = rect.bottom();
            let label = Words::EN.t(key);
            let next = lines[at..]
                .iter()
                .position(|s| s.contains(label))
                .unwrap_or_else(|| panic!("missing {id} {label}"));
            at += next + 1;
        }
    }
}
