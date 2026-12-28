use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{CREATE, Jobs, Msg, News, Session, try_job};
use crate::commands::{
    At, Catalog, Choice, End, Form, Kind, Line, Output, STOP_LIMIT, Stop, Table, Value,
};
use crate::host::Action;

pub enum Reply {
    Catalog(usize, Result<Catalog, String>),
    Table(usize, String, At, Result<Table, String>),
    Choices(usize, Value, Result<(Vec<Choice>, Option<Table>), String>),
    Api(usize),
    Output(String),
    Ended(String, End),
    Opened(String, Result<(), String>),
}

impl From<Reply> for Msg {
    fn from(reply: Reply) -> Self {
        Self::Commands(Box::new(reply))
    }
}

/// Separate from sandbox notices: a face knows which output it already shows.
#[derive(Debug)]
pub enum CommandNews {
    Ended {
        path: String,
        text: String,
        failed: bool,
    },
}

pub struct Run {
    pub line: Line,
    pub started: Instant,
    pub output: Output,
    pub end: Option<End>,
    /// Terminal output never passes through the transcript.
    pub terminal: Option<crate::terminals::Key>,
    stop: Stop,
    deleting: Option<String>,
    latest: Arc<Mutex<Option<Output>>>,
}

impl Run {
    pub fn changed(&self) -> bool {
        // A terminal keeps its final screen on the form, even after a successful change.
        self.terminal.is_none()
            && matches!(self.line.kind, Kind::Change | Kind::Danger)
            && self.end.as_ref().is_some_and(|end| end.exit.success())
    }

    pub fn running(&self) -> bool {
        self.end.is_none()
    }

    pub(crate) fn failed_to_start(&self) -> bool {
        self.terminal.is_some()
            && matches!(
                self.end.as_ref().map(|end| &end.exit),
                Some(crate::commands::Exit::NotStarted(_))
            )
    }

    pub(crate) fn status(&self, words: crate::words::Words) -> String {
        use crate::commands::Exit;
        let Some(end) = &self.end else {
            return words.running(self.started.elapsed());
        };
        match &end.exit {
            Exit::Code(0) if self.terminal.is_some() => words.t("term.done").into(),
            Exit::Code(code) if self.terminal.is_some() => {
                words.fill("term.ended", &[("code", &code.to_string())])
            }
            _ => words.ended(end),
        }
    }

    pub fn stopping(&self) -> bool {
        self.running() && self.stop.asked()
    }

    fn read(&mut self) {
        if let Some(output) = self.latest.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.output = output;
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.ask();
    }
}

#[derive(Default)]
struct Workers {
    closing: bool,
    active: Vec<(Stop, JoinHandle<()>)>,
}

/// A signal listener can stop the commands without taking the session lock.
#[derive(Clone, Default)]
pub struct Shutdown(Arc<Mutex<Workers>>);

impl Shutdown {
    pub(crate) fn spawn_setup(&self, stop: Stop, work: impl FnOnce() + Send + 'static) {
        let mut workers = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !workers.closing {
            workers.active.retain(|(_, worker)| !worker.is_finished());
            workers.active.push((stop, thread::spawn(work)));
        }
    }

    // Both sessions get the same grace period, even if one command ignores interruption.
    pub(crate) fn shutdown_with(&self, other: Option<&Self>) {
        thread::scope(|scope| {
            if let Some(other) = other {
                scope.spawn(|| other.shutdown());
            }
            self.shutdown();
        });
    }

    pub fn shutdown(&self) {
        let current = thread::current().id();
        let deadline = Instant::now() + STOP_LIMIT + Duration::from_millis(500);
        let mut workers = self.0.lock().unwrap_or_else(|e| e.into_inner());
        workers.closing = true;
        for (stop, _) in &workers.active {
            stop.ask();
        }
        loop {
            workers.active.retain(|(_, worker)| !worker.is_finished());
            if workers
                .active
                .iter()
                .all(|(_, worker)| worker.thread().id() == current)
                || Instant::now() >= deadline
            {
                return;
            }
            drop(workers);
            thread::sleep(Duration::from_millis(10));
            workers = self.0.lock().unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[derive(Default)]
pub struct CommandState {
    pub catalog: Option<Result<Catalog, String>>,
    pub form: Option<Form>,
    pub tables: HashMap<String, Result<Table, String>>,
    pub runs: HashMap<String, Run>,
    pub(crate) recent: Vec<String>,
    foreground: Option<VecDeque<Line>>,
    pub(super) opening: Vec<String>,
    failed_saves: BTreeSet<String>,
    news: Vec<CommandNews>,
    catalog_id: usize,
    table_ids: HashMap<String, usize>,
    pub(super) table_at: HashMap<String, At>,
    choice_ids: HashMap<Value, usize>,
    api: Option<mpsc::Sender<usize>>,
    pending_api: Option<usize>,
    inline: Option<(mpsc::Sender<Msg>, mpsc::Receiver<Msg>)>,
    shutdown: Shutdown,
    request: usize,
}

impl CommandState {
    pub(crate) fn opened(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(5);
    }

    /// A face with its own terminal receives interactive lines after checks and saves.
    pub(crate) fn use_calling_terminal(&mut self) {
        self.foreground.get_or_insert_default();
    }

    pub(crate) fn take_foreground(&mut self) -> Option<Line> {
        self.foreground.as_mut()?.pop_front()
    }

    pub fn catalog(&self) -> Option<&Catalog> {
        self.catalog.as_ref()?.as_ref().ok()
    }

    pub fn run(&self, path: &str) -> Option<&Run> {
        self.runs.get(path)
    }

    pub(crate) fn waiting(&self, path: &str) -> bool {
        self.opening.iter().any(|name| name == path)
    }

    pub fn can_run(&self, path: &str) -> bool {
        !self.waiting(path)
            && !self.run(path).is_some_and(Run::running)
            && self.runs.values().filter(|run| run.running()).count() + self.opening.len() < 8
    }

    pub fn news(&mut self) -> Vec<CommandNews> {
        std::mem::take(&mut self.news)
    }

    pub fn stop_all(&self) {
        for run in self.runs.values().filter(|r| r.running()) {
            run.stop.ask();
        }
    }
}

impl Drop for CommandState {
    fn drop(&mut self) {
        self.shutdown.shutdown();
    }
}

fn api_timer(send: Arc<dyn Fn(Msg) + Send + Sync>) -> mpsc::Sender<usize> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(mut id) = rx.recv() {
            loop {
                match rx.recv_timeout(Duration::from_millis(600)) {
                    Ok(newer) => id = newer,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            send(Reply::Api(id).into());
        }
    });
    tx
}

impl Session {
    pub fn shutdown_handle(&self) -> Shutdown {
        self.commands.shutdown.clone()
    }

    pub fn shutdown(&self) {
        self.commands.shutdown.shutdown();
    }

    pub fn load_catalog(&mut self) -> Vec<News> {
        self.commands.catalog_id += 1;
        let id = self.commands.catalog_id;
        self.job(move |host| Reply::Catalog(id, host.catalog()).into())
    }

    pub fn load_table(&mut self, path: &str, at: At) -> Vec<News> {
        self.commands.tables.remove(path);
        self.around.tables.remove(path);
        self.read_table(path, at)
    }

    fn read_table(&mut self, path: &str, at: At) -> Vec<News> {
        let path = path.to_owned();
        self.commands.request += 1;
        let id = self.commands.request;
        self.commands.table_ids.insert(path.clone(), id);
        self.job(move |host| {
            let result = try_job(|| host.table(&path, &at)).flatten();
            Reply::Table(id, path, at, result).into()
        })
    }

    pub(crate) fn boot_log(&self, id: &str) -> Option<Form> {
        self.vm(id)
            .filter(|vm| vm.state == crate::host::VmState::Error)?;
        let command = self.commands.catalog()?.command("vm logs")?;
        let mut form = Form::new(command);
        form.field("<VM>")?;
        form.set("<VM>", id);
        Some(form)
    }

    pub fn open_form(&mut self, mut form: Form) -> Vec<News> {
        form.hide_json();
        self.commands.opened(&form.command.path);
        self.commands.form = Some(form);
        self.load_values(None)
    }

    pub fn set_field(&mut self, name: &str, value: impl Into<String>) -> Vec<News> {
        let state = &mut self.commands;
        let Some(form) = state.form.as_mut() else {
            return Vec::new();
        };
        let value = value.into();
        if form.value(name) == value {
            return Vec::new();
        }
        form.set(name, value);
        match name {
            "--api" if let Jobs::Threads { send, .. } = &self.jobs => {
                state.choice_ids.clear();
                state.request += 1;
                for field in &mut form.command.fields {
                    field.loading = field.kind.list().is_some();
                }
                let api = state.api.get_or_insert_with(|| api_timer(send.clone()));
                state.pending_api = Some(state.request);
                if api.send(state.request).is_err() {
                    return self.load_values(None);
                }
                Vec::new()
            }
            "--api" | "--host" => self.load_values(None),
            "<POOL>" => self.load_values(Some(Value::Lease)),
            _ => Vec::new(),
        }
    }

    fn load_values(&mut self, only: Option<Value>) -> Vec<News> {
        let Some(form) = self.commands.form.as_mut() else {
            return Vec::new();
        };
        if only.is_none() {
            self.commands.choice_ids.clear();
            self.commands.pending_api = None;
        }
        self.commands.request += 1;
        let id = self.commands.request;
        let mut kinds = Vec::new();
        for field in &mut form.command.fields {
            if field.kind.list().is_some() && only.is_none_or(|v| v == field.kind) {
                field.loading = true;
                if !kinds.contains(&field.kind) {
                    kinds.push(field.kind);
                }
            }
        }
        let form = form.clone();
        if only.is_none() {
            self.load_around();
        }
        let mut news = Vec::new();
        for kind in kinds {
            self.commands.choice_ids.insert(kind, id);
            let form = form.clone();
            news.extend(self.job(move |host| {
                let choices =
                    try_job(|| crate::commands::choices(host, kind, &form.at(), &form)).flatten();
                Reply::Choices(id, kind, choices).into()
            }));
        }
        news
    }

    /// After checking the form and, if needed, asking the question.
    pub fn run(&mut self, line: Line) -> Vec<News> {
        self.try_run(line)
            .unwrap_or_else(|text| vec![News::Said(text.into(), true)])
    }

    pub(crate) fn try_run(&mut self, line: Line) -> Result<Vec<News>, &'static str> {
        if !self.commands.can_run(&line.path) {
            return Err(self.words.t("command.busy"));
        }
        if line.stops_here() {
            let targets = self.stop_targets(&line);
            if !targets.is_empty() {
                return self.check_stop(targets, Some(line));
            }
        }
        self.launch(line)
    }

    pub(super) fn run_checked(&mut self, line: Line) -> Vec<News> {
        self.launch(line)
            .unwrap_or_else(|text| vec![News::Said(text.into(), true)])
    }

    fn launch(&mut self, line: Line) -> Result<Vec<News>, &'static str> {
        let path = line.path.clone();
        if !self.commands.can_run(&path) {
            return Ok(Vec::new());
        }
        if line.save_files {
            self.commands.opening.push(path);
            return Ok(self.save_before_command(line));
        }
        if self.commands.failed_saves.remove(&path) {
            self.command_saves(&path, true);
        }
        if line.needs_terminal()
            && let Some(queue) = self.commands.foreground.as_mut()
        {
            queue.push_back(line);
            return Ok(Vec::new());
        }
        let shutdown = self.shutdown_handle();
        let mut workers = shutdown.0.lock().unwrap_or_else(|e| e.into_inner());
        if workers.closing {
            return Ok(Vec::new());
        }
        if line.needs_terminal() && line.applies_update() {
            self.update_terminal_opened();
        }
        if line.outside_update() {
            drop(workers);
            self.commands.opening.push(path.clone());
            return Ok(self.job(move |host| Reply::Opened(path, host.open_command(&line)).into()));
        }
        let removed = if path == "vm delete" && line.at == At::default() {
            self.snapshot()
                .and_then(|snapshot| {
                    snapshot.vms.iter().find(|vm| {
                        line.args
                            .last()
                            .is_some_and(|id| *id == vm.id || *id == vm.name)
                    })
                })
                .cloned()
        } else {
            None
        };
        let terminal = if line.needs_terminal() {
            let size = crate::terminals::Size { rows: 24, cols: 80 };
            match self.terminals.command(&path, size) {
                Ok(pair) => Some(pair),
                Err(reason) => return Err(self.words.t(reason)),
            }
        } else {
            if let Some(key) = self.commands.run(&path).and_then(|r| r.terminal) {
                self.terminals.close(key);
            }
            None
        };
        let stop = Stop::default();
        let latest = Arc::new(Mutex::new(None));
        let run = Run {
            line: line.clone(),
            started: Instant::now(),
            output: Output::default(),
            end: None,
            terminal: terminal.as_ref().map(|(id, _)| *id),
            stop: stop.clone(),
            deleting: removed.as_ref().map(|vm| vm.id.clone()),
            latest: latest.clone(),
        };
        self.commands.runs.insert(path.clone(), run);
        if let Some((_, terminal)) = terminal {
            let host = self.host.clone();
            let send: Arc<dyn Fn(Msg) + Send + Sync> = match &self.jobs {
                Jobs::Threads { send, .. } => send.clone(),
                Jobs::Inline => {
                    let (tx, _) = self.commands.inline.get_or_insert_with(mpsc::channel);
                    let tx = tx.clone();
                    Arc::new(move |reply| {
                        let _ = tx.send(reply);
                    })
                }
            };
            let cancel = stop.clone();
            let worker = thread::spawn(move || {
                let start = Instant::now();
                let command = host.command(&line);
                let exit = terminal.run(command, stop);
                if exit.success()
                    && let Some(vm) = removed
                {
                    host.guests().removed(&vm);
                }
                let end = End {
                    exit,
                    elapsed: start.elapsed(),
                };
                send(Reply::Ended(path, end).into());
            });
            workers.active.retain(|(_, worker)| !worker.is_finished());
            workers.active.push((cancel, worker));
            return Ok(Vec::new());
        }
        Ok(match &self.jobs {
            Jobs::Inline => {
                drop(workers);
                let end = self.host.run(&line, &stop, &mut |output| {
                    *latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(output);
                });
                if end.exit.success()
                    && let Some(vm) = removed
                {
                    self.host.guests().removed(&vm);
                }
                self.apply_command(Reply::Ended(path, end))
            }
            Jobs::Threads { send, .. } => {
                let host = self.host.clone();
                let send = send.clone();
                let cancel = stop.clone();
                let worker = thread::spawn(move || {
                    let end = host.run(&line, &stop, &mut |output| {
                        // Only one snapshot waits for a slow reader.
                        let previous = latest
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .replace(output);
                        if previous.is_none() {
                            send(Reply::Output(path.clone()).into());
                        }
                    });
                    if end.exit.success()
                        && let Some(vm) = removed
                    {
                        host.guests().removed(&vm);
                    }
                    send(Reply::Ended(path, end).into());
                });
                workers.active.retain(|(_, worker)| !worker.is_finished());
                workers.active.push((cancel, worker));
                Vec::new()
            }
        })
    }

    /// An interactive program cannot run synchronously even in a view with inline jobs.
    #[cfg(feature = "window")]
    pub(crate) fn inline_reply(&self) -> Option<Msg> {
        self.commands.inline.as_ref()?.1.try_recv().ok()
    }

    #[cfg(feature = "window")]
    pub(crate) fn command_window(&mut self, path: &str) -> Vec<News> {
        let Some(run) = self.commands.run(path).filter(|r| r.failed_to_start()) else {
            return Vec::new();
        };
        if self.commands.waiting(path) {
            return Vec::new();
        }
        let line = run.line.clone();
        self.commands.opening.push(path.into());
        self.job(move |host| Reply::Opened(line.path.clone(), host.open_command(&line)).into())
    }

    pub fn stop(&self, path: &str) {
        if let Some(run) = self.commands.run(path) {
            run.stop.ask();
        }
    }

    pub(super) fn after_command_save(&mut self, mut line: Line, saved: bool) -> Vec<News> {
        self.commands.opening.retain(|path| *path != line.path);
        if saved {
            line.save_files = false;
            return self.run_checked(line);
        }
        // A new submission must show the warning before the command can run.
        self.commands.failed_saves.insert(line.path.clone());
        self.command_saves(&line.path, false);
        vec![News::Said(
            self.words.of(crate::words::label::STOP_WARNING).into(),
            true,
        )]
    }

    fn command_saves(&mut self, path: &str, enabled: bool) {
        if let Some(Ok(catalog)) = &mut self.commands.catalog {
            for command in catalog
                .groups
                .iter_mut()
                .flat_map(|group| &mut group.commands)
            {
                if command.path == path {
                    command.save_files = enabled;
                }
            }
        }
        if let Some(form) = &mut self.commands.form
            && form.command.path == path
        {
            form.command.save_files = enabled;
        }
    }

    pub(super) fn work_counts(&self) -> (u64, u64) {
        let tasks = self.ai.as_ref().map_or(0, |desk| desk.quit().len());
        (self.terminals.open_count() as u64, tasks as u64)
    }

    pub fn unfinished(&self) -> Option<String> {
        let (terminals, count) = self.work_counts();
        let lines: Vec<String> = [
            self.unfinished_command(),
            (count > 0).then(|| self.words.count("ai.all_quit", count)),
            (terminals > 0).then(|| self.words.count("term.quit", terminals)),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    pub(super) fn unfinished_command(&self) -> Option<String> {
        if let Some(Action::Create(new)) = self.doing(CREATE) {
            return Some(self.words.unfinished_sandbox(&new.name));
        }
        let run = self
            .commands
            .runs
            .values()
            .filter(|r| r.running() && r.terminal.is_none() && r.line.kind != Kind::Read)
            .min_by_key(|r| r.started)?;
        Some(self.words.unfinished(self.command_name(&run.line.path)))
    }

    fn command_name<'a>(&'a self, path: &'a str) -> &'a str {
        self.commands
            .catalog()
            .and_then(|catalog| catalog.command(path))
            .map_or(path, |command| command.name(self.words))
    }

    pub(super) fn apply_command(&mut self, reply: Reply) -> Vec<News> {
        let state = &mut self.commands;
        match reply {
            Reply::Catalog(id, result) if state.catalog_id == id => {
                state.catalog = Some(result);
                self.sync_abilities();
            }
            Reply::Table(id, path, at, result) if state.table_ids.get(&path) == Some(&id) => {
                state.table_ids.remove(&path);
                if state.form.as_ref().map(Form::at).unwrap_or_default() == at {
                    if let Ok(table) = &result {
                        self.around.tables.insert(path.clone(), table.clone());
                    } else {
                        self.around.tables.remove(&path);
                    }
                }
                state.table_at.insert(path.clone(), at);
                state.tables.insert(path, result);
            }
            Reply::Api(id) if state.pending_api == Some(id) => return self.load_values(None),
            Reply::Choices(id, kind, choices) if state.choice_ids.get(&kind) == Some(&id) => {
                if let Some(form) = &mut state.form {
                    form.set_choices(
                        kind,
                        choices
                            .map(|(choices, table)| {
                                if let (Some(path), Some(table)) = (kind.list(), table)
                                    && !matches!(path, "pool leases" | "folder list")
                                    && (path != "vm list" || self.around.vms.is_empty())
                                {
                                    self.around.tables.insert(path.into(), table);
                                }
                                choices
                            })
                            .map_err(|e| crate::cli::explain(&e, self.words, None).text),
                    );
                }
            }
            Reply::Output(path) => {
                if let Some(run) = state.runs.get_mut(&path) {
                    run.read();
                }
            }
            Reply::Ended(path, end) => return self.ended(path, end),
            Reply::Opened(path, result) => {
                state.opening.retain(|p| *p != path);
                if let Err(error) = result {
                    return vec![News::Said(error, true)];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn ended(&mut self, path: String, end: End) -> Vec<News> {
        let text = self.words.command_done(self.command_name(&path), &end);
        let Some(run) = self.commands.runs.get_mut(&path) else {
            return Vec::new();
        };
        run.read();
        let failed = !end.exit.success();
        self.commands.news.push(CommandNews::Ended {
            path: path.clone(),
            text,
            failed,
        });
        run.end = Some(end);
        if run.line.kind == Kind::Read && run.terminal.is_none() {
            return Vec::new();
        }
        let host_changed = !failed
            && changed_host(
                &run.line,
                self.commands.catalog.as_ref().and_then(|c| c.as_ref().ok()),
            );
        let deleted = run.deleting.take().filter(|_| !failed);
        if !failed && run.line.applies_update() {
            self.update_applied();
        }
        let mut news = self.refresh();
        if let Some(id) = deleted {
            news.push(News::Deleted(id));
        }
        let root = path.split_whitespace().next().unwrap_or_default();
        if root == "ssh-key" {
            self.ssh_act(super::ssh::Act::List);
            return news;
        }
        if root == "service" && self.panel.service_opened() {
            self.open_panel("service");
        }
        let mut lists = BTreeSet::new();
        let list = format!("{root} list");
        if self
            .commands
            .catalog()
            .is_some_and(|c| c.command(&list).is_some())
        {
            lists.insert(list);
        }
        if matches!(root, "host" | "update") {
            lists.extend(self.commands.tables.keys().cloned());
            lists.extend(self.commands.table_ids.keys().cloned());
            if host_changed {
                self.commands.tables.clear();
                self.commands.table_at.clear();
                self.commands.choice_ids.clear();
            }
            news.extend(self.load_catalog());
        }
        self.load_around();
        for list in lists {
            news.extend(self.read_table(&list, At::default()));
        }
        news
    }
}

fn changed_host(line: &Line, catalog: Option<&Catalog>) -> bool {
    if catalog.is_some_and(|c| c.api.is_some()) {
        return false;
    }
    let current = catalog
        .and_then(|c| c.current.as_ref())
        .map(|host| &host.name);
    match line.path.as_str() {
        "host use" => line.args.last() != current,
        "host add" => {
            line.args.iter().any(|a| a == "--use") || line.args.iter().rev().nth(1) == current
        }
        "host remove" => line.args.last() == current,
        _ => false,
    }
}
