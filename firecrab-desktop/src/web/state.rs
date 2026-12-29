//! What changes while the browser is open. A revision is shared by all tabs.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::create::free_name;
use crate::distro::Distro;
use crate::guest::access::Access;
use crate::hints::Hints;
use crate::host::{
    Action, Choices, Folder, Host, SandboxImage, Snapshot, Trouble, Vm, VmState, short_path,
};
use crate::session::{CREATE, Jobs, Msg, News, SERVICE, Session, key_of};
use crate::settings::Store;
use crate::tips::{Face, Place};
use crate::words::{Words, label};

pub(super) struct State {
    pub session: Session,
    pub screen: super::screen::Portal,
    pub terms: super::terminal::Terms,
    pub chat: super::chat::Chats,
    access: Option<Arc<Access>>,
    pub host: Arc<dyn Host>,
    pub commands: super::commands::Commands,
    pub hints: Hints,
    pub film_accounts: crate::scene::Accounts,
    pub inside: super::inside::Inside,
    pub tabs: super::navigation::Tabs,
    pub choices: Option<Result<Choices, String>>,
    pub loading: bool,
    pub messages: VecDeque<Message>,
    pub version: u64,
    pub(super) around: u64,
    pub quitting: Option<u64>,
    pub quit: bool,
    pub view: Value,
    // A name can be tried again in another tab after a failed creation.
    pub creations: u64,
    created: Option<String>,
    serial: u64,
}

#[derive(Serialize)]
pub(super) struct Message {
    pub id: u64,
    #[serde(flatten)]
    pub issue: crate::cli::Issue,
    failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<&'static str>,
    #[serde(skip)]
    expires: Option<Instant>,
}

#[derive(Serialize)]
pub(super) struct Controls {
    pub start: bool,
    pub stop: bool,
    pub terminal: bool,
    pub delete: bool,
    #[serde(rename = "stopAndDelete")]
    pub stop_and_delete: bool,
}

impl State {
    pub fn new(host: Arc<dyn Host>, jobs: Jobs, store: Store, words: Words) -> Self {
        let store = store.for_jobs(&jobs);
        let mut session = Session::new(host.clone(), jobs, words);
        session.restore_selection(&store);
        if host.sample_data() {
            session.attach_ai(crate::mock::Mock::chats(words));
        }
        let _ = session.refresh();
        let mut state = Self {
            session,
            chat: Default::default(),
            access: None,
            screen: Default::default(),
            terms: Default::default(),
            host,
            commands: Default::default(),
            hints: Hints::new(store),
            film_accounts: crate::scene::Accounts::None,
            inside: Default::default(),
            tabs: Default::default(),
            choices: None,
            loading: false,
            messages: VecDeque::new(),
            version: 0,
            around: 0,
            quitting: None,
            quit: false,
            view: Value::Null,
            creations: 0,
            created: None,
            serial: 0,
        };
        state.service(state.host.guests().access());
        state.publish();
        state
    }

    fn service(&mut self, access: Option<Arc<Access>>) {
        match (&self.access, &access) {
            (None, None) => return,
            (Some(old), Some(new)) if Arc::ptr_eq(old, new) => return,
            _ => {}
        }
        self.film_accounts = crate::scene::Accounts::None;
        self.chat = Default::default();
        self.screen = Default::default();
        self.access = access;
        let _ = self
            .session
            .desktop_ai(self.hints.store(), "browser", self.access.clone());
    }

    pub fn ask_quit(&mut self) -> String {
        self.quitting = Some(self.version + 1);
        self.publish();
        self.view["unfinished"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub fn hear(&mut self, msg: Msg) {
        let changed = match &msg {
            Msg::Snapshot(next) | Msg::Refreshed(_, next) => {
                self.session.imports.opened = self.tabs.images_visible(Instant::now());
                next.as_ref().ok() != self.session.snapshot()
            }
            Msg::Around(_) => true,
            Msg::Commands(reply) => matches!(reply.as_ref(), crate::session::Reply::Table(..)),
            _ => false,
        };
        if changed {
            self.around += 1;
        }
        let change = match &msg {
            Msg::Commands(reply) => self.changed_run(reply),
            _ => None,
        };
        if let Msg::Done {
            action: Action::Create(new),
            result,
            ..
        } = &msg
        {
            if matches!(new.image, Some(SandboxImage::Download(..))) {
                self.choices = None;
                self.loading = true;
            }
            self.creations += 1;
            self.created = result.is_ok().then(|| new.name.clone());
        }
        let catalog = matches!(&msg, Msg::Commands(reply) if matches!(**reply, crate::session::Reply::Catalog(..)));
        if matches!(&msg, Msg::Commands(reply) if matches!(reply.as_ref(), crate::session::Reply::Opened(_, Ok(()))))
        {
            self.say(
                self.session
                    .words
                    .of(crate::words::label::TERMINAL_OPENED)
                    .into(),
                false,
            );
        }
        let news = self.session.apply(msg);
        self.service(self.host.guests().access());
        if catalog && let Some(catalog) = self.session.commands.catalog() {
            self.tabs.keep(catalog);
        }
        self.notices(news);
        if let Some(path) = change {
            self.run_news(&path);
            if self.quitting.is_some() || self.session.updates.latest.is_some() {
                self.publish();
                return;
            }
            self.view["runs"] = self.runs();
            self.version += 1;
            return;
        }
        self.publish();
    }

    pub(super) fn notices(&mut self, news: Vec<News>) {
        for news in news {
            match news {
                News::Deleted(id) => {
                    self.hints.deleted(&id);
                    self.tabs.forget(&id);
                }
                News::Read => {
                    self.terminals_read();
                    if let Some(snapshot) = self.session.snapshot() {
                        self.hints.read(snapshot);
                        self.messages.retain_mut(|m| {
                            m.issue.refresh(&self.session);
                            !m.issue.resolved(snapshot)
                        });
                    }
                }
                News::Choices(choices) => {
                    self.loading = false;
                    self.choices = Some(choices);
                }
                News::Said(text, failed) => self.say(text, failed),
                News::Failed(issue) => self.issue(issue, true),
                News::Picked { .. } => {}
                News::Ai(news) => self.chat_news(news),
            }
        }
    }

    pub fn expire(&mut self, now: Instant) {
        self.session.imports.opened = self.tabs.images_visible(now);
        let before = self.messages.len();
        self.messages
            .retain(|message| message.expires.is_none_or(|end| now < end));
        let terminals = self.terminals_tick(now);
        let update = self.session.update_tick(crate::session::updates::now());
        if self.inside.tick(&mut self.session, now)
            || update
            || self.session.start_tick(now)
            || self.messages.len() != before
            || terminals
        {
            self.publish();
        }
    }

    pub(super) fn say(&mut self, text: String, failed: bool) {
        let issue = if failed {
            crate::cli::explain(&text, self.session.words, None)
        } else {
            crate::cli::Issue {
                text,
                ..Default::default()
            }
        };
        self.issue(issue, failed);
    }

    fn issue(&mut self, issue: crate::cli::Issue, failed: bool) {
        self.serial += 1;
        if self.messages.len() == 32 {
            self.messages.pop_front();
        }
        let older = matches!(issue.repair, Some(crate::cli::Repair::Update));
        self.messages.push_back(Message {
            id: self.serial,
            issue,
            failed,
            update: older.then(|| self.session.words.t("group.update.name")),
            expires: (!failed).then(|| Instant::now() + Duration::from_secs(60)),
        });
    }

    pub fn place(&self) -> Option<Place> {
        Some(Place {
            abilities: self.session.snapshot()?.abilities,
            face: Face::Browser,
            tray: false,
        })
    }

    pub(super) fn films(&self) -> crate::scene::Films {
        crate::scene::Films {
            accounts: self.film_accounts,
            folder: self.session.snapshot().is_some_and(|s| s.abilities.folder),
        }
    }

    pub fn publish(&mut self) {
        self.forget_cancelled_runs();
        if self.session.ai.is_some() {
            self.film_accounts = self.session.film_accounts();
        }
        let inside = self.inside.view(&mut self.session);
        let ai = self.chat.view(&mut self.session);
        self.session.publish_work();
        let s = &self.session;
        let w = s.words;
        let snapshot = s.snapshot();
        let tip = self.place().and_then(|place| self.hints.tip(&place));
        let vms = snapshot.map(|snap| {
            snap.vms
                .iter()
                .map(|vm| self.vm(snap, vm))
                .collect::<Vec<_>>()
        });
        let choices = match &self.choices {
            Some(Ok(choices)) => json!({
                "images": choices.linuxes().into_iter().map(|row| {
                    let source = row.source;
                    let min = source.min_disk_gb();
                    json!({
                        "key": source.key(), "name": source.label(w), "hint": row.hint(w),
                        "meter":s.imports.get(row.reference).filter(|d|!d.failed()).map(|d|d.meter(w)),
                        "title": row.title(), "reference":row.reference, "size":row.size,
                        "untested":row.tried == crate::create::Tried::Unknown,
                        "warning":row.needs_update.then(||w.t("guest.needs_update")),
                        "more": row.more, "logo": row.logo, "installed": row.installed,
                        "min": min, "problem": w.disk_problem(min)
                    })
                }).collect::<Vec<_>>(),
                "showNetwork": choices.show_network(),
                "networks": choices.networks.iter().map(|row| (&row.id, &row.name, row.note(w))).collect::<Vec<_>>(),
            }),
            Some(Err(error)) => json!({"error":crate::cli::explain(error, w, None).text}),
            None => Value::Null,
        };
        let unfinished = self.quitting.and_then(|_| self.session.unfinished());
        if unfinished.is_none() {
            self.quitting = None;
        }
        let making = s.making();
        let store = self.hints.store();
        let settings = store.get();
        let updates = json!({
            "updates":s.updates,
            "updateCard":s.updates.card(crate::session::updates::now()),
            "updateWork":s.update_work(),"updateProblem":s.update_problem(),
            "updateTitle":s.updates.title(w), "updateProgress":s.updates.progress(),
            "updateReplacesApp":s.updates.replacing_app(),
            "updateAction":s.updates.action(w), "updateStatus":s.updates.status(w),
        });
        let folder_issue = snapshot
            .filter(|s| s.abilities.folder)
            .and_then(|snap| snap.folder_error.as_deref())
            .map(|raw| crate::cli::explain(raw, w, None));
        let mut view = json!({
            "kernels":s.kernel_page(),
            "sandboxImages":self.image_view(), "makingMeter":s.making_meter(),
            "ssh": self.ssh_view(),
            "servicePanel": s.panel("service"),
            "updatePanel": s.panel("update"), "hasUpdate": s.has_update(),
            "ai": ai, "inside": inside, "around": self.around,
            "notice": self.notice(),
            "commands": self.has_commands(),
            "runs": self.runs(),
            "stopPrompt":s.stop_prompt(), "stopLabel":s.stop_label(),
            "quitting":self.quitting,
            "unfinished":unfinished,
            "vms": vms,
            "usage": self.inside.usage(s),
            "chosen": self.session.chosen().map(|vm| &vm.id),
            "sample": s.sample_label(),
            "terminalsHere": s.terminals.ready(),
            "terminalUpdate": s.terminal_needs_update(),
            "lang": w.lang.tag(), "language": self.hints.store().language().tag(),
            "folders": snapshot.is_some_and(|snap| snap.abilities.folder),
            "folderError": folder_issue.as_ref().map(|i| &i.text), "folderIssue": folder_issue,
            "name": free_name(|name| s.is_taken(name)),
            "creating": s.is_busy(CREATE),
            "creation": self.creations, "created": self.created,
            "making": making.map(|name| s.making_text(name)),
            "makingWords": making.map(|_| s.making_text("")),
            "loading": self.loading,
            "choices": choices, "sandboxRules":s.sandbox_rules(1),
            "messages": self.messages,
            "guide": self.hints.guide().is_some(),
            "tips": self.hints.tips_at_start(),
            "tip": tip.map(|text| w.tip(text,false)),
        });
        view["icons"] = json!(self.hints.icons().values());
        view["sidebar"] = json!(settings.sidebar);
        view["chatWidth"] = settings.chat_width.into();
        view["manageMore"] = settings.manage_more.into();
        view["commandLine"] = settings.command_line.into();
        view["films"] = settings.films.into();
        view["folded_films"] = json!(settings.folded_films);
        view["open_films"] = json!(settings.open_films);
        view["seen_films"] = json!(settings.seen_films);
        view["films_rev"] = json!(self.films().revision());
        if let (Some(view), Value::Object(info)) = (view.as_object_mut(), updates) {
            view.extend(info)
        }
        if self.view != view {
            self.version += 1;
            self.view = view;
        }
    }

    fn notice(&self) -> Value {
        if let Some(view) = self.session.setup() {
            return json!({"title": view.title, "text": view.about, "setup":view});
        }
        let s = &self.session;
        let w = s.words;
        let trouble = match s.state() {
            Some(Ok(snap)) if !snap.vms.is_empty() => return Value::Null,
            Some(Ok(_)) => {
                let (title, first) = w.first();
                let text = s
                    .making()
                    .map_or_else(|| first.to_owned(), |name| s.making_notice(name));
                let busy = s.is_busy(CREATE);
                let button = w.of(if busy { label::CREATING } else { label::NEW });
                return json!({"title": title, "text": text, "action": "new", "button": button, "busy": busy});
            }
            Some(Err(error)) => Some(error),
            None => None,
        };
        let (title, text) = w.notice(trouble);
        let mut notice = json!({"title": title, "text": text});
        match trouble {
            Some(Trouble::ServiceOff) => {
                let busy = s.is_busy(SERVICE);
                notice["action"] = "service".into();
                notice["busy"] = busy.into();
                notice["button"] = w
                    .of(if busy {
                        label::STARTING_SERVICE
                    } else {
                        label::START_SERVICE
                    })
                    .into();
            }
            Some(Trouble::Other(raw)) => {
                notice["issue"] = json!(crate::cli::explain(raw, w, None));
                notice["action"] = "retry".into();
                notice["button"] = w.of(label::TRY_AGAIN).into();
            }
            _ => {}
        }
        notice
    }

    pub fn controls(&self, vm: &Vm) -> Controls {
        let s = &self.session;
        let free = !s.is_busy(&vm.id) && !s.opening(&vm.id) && !vm.state.moving();
        let start = free && vm.state.can_start();
        Controls {
            start,
            stop: free && matches!(vm.state, VmState::Running | VmState::Paused),
            terminal: free && (vm.state == VmState::Running || start),
            delete: start,
            stop_and_delete: free && matches!(vm.state, VmState::Running | VmState::Paused),
        }
    }

    fn vm(&self, snap: &Snapshot, vm: &Vm) -> Value {
        use VmState::{Paused, Pausing, Resuming, Running, Stopping};
        let s = &self.session;
        let w = s.words;
        let on = matches!(vm.state, Running | Pausing | Paused | Resuming | Stopping);
        let distro = Distro::of(&vm.template);
        let working = s.is_busy(&vm.id);
        let rows = snap
            .folders
            .iter()
            .filter(|row| snap.abilities.folder && row.vm_id == vm.id);
        let mut folders: Vec<Value> = rows.clone().map(|row| self.folder(row)).collect();
        let connecting = s.doing(&format!("connect {}", vm.id));
        if let Some(Action::Connect { folder, .. }) = connecting
            && !rows.into_iter().any(|row| row.folder == *folder)
        {
            folders.push(json!({"path": short_path(folder), "state": w.of(label::COPYING)}));
        }
        json!({
            "defaultIcon":crate::identity::Target::sandbox(vm).default.value(),
            "id": vm.id, "name": vm.name, "shortName":vm.short_name(), "logo": distro.logo.key(),
            "switch":s.power(vm), "menu":s.sandbox_menu(vm),
            "kernel":s.kernel_card(vm),
            "bootLog":s.boot_log(&vm.id).map(|_|w.t("power.boot_log")),
            "more": w.fill("word.more_for", &[("item", &vm.name)]),
            "opening": (vm.state.can_start() && s.opening(&vm.id)) || vm.state == VmState::Starting || matches!(s.doing(&vm.id), Some(Action::Start(_))),
            "on": on, "off": vm.state.can_start(), "error": vm.state == VmState::Error,
            "running": vm.state == Running && !working, "prompt": vm.state == Running && !working, "busy": working,
            "progress":s.progress(vm), "step":s.step(vm), "moving":vm.state.moving(),
            "networks":s.network_view(vm),
            "ports":s.ports_here().then(||s.port_rows(vm)),
            "portsScope":crate::session::ports::scope(w), "udp":cfg!(target_os="linux"),
            "edit": {
                "draft":s.draft(vm), "pending":s.pending_edit(&vm.id), "stack":s.stack_reason(vm),
                "rules":s.edit_rules(vm), "memoryError":s.memory_error(&vm.id),
                "now":[vm.cpu,vm.ram,vm.disk_gb],
                "wish":crate::session::edit::Field::ALL.map(|field|field.text(s.draft(vm).get(field),w)),
                "ready":!working && !vm.state.moving() && !s.opening(&vm.id),
                "working":s.editing_status(vm),"error":s.edit_error(&vm.id),
            },
            "state": s.state_text(vm), "facts": w.facts(vm),
            "can": self.controls(vm), "folders": folders, "connecting": connecting.is_some(),
            "delete": s.delete_question(&vm.id, &vm.name), "connect": w.connect(&vm.name),
            "stopQuestion": s.stop_question(&vm.id), "notices": s.notices(vm), "startupIssue": s.words.startup_issue(vm),
            "terminals": self.terminal_rows(&vm.id),
        })
    }

    fn folder(&self, row: &Folder) -> Value {
        let s = &self.session;
        let w = s.words;
        let disconnect = Action::Disconnect {
            vm: row.vm_id.clone(),
            folder: row.folder.clone(),
        };
        let (state, attention) = w.folder(row);
        let conflict = row.conflicts.first().map(|file| {
            let (title, text) = w.conflict(row.conflicts.len() as u64 + row.more_conflicts);
            json!({"file": file.path, "title": title, "text": text})
        });
        json!({
            "folder": row.folder.to_string_lossy(), "path": short_path(&row.folder),
            "state": w.folder_status(row, &state), "note": state,
            "attention": attention, "conflict": conflict,
            "busy": s.is_busy(&key_of(&disconnect)),
            "resolving": s.is_busy(&format!("resolve {}", row.vm_id)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;

    #[test]
    fn a_different_host_keeps_the_section_in_each_browser_tab() {
        use crate::web::navigation::Destination;
        let mut state = State::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        let all = state.session.snapshot().unwrap().clone();
        let mut other = all.clone();
        other.vms.retain(|v| v.id != "1");
        let visit = |tab| Destination::Sandbox {
            vm: "1".into(),
            tab,
        };
        state
            .navigate("tab".into(), visit(Some("images".into())))
            .unwrap();
        state.publish();
        state.hear(Msg::Snapshot(Ok(other)));
        assert_eq!(state.navigate("tab".into(), visit(None)), Err(409));
        state.hear(Msg::Snapshot(Ok(all)));
        let answer = state.navigate("tab".into(), visit(None)).unwrap();
        assert_eq!(answer["tab"], "images");
    }

    #[test]
    fn navigating_publishes_the_panel_without_waiting_for_another_event() {
        use crate::web::navigation::Destination;
        let mut state = State::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        state.session.load_catalog();
        state.publish();
        for key in ["service", "update"] {
            state
                .navigate("tab".into(), Destination::Manage { key: key.into() })
                .unwrap();
            let panel = &state.view[format!("{key}Panel")];
            assert!(panel["detail"].as_str().is_some_and(|s| !s.is_empty()));
        }
        assert_eq!(state.view["hasUpdate"], true);
    }

    #[test]
    fn update_progress_outlives_the_tab_and_only_the_update_page_can_install() {
        use crate::web::navigation::Destination;
        let mut state = State::new(
            Arc::new(Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        state.session.load_catalog();
        let install = || Destination::Updater {
            action: "install".into(),
        };
        assert_eq!(state.navigate("wrong".into(), install()), Err(400));
        state
            .navigate(
                "one".into(),
                Destination::Manage {
                    key: "update".into(),
                },
            )
            .unwrap();
        let data = state
            .navigate("one".into(), Destination::Updates {})
            .unwrap();
        assert_eq!(data[0]["version"], crate::news::CURRENT);
        for (i, place) in ["usage", "kernels", "images"].into_iter().enumerate() {
            assert_eq!(data[0]["features"][i]["place"], place);
        }
        assert_eq!(data[1]["features"][0]["place"], "chat");
        state.navigate("one".into(), install()).unwrap();
        assert_eq!(state.view["updates"]["step"], 0);
        state.navigate("one".into(), Destination::Back {}).unwrap();
        assert_eq!(state.view["updateCard"], true);
        assert!(state.view["updates"].get("destination").is_none());
    }

    #[test]
    fn changing_to_a_remote_service_clears_local_chats_and_their_guide() {
        let mut state = State::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        state.session.attach_ai(Mock::chats(Words::EN));
        state.publish();
        assert!(state.view["ai"].is_object());
        let access = Access::at(std::env::current_dir().unwrap(), "http://127.0.0.1:5523").unwrap();
        state.access = Some(Arc::new(access));
        state.service(None);
        state.publish();
        assert!(state.session.ai.is_none());
        assert!(state.view["ai"].is_null());
        assert!(matches!(state.film_accounts, crate::scene::Accounts::None));
    }

    #[test]
    fn the_account_guide_follows_the_agents_that_can_sign_in() {
        use crate::ai::{Agent, Availability, Provider};
        use crate::scene::Accounts;

        let mut state = State::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        state.session.attach_ai(Mock::chats(Words::EN));
        let vm = state.session.chosen().unwrap().id.clone();
        for (status, expected) in [
            (Availability::Missing, Accounts::None),
            (Availability::NoLogin, Accounts::One),
            (Availability::Ready("1".into()), Accounts::One),
            (Availability::Missing, Accounts::None),
        ] {
            state.hear(Msg::Ai(crate::ai::Msg::Agents {
                vm: vm.clone(),
                agents: vec![Agent {
                    known: std::time::UNIX_EPOCH,
                    provider: Provider::Codex,
                    state: status,
                    path: None,
                    email: None,
                }],
            }));
            assert_eq!(state.view["films_rev"], expected as u8);
        }
    }

    #[test]
    fn the_quit_question_closes_as_soon_as_creation_ends() {
        let (send, replies) = std::sync::mpsc::channel();
        let jobs = Jobs::Threads {
            send: Arc::new(move |message| {
                let _ = send.send(message);
            }),
            refresh: std::sync::mpsc::channel().0,
        };
        let mut state = State::new(Arc::new(Mock::sample()), jobs, Store::sample(), Words::EN);
        let _ = state.session.act(Action::Create(crate::host::NewSandbox {
            name: "work".into(),
            cpu: 2,
            ram_mib: 4096,
            disk_gb: 16,
            image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
            network: None,
        }));
        assert!(
            state
                .ask_quit()
                .contains("The sandbox work is still being made.")
        );
        assert!(state.view["quitting"].is_number());
        state.hear(replies.recv().unwrap());
        assert!(state.view["quitting"].is_null());
        assert!(state.view["unfinished"].is_null());
    }

    #[test]
    fn after_a_minute_only_failures_still_show() {
        let words = Words::EN;
        let mut state = State::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            words,
        );
        state.say("done".into(), false);
        state.say("disk full".into(), true);
        state.publish();
        let now = Instant::now();
        state.expire(now);
        assert_eq!(state.view["messages"].as_array().unwrap().len(), 2);
        let before = state.version;
        state.expire(now + Duration::from_secs(60));
        assert!(state.version > before);
        assert_eq!(state.view["messages"].as_array().unwrap().len(), 1);
        assert_eq!(state.view["messages"][0]["text"], "disk full");
    }
}
