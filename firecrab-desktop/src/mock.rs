//! Sample data in memory, for tests, pictures and `--mock`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod answers;
mod commands;
mod kernels;
mod service;
#[cfg(unix)]
mod terminals;
pub(crate) mod usage;
mod workloads;

#[cfg(unix)]
pub use terminals::{terminals, terminals_lacking};

use crate::commands::{At, Catalog, End, Line, Output, Stop, Table};
use crate::host::{
    Abilities, Action, Choices, Conflict, Folder, Host, ImageRow, Network, Purpose, SandboxImage,
    Snapshot, Trouble, Vm, VmState,
};
use crate::words::Words;

#[derive(Clone)]
pub struct Mock {
    kernel_list: Arc<Mutex<crate::session::kernels::List>>,
    pub available: Arc<Mutex<Vec<crate::session::networks::Network>>>,
    pub listeners: String,
    pub update_warnings: Vec<String>,
    pub state: Arc<Mutex<Result<Snapshot, Trouble>>>,
    pub choices: Arc<Mutex<Choices>>,
    /// Every action asked for.
    pub asked: Arc<Mutex<Vec<Action>>>,
    pub save_result: Option<Result<(), crate::guest::Lack>>,
    pub saves: Arc<Mutex<Vec<(String, std::time::Duration)>>>,
    /// The answer to the next actions, when they should fail.
    pub failure: Arc<Mutex<Option<String>>>,
    pub download_failure: Arc<Mutex<Option<String>>>,
    pub picked: Arc<Mutex<Option<PathBuf>>>,
    pub lines: Arc<Mutex<Vec<Line>>>,
    /// A stand-in for the command and a count of explicit requests for another window.
    pub program: Option<PathBuf>,
    pub outside: Arc<AtomicUsize>,
    pub exit_code: Arc<Mutex<Option<i32>>>,
    pub hold: Arc<AtomicBool>,
    pub tables: Arc<Mutex<std::collections::HashMap<String, Table>>>,
    pub guests: Arc<crate::session::inside::Guests>,
    pub resources: Option<serde_json::Value>,
    pub resource_reads: Arc<AtomicUsize>,
    pub release: Result<serde_json::Value, String>,
    pub update_reads: Arc<AtomicUsize>,
    basic_commands: bool,
    interactive: bool,
    words: Arc<Mutex<Words>>,
    next: Arc<AtomicUsize>,
}

pub fn vm(id: &str, name: &str, template: &str, state: VmState) -> Vm {
    Vm {
        id: id.into(),
        name: name.into(),
        purpose: Purpose::Instance,
        state,
        template: template.into(),
        cpu: 4,
        ram: 4096,
        disk_gb: 16,
        ipv4: (state == VmState::Running).then(|| "172.31.240.10".into()),
        micro_network_id: "n1".into(),
        max_networks: Some(4),
        network_lock: None,
        guest_ipv4: None,
        egress_policy: Some("internet".into()),
        networks: Some(vec![crate::session::networks::Attachment {
            network_id: "n1".into(),
            ipv4: (state == VmState::Running).then(|| "172.31.240.10".into()),
            internet: true,
        }]),
        port_forwards: Vec::new(),
        last_stop: None,
        previous_shutdown: None,
        network_warning: None,
        startup_error: None,
        startup_step: None,
        kernel_version: None,
        kernel_next: None,
        kernel_refused: None,
        kernel_updatable: None,
    }
}

fn folder(path: &str, state: &str, text: &str, conflicts: &[&str]) -> Folder {
    let home = std::env::var_os("HOME").unwrap_or_default();
    Folder {
        folder: PathBuf::from(home).join(path),
        vm_id: "1".into(),
        state: state.into(),
        text: text.into(),
        conflicts: conflicts
            .iter()
            .map(|path| Conflict {
                path: (*path).into(),
            })
            .collect(),
        more_conflicts: 0,
    }
}

impl Mock {
    fn record_line(&self, line: &Line) -> Result<(), String> {
        self.lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(line.clone());
        if let Some(error) = self
            .failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Err(error);
        }
        Ok(())
    }

    pub fn new(state: Result<Snapshot, Trouble>) -> Self {
        let image = |alias: &str| ImageRow {
            alias: alias.into(),
            installed: true,
            min_disk_gb: 2,
            ..ImageRow::default()
        };
        Self {
            kernel_list: Arc::default(),
            available: Arc::new(Mutex::new(
                [
                    ("n1", "sandbox", "172.31.240.0/24", true),
                    ("n2", "lab", "10.20.0.0/24", true),
                    ("n3", "private", "10.40.0.0/24", false),
                    ("n4", "office", "10.30.0.0/24", true),
                ]
                .map(
                    |(id, name, subnet, internet_enabled)| crate::session::networks::Network {
                        id: id.into(),
                        name: name.into(),
                        subnet_cidr: subnet.into(),
                        internet_enabled,
                    },
                )
                .into(),
            )),
            state: Arc::new(Mutex::new(state)),
            choices: Arc::new(Mutex::new(Choices {
                old_service: false,
                images: vec![image("ubuntu-26.04"), image("debian-13")],
                networks: vec![Network {
                    id: "n1".into(),
                    name: "sandbox".into(),
                }],
            })),
            lines: Arc::default(),
            program: None,
            outside: Arc::default(),
            exit_code: Arc::default(),
            hold: Arc::default(),
            tables: Arc::new(Mutex::new(commands::tables())),
            guests: crate::session::inside::Guests::sample(),
            resources: Some(serde_json::json!({
                "current":{"cpu":8,"memoryMib":8000,"diskGib":64},
                "settings":{"cpu":8,"memoryMib":8000,"diskGib":64},
                "os":"macos","pending":false,
                "host":{"cpu":10,"memoryMib":24576,"diskAvailableGib":33,"networkModes":["nat"]}
            })),
            resource_reads: Arc::default(),
            release: Ok(
                serde_json::json!({"current":"0.4.3","latest":"0.4.4","updateAvailable":true,"notes":"### Added\n\n- None.\n\n### Changed\n\n- Faster [sandbox startup](https://example.com).\n- Improved resource reporting."}),
            ),
            update_reads: Arc::default(),
            basic_commands: false,
            listeners: String::new(),
            update_warnings: Vec::new(),
            interactive: false,
            words: Arc::default(),
            next: Arc::new(AtomicUsize::new(4)),
            asked: Arc::default(),
            save_result: None,
            saves: Arc::default(),
            failure: Arc::default(),
            download_failure: Arc::default(),
            picked: Arc::new(Mutex::new(Some(PathBuf::from("/work/new project")))),
        }
    }

    /// Only --mock opens an actual terminal. Tests record requests in memory.
    pub fn interactive() -> Self {
        Self {
            listeners: r#"LISTEN 0 1 *:3000 *:* users:(("node",pid=38,fd=3))"#.into(),
            interactive: true,
            release: Ok(
                serde_json::json!({"current":"0.5.3","latest":crate::news::CURRENT,"updateAvailable":true,"total":59000000,
                "news":crate::news::export(),"appManaged":true,"commandManaged":true}),
            ),
            ..Self::sample()
        }.with_kernels()
    }

    pub fn chats(words: crate::words::Words) -> crate::ai::Desk {
        crate::ai::Desk::examples(words)
    }

    pub fn sample() -> Self {
        Self::new(Ok(Snapshot {
            abilities: Abilities {
                shell: true,
                no_folder: true,
                distros: [true; crate::create::DOWNLOADS.len()],
                folder: true,
                orderly_stop: true,
            },
            vms: vec![
                vm("1", "dev", "ubuntu-26.04", VmState::Running),
                vm("2", "legacy", "debian-13", VmState::Stopped),
                vm("3", "web-test", "fedora-42", VmState::Running),
            ],
            folders: vec![
                folder("work/hello", "upToDate", "up to date", &[]),
                folder(
                    "work/shop-api",
                    "upToDate",
                    "up to date",
                    &["config.toml", "src/main.rs"],
                ),
            ],
            folder_error: None,
        }))
    }

    pub fn with_notice() -> Self {
        let mock = Self::sample();
        if let Ok(snapshot) = &mut *mock.state.lock().unwrap_or_else(|e| e.into_inner())
            && let Some(vm) = snapshot.vms.first_mut()
        {
            vm.last_stop = Some("forced".into());
        }
        mock
    }

    /// As on Linux and Windows today: no `shell` and no `folder` command.
    pub fn basic() -> Self {
        let mut mock = Self::sample();
        mock.basic_commands = true;
        if let Ok(snapshot) = &mut *mock.state.lock().unwrap() {
            snapshot.abilities = Abilities::default();
            snapshot.folders.clear();
        }
        mock
    }

    pub fn without_images() -> Self {
        let mut mock = Self::new(Ok(Snapshot::default()));
        mock.basic_commands = true;
        mock.choices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .images
            .clear();
        mock
    }

    fn download(&self, reference: &str) -> Result<String, String> {
        if self.hold.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_secs(1));
        }
        if let Some(error) = self
            .download_failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Err(error);
        }
        let alias = reference.replace([':', '/'], "-");
        let mut choices = self.choices.lock().unwrap_or_else(|e| e.into_inner());
        if !choices.images.iter().any(|image| image.alias == alias) {
            choices.images.push(ImageRow {
                alias: alias.clone(),
                installed: true,
                min_disk_gb: 2,
                ..ImageRow::default()
            });
        }
        Ok(alias)
    }

    pub fn asked(&self) -> Vec<Action> {
        self.asked.lock().unwrap().clone()
    }
}

#[test]
fn sample_shells_keep_the_language_of_the_face_that_opened_them() {
    use std::sync::Arc;
    let mock = Arc::new(Mock::sample());
    mock.set_words(Words::EN);
    let web = mock.clone().for_browser(Words::EN);
    web.set_words(Words::KO);
    web.act(&Action::Start("2".into())).unwrap();
    assert_eq!(mock.asked(), [Action::Start("2".into())]);
    assert_eq!(
        mock.shell("1", None).unwrap().get_args().last().unwrap(),
        "en"
    );
    assert_eq!(
        web.shell("1", None).unwrap().get_args().last().unwrap(),
        "ko"
    );
}

impl Host for Mock {
    fn for_browser(self: Arc<Self>, words: Words) -> Arc<dyn Host> {
        Arc::new(Self {
            words: Arc::new(Mutex::new(words)),
            ..(*self).clone()
        })
    }

    fn sample_listeners(&self) -> Option<&str> {
        Some(&self.listeners)
    }
    fn sample_data(&self) -> bool {
        self.interactive
    }

    fn set_words(&self, words: Words) {
        *self.words.lock().unwrap_or_else(|e| e.into_inner()) = words;
    }

    fn details(&self, path: &str, at: &At) -> crate::plans::Around {
        use crate::plans::{Around, Import, Schedule, Timing};
        let mut known = Around::default();
        match path {
            "service resorce" | "service resource" => {
                known.service = Some(
                    self.resources()
                        .as_ref()
                        .and_then(crate::service::Allocation::read)
                        .ok_or(()),
                );
            }
            "network delete" => {
                known.used_networks.insert("n1".into());
            }
            "image import-status" => {
                if let Ok(table) = self.table("image list", at) {
                    known.imports = table
                        .items
                        .iter()
                        .rev()
                        .filter(|item| table.get(item, "INSTALLED") == "yes")
                        .map(|item| Import {
                            alias: item.choice.value.clone(),
                            status: "succeeded".into(),
                        })
                        .collect();
                }
            }
            name if name.starts_with("schedule ") => {
                known.time_zone = "Asia/Seoul".into();
                if name != "schedule create"
                    && let Ok(table) = self.table("schedule list", at)
                {
                    known.schedules = table
                        .items
                        .iter()
                        .map(|item| Schedule {
                            id: item.choice.value.clone(),
                            name: item.choice.name.clone(),
                            vm_id: table.get(item, "VM").into(),
                            action: table.get(item, "ACTION").into(),
                            enabled: table.get(item, "ENABLED") == "true",
                            timing: Timing::Cron {
                                expression: "0 9 * * *".into(),
                                time_zone: known.time_zone.clone(),
                            },
                        })
                        .collect();
                }
            }
            _ => {}
        }
        known
    }

    fn guests(&self) -> Arc<crate::session::inside::Guests> {
        self.guests.clone()
    }

    fn can_save_files(&self) -> bool {
        self.save_result.is_some()
    }

    fn save_files(&self, vm: &Vm, time: std::time::Duration) -> Result<(), crate::guest::Lack> {
        self.saves
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((vm.id.clone(), time));
        self.save_result
            .clone()
            .unwrap_or(Err(crate::guest::Lack::Elsewhere))
    }

    fn version(&self) -> Option<String> {
        Some("0.4.3".into())
    }

    fn cached_networks(&self) -> Option<Vec<crate::session::networks::Network>> {
        self.networks().ok()
    }

    fn networks(&self) -> Result<Vec<crate::session::networks::Network>, String> {
        Ok(self
            .available
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    fn create_network(&self, name: &str) -> Result<crate::session::networks::Network, String> {
        let mut list = self.available.lock().unwrap_or_else(|e| e.into_inner());
        let network = crate::session::networks::Network {
            id: format!("n{}", list.len() + 1),
            name: name.into(),
            subnet_cidr: format!("10.90.{}.0/24", list.len()),
            internet_enabled: true,
        };
        list.push(network.clone());
        Ok(network)
    }

    fn update_vm(
        &self,
        id: &str,
        change: &crate::session::edit::Change,
    ) -> Result<Vec<String>, String> {
        if let Some(error) = &*self.failure.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(error.clone());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let vm = state
            .as_mut()
            .ok()
            .and_then(|s| s.vms.iter_mut().find(|vm| vm.id == id))
            .ok_or_else(|| id.to_owned())?;
        if let Some(name) = &change.name {
            vm.name.clone_from(name);
        }
        change.wish.apply(vm);
        if let Some(old) = change.remove {
            vm.port_forwards.retain(|r| *r != old);
        }
        if let Some(rule) = change.publish {
            vm.port_forwards.retain(|r| r.key() != rule.key());
            vm.port_forwards.push(rule);
        }
        if change.restart {
            vm.state = VmState::Running;
            if let Some(next) = vm.kernel_next.take() {
                vm.kernel_version = Some(next);
            }
        }
        Ok(self.update_warnings.clone())
    }

    fn resources(&self) -> Option<serde_json::Value> {
        self.resource_reads.fetch_add(1, Ordering::Relaxed);
        self.resources.clone()
    }

    fn update_check(&self) -> Result<crate::host::UpdateCheck, String> {
        self.update_reads.fetch_add(1, Ordering::Relaxed);
        self.release.clone().map(|report| crate::host::UpdateCheck {
            path: "firecrab".into(),
            report,
            applied: None,
        })
    }

    fn catalog(&self) -> Result<Catalog, String> {
        let mut catalog = if self.basic_commands {
            Catalog::from_pages("linux", include_str!("../tests/help/linux.txt"))?
        } else {
            Catalog::from_pages("macos", include_str!("../tests/help/macos-next.txt"))?
        };
        catalog.destinations(None, &self.table("host list", &At::default())?);
        if let Ok(snapshot) = self.snapshot() {
            catalog.configure(snapshot.abilities, self.can_save_files());
        }
        Ok(catalog)
    }

    fn table(&self, path: &str, _at: &At) -> Result<Table, String> {
        self.sample_table(path)
    }

    fn run(&self, line: &Line, stop: &Stop, send: &mut dyn FnMut(Output)) -> End {
        self.sample_run(line, stop, send)
    }

    fn command(&self, line: &Line) -> Result<Command, String> {
        self.record_line(line)?;
        if let Some(path) = &self.program {
            let mut command = Command::new(path);
            command.args(&line.args);
            return Ok(command);
        }
        self.shell("", None)
    }

    fn open_command(&self, line: &Line) -> Result<(), String> {
        self.outside.fetch_add(1, Ordering::Relaxed);
        self.record_line(line)
    }

    fn usage(&self) -> Option<firecrab_api_types::UsageResponse> {
        Some(usage::sample(&self.snapshot().ok()?.vms))
    }

    fn snapshot(&self) -> Result<Snapshot, Trouble> {
        self.state.lock().unwrap().clone()
    }

    fn choices(&self) -> Result<Choices, String> {
        Ok(self.choices.lock().unwrap().clone().ordered())
    }

    fn follows_imports(&self) -> bool {
        false
    }
    fn kernels(&self) -> Result<crate::session::kernels::List, String> {
        self.sample_kernels()
    }
    fn change_kernel(
        &self,
        change: &crate::session::kernels::Change,
        stop: &Stop,
        send: &mut dyn FnMut(crate::session::kernels::Event),
    ) -> Result<(), String> {
        self.run_kernel(change, stop, send)
    }
    fn image_library(&self) -> Result<crate::session::imports::Library, String> {
        let mut images = self.choices()?.images;
        for image in &mut images {
            image.rootfs_size_bytes = match image.alias.split('-').next().unwrap_or_default() {
                "ubuntu" => 191,
                "debian" => 118,
                "alpine" => 46,
                "fedora" => 290,
                "almalinux" => 303,
                "rocky" => 285,
                _ => 192,
            } * 1_000_000;
        }
        Ok(crate::session::imports::Library { images })
    }

    fn image_imports(&self) -> Result<Vec<crate::session::imports::Job>, String> {
        Ok(vec![])
    }

    fn import_image(
        &self,
        reference: &str,
        progress: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<String, String> {
        if self.interactive {
            for i in 0..=24 {
                progress(Some(crate::session::imports::Job {
                    alias: reference.replace([':', '/'], "-"),
                    reference: reference.into(),
                    status: "running".into(),
                    step: Some(if i < 24 { "downloading" } else { "unpacking" }.into()),
                    downloaded_bytes: Some(i * 10_000_000),
                    total_bytes: Some(240_000_000),
                    ..Default::default()
                }));
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        self.download(reference)
    }

    fn delete_image(&self, alias: &str) -> Result<(), String> {
        if self
            .snapshot()
            .is_ok_and(|s| s.vms.iter().any(|v| v.template == alias))
        {
            return Err("in_use".into());
        }
        self.choices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .images
            .retain(|i| i.alias != alias);
        Ok(())
    }

    fn act_with_progress(
        &self,
        action: &Action,
        downloaded: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<(), String> {
        self.asked.lock().unwrap().push(action.clone());
        let mut template = String::new();
        if let Action::Create(new) = action {
            template = match &new.image {
                None => {
                    let words = *self.words.lock().unwrap_or_else(|e| e.into_inner());
                    return Err(words.t("command.from_list").into());
                }
                Some(SandboxImage::Installed(alias)) => alias.clone(),
                Some(SandboxImage::Download(_, reference)) => {
                    let alias = self.download(reference)?;
                    downloaded(None);
                    alias
                }
            };
        }
        if let Some(failure) = &*self.failure.lock().unwrap() {
            return Err(failure.clone());
        }
        if self.interactive
            && let Action::Terminal { vm, .. } = action
        {
            let command = self.shell(vm, None)?;
            let args: Vec<_> = command.get_args().map(ToOwned::to_owned).collect();
            let words = *self.words.lock().unwrap_or_else(|e| e.into_inner());
            crate::terminal::open(
                Path::new(command.get_program()),
                &args,
                None,
                "Firecrab",
                false,
                words,
            )?;
        }
        if let Ok(snapshot) = &mut *self.state.lock().unwrap() {
            let set = |vms: &mut Vec<Vm>, id: &str, state| {
                vms.iter_mut()
                    .filter(|vm| vm.id == id)
                    .for_each(|vm| vm.state = state);
            };
            match action {
                Action::Start(id) | Action::Terminal { vm: id, .. } => {
                    if let Some(vm) = snapshot.vms.iter_mut().find(|v| &v.id == id)
                        && vm.state.can_start()
                        && let Some(next) = vm.kernel_next.take()
                    {
                        vm.kernel_version = Some(next);
                        vm.kernel_refused = None;
                    }
                    set(&mut snapshot.vms, id, VmState::Running)
                }
                Action::Stop(id) => set(&mut snapshot.vms, id, VmState::Stopped),
                Action::Delete(id) => snapshot.vms.retain(|vm| vm.id != *id),
                Action::Create(new) => {
                    let mut made = vm("new", &new.name, &template, VmState::Running);
                    made.disk_gb = new.disk_gb;
                    snapshot.vms.push(made);
                }
                Action::Disconnect { folder, .. } => {
                    snapshot.folders.retain(|row| row.folder != *folder);
                }
                Action::Resolve { file, .. } => {
                    for row in &mut snapshot.folders {
                        let root = row.folder.clone();
                        row.conflicts.retain(|c| root.join(&c.path) != *file);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn shell(&self, vm: &str, _folder: Option<&Path>) -> Result<Command, String> {
        let mut command = Command::new(crate::terminal::helper()?);
        let words = *self.words.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = state
            .as_mut()
            .map_err(|error| words.notice(Some(error)).1)?;
        let sandbox = snapshot.vms.iter_mut().find(|row| row.id == vm);
        let (name, image) = sandbox.map_or(("dev", "ubuntu"), |row| {
            row.state = VmState::Running;
            (row.name.as_str(), row.template.as_str())
        });
        command.args(["--sample-shell", name, image, "--lang", words.lang.tag()]);
        Ok(command)
    }

    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.picked.lock().unwrap().clone()
    }
}
