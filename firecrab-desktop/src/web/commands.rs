//! Forms belong to a tab. The catalog, choice lists and command runs belong to the server.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{State, Words, film, lock};
use crate::commands::{At, Catalog, Choice, Field, Form, Kind, Line, Value as Input};
use crate::distro::Distro;
use crate::host::{Host, Trouble};
use crate::images::{self, Place, Suggestion};
use crate::plans::{self, Around, Control, Days, When};
use crate::session::{CommandNews, Jobs, Msg, Reply, Session};

type Values = BTreeMap<String, String>;

#[derive(Default)]
pub(super) struct Commands {
    loading: bool,
    pub(super) needs_service: bool,
    lists: VecDeque<List>,
    readers: VecDeque<Reader>,
    reading: u64,
    runs: BTreeMap<String, Started>,
    next: u64,
}

// Session accepts replies for one open command. Tabs can have different commands open.
struct Reader {
    id: u64,
    session: Session,
}

impl Reader {
    fn fits(&self, form: &Form) -> bool {
        self.session
            .commands
            .form
            .as_ref()
            .is_some_and(|open| open.command.path == form.command.path && open.at() == form.at())
    }
}

struct Started {
    id: u64,
    revision: u64,
    lines: usize,
    values: Values,
    message: Option<String>,
}

struct List {
    path: String,
    at: At,
    kind: Input,
    choices: Result<Vec<Choice>, String>,
}

impl List {
    fn fits(&self, form: &Form, kind: Input) -> bool {
        self.path == form.command.path && self.kind == kind && self.at == form.at()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    path: String,
    #[serde(default)]
    values: Values,
    kind: Option<String>,
    confirm: Option<String>,
    window: Option<u64>,
    #[serde(default)]
    resume: bool,
    #[serde(default)]
    load: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
    id: u64,
    #[serde(default)]
    from: usize,
    #[serde(default)]
    offset: usize,
    revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    path: String,
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, u16> {
    serde_json::from_slice(body).map_err(|_| 400)
}

pub(super) enum Refusal {
    Status(u16),
    Busy(&'static str),
}

impl From<u16> for Refusal {
    fn from(status: u16) -> Self {
        Self::Status(status)
    }
}

pub(super) fn request(
    state: &Arc<Mutex<State>>,
    api: &str,
    body: &[u8],
    until: Instant,
) -> Result<Value, Refusal> {
    let mut s = lock(state);
    if Instant::now() >= until {
        return Err(Refusal::Status(503));
    }
    if !s.has_commands() {
        return Err(Refusal::Status(400));
    }
    match api {
        "/api/catalog" => return Ok(s.catalog()),
        "/api/film" => {
            let film::Watch {
                path,
                played,
                folded,
            } = parse(body)?;
            let cmd = s.known()?.command(&path).ok_or(400_u16)?.clone();
            let settings = s.hints.store_mut();
            if let Some(choice) = folded {
                drop(s);
                return super::actions::settings(state, until, |now| now.fold(path, choice))
                    .map_err(Into::into);
            }
            let seen = settings.get().seen_films.contains(&path);
            if played {
                if seen {
                    return Ok(Value::Null);
                }
                drop(s);
                return super::actions::settings(state, until, |now| {
                    now.seen_films.insert(path);
                })
                .map_err(Into::into);
            }
            let folded = crate::service::is_resource(&path) || settings.get().folded(&path);
            let autoplay = settings.get().films && !seen && !folded;
            let open =
                !folded && (settings.get().films || settings.get().open_films.contains(&path));
            let w = s.session.words;
            drop(s);
            let mut story = film::story(&cmd, w, autoplay);
            story["open"] = open.into();
            return Ok(story);
        }
        "/api/suggest" => {
            let Search { query } = parse(body)?;
            let installed = s.installed_images();
            let warnings = s
                .choices
                .as_ref()
                .and_then(|c| c.as_ref().ok())
                .into_iter()
                .flat_map(|c| c.linuxes())
                .filter(|row| row.needs_update)
                .map(|row| row.logo)
                .collect::<Vec<_>>();
            let w = s.session.words;
            drop(s);
            let rows: Vec<_> = images::suggest(&query, Place::Sandbox, &installed, &[w.lang.tag()])
                .iter()
                .map(|row| {
                    let mut item = suggestion(row, w);
                    if warnings.contains(&row.logo) {
                        item["detail"] = w.t("guest.needs_update").into();
                    }
                    item["download"] = super::actions::download(&row.value).is_some().into();
                    item
                })
                .collect();
            return Ok(rows.into());
        }
        "/api/output" | "/api/stop" => {
            return s
                .read_run(parse(body)?, api == "/api/stop")
                .map_err(Into::into);
        }
        "/api/find" => {
            let Search { query } = parse(body)?;
            use crate::commands::search::Target;
            let vms = s.session.snapshot().map_or(&[][..], |s| s.vms.as_slice());
            let found = s
                .known()?
                .search(s.session.words, &query, vms, &s.session.commands.recent);
            return Ok(Value::Array(
                found
                    .into_iter()
                    .map(|hit| match hit.target {
                        Target::Page(page) => json!({"page":page,"name":hit.name,"kind":hit.kind}),
                        Target::Sandbox(vm) => json!({"vm":vm,"name":hit.name,"kind":hit.kind}),
                        Target::Command(path) => Value::String(path),
                    })
                    .collect(),
            ));
        }
        "/api/table" => {
            let Table { path } = parse(body)?;
            if !s.known()?.groups.iter().any(|g| g.list() == Some(&path)) {
                return Err(Refusal::Status(400));
            }
            let host = s.host.clone();
            drop(s);
            return table(state, host.as_ref(), &path).map_err(Into::into);
        }
        _ => {}
    }
    let mut input: Fields = parse(body)?;
    if input.kind.is_some() != (api == "/api/choices")
        || ((input.confirm.is_some() || input.window.is_some()) && api != "/api/run")
        || ((input.resume || input.load) && api != "/api/form")
    {
        return Err(Refusal::Status(400));
    }
    let mut form = s.form(&mut input)?;
    if let Some(source) = &input.kind {
        let host = s.host.clone();
        drop(s);
        return choices(state, host.as_ref(), form, source).map_err(Into::into);
    }
    if api == "/api/form" {
        if input.load {
            s.read_form(state, &form)?;
        }
        let value = s.preview(&mut form, &input)?;
        s.session.commands.opened(&form.command.path);
        return Ok(value);
    }
    run(state, s, form, input, until)
}

pub(super) fn suggestion(item: &Suggestion, w: Words) -> Value {
    let units = |end| item.name[..end].encode_utf16().count();
    let matches: Vec<_> = item
        .ranges
        .iter()
        .map(|r| [units(r.start), units(r.end)])
        .collect();
    json!({"name":item.name, "value":item.value, "matches":matches, "logo":item.logo,
        "detail": film::translated(w, &item.about), "installed":item.installed, "fits":item.fits})
}

fn choices(state: &Mutex<State>, host: &dyn Host, form: Form, source: &str) -> Result<Value, u16> {
    let kind = form
        .fields()
        .iter()
        .map(|f| f.kind)
        .find(|k| k.list() == Some(source))
        .ok_or(400_u16)?;
    let choices = host.choices_of(kind, &form.at(), &form);
    let answer = match &choices {
        Ok(items) => json!({"choices": options(items)}),
        Err(error) => {
            json!({"error": crate::cli::explain(error,lock(state).session.words,None).text})
        }
    };
    remember(&mut lock(state).commands.lists, &form, kind, choices);
    Ok(answer)
}

fn remember(
    lists: &mut VecDeque<List>,
    form: &Form,
    kind: Input,
    choices: Result<Vec<Choice>, String>,
) {
    lists.retain(|list| !list.fits(form, kind));
    if lists.len() == 32 {
        lists.pop_front();
    }
    lists.push_back(List {
        path: form.command.path.clone(),
        at: form.at(),
        kind,
        choices,
    });
}

fn run<'a>(
    state: &'a Mutex<State>,
    mut s: std::sync::MutexGuard<'a, State>,
    mut form: Form,
    input: Fields,
    until: Instant,
) -> Result<Value, Refusal> {
    let line = if crate::service::is_resource(&input.path) {
        let known = s.around(&form);
        let data = known
            .service
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .ok_or(409_u16)?;
        let mut network = data.network.clone();
        let mut values = data.values.map(Some);
        for (i, key) in ["--cpu", "--ram", "--disk"].into_iter().enumerate() {
            if !form.value(key).is_empty() {
                values[i] = form.value(key).parse().ok();
            }
        }
        if !form.value("--network").is_empty() {
            network.mode = form.value("--network").into();
        }
        if !form.value("--interface").is_empty() {
            network.device = form.value("--interface").into();
        }
        data.line(&form, values, &network, !form.value("--apply").is_empty())
            .ok_or(400_u16)?
    } else {
        form.line()
    };
    let warning = form.warning(s.session.words);
    if (warning.is_some() || input.confirm.is_some())
        && input.confirm.as_deref() != Some(&line.shown())
    {
        return Err(Refusal::Status(409));
    }
    // A different tab may have evicted a list since this tab opened its form.
    let missing: Vec<_> = form
        .fields()
        .iter()
        .filter(|f| {
            !f.value.is_empty()
                && f.kind.list().is_some()
                && !s.commands.lists.iter().any(|list| list.fits(&form, f.kind))
        })
        .map(|f| f.kind)
        .collect();
    if !missing.is_empty() {
        let host = s.host.clone();
        drop(s);
        for kind in missing {
            form.set_choices(kind, host.choices_of(kind, &form.at(), &form));
        }
        s = lock(state);
        if !s.has_commands() || s.known()?.command(&input.path).is_none() {
            return Err(Refusal::Status(400));
        }
    }
    if !form.check() {
        return Err(Refusal::Status(400));
    }
    if !s.session.commands.can_run(&input.path) {
        return Err(Refusal::Busy(s.session.words.t("command.busy")));
    }
    if Instant::now() >= until {
        return Err(Refusal::Status(503));
    }
    if let Some(id) = input.window
        && (s.commands.runs.get(&input.path).is_none_or(|r| r.id != id)
            || s.session
                .commands
                .run(&input.path)
                .is_none_or(|r| r.line != line || !r.failed_to_start()))
    {
        return Err(Refusal::Status(409));
    }
    let app_update = line.app_update();
    if !app_update && (line.outside_update() || input.window.is_some()) {
        let host = s.host.clone();
        let words = s.session.words;
        drop(s);
        return Ok(open(host, &line, words));
    }
    match s.session.try_run(line) {
        Ok(news) => s.notices(news),
        Err(reason) => {
            s.publish();
            return Err(Refusal::Busy(reason));
        }
    }
    if app_update {
        s.publish();
        return Ok(json!({"page":"update"}));
    }
    s.commands.next += 1;
    let id = s.commands.next;
    s.commands.runs.insert(
        input.path,
        Started {
            id,
            values: input.values,
            revision: 0,
            lines: 0,
            message: None,
        },
    );
    s.publish();
    Ok(json!({"id":id}))
}

fn open(host: Arc<dyn Host>, line: &Line, words: Words) -> Value {
    #[cfg(target_os = "linux")]
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .all(|key| std::env::var_os(key).is_none_or(|v| v.is_empty()))
    {
        return json!({"error":words.t("command.no_terminal"), "line":line.shown()});
    }
    match host.open_command(line) {
        Ok(()) => json!({"opened":words.of(crate::words::label::TERMINAL_OPENED)}),
        Err(error) => {
            json!({"error":crate::cli::explain(&error,words,None).text,"line":line.shown()})
        }
    }
}

fn table(state: &Mutex<State>, host: &dyn Host, path: &str) -> Result<Value, u16> {
    let table = match host.table(path, &At::default()) {
        Ok(table) => table,
        Err(error) => {
            let mut s = lock(state);
            let issue = crate::cli::explain(&error, s.session.words, None);
            s.commands.needs_service = matches!(issue.repair, Some(crate::cli::Repair::Service));
            return Ok(json!({"error":issue.text,"issue":issue}));
        }
    };
    let mut s = lock(state);
    s.commands.needs_service = false;
    let w = s.session.words;
    let group = s
        .known()?
        .groups
        .iter()
        .find(|g| g.list() == Some(path))
        .ok_or(400_u16)?
        .clone();
    s.session
        .commands
        .tables
        .insert(path.to_owned(), Ok(table.clone()));
    s.lists_changed();
    let vms = s
        .session
        .snapshot()
        .map(|snap| snap.vms.clone())
        .unwrap_or_default();
    drop(s);
    let columns: Vec<_> = table
        .columns
        .iter()
        .filter(|c| !c.key)
        .map(|c| json!({"title":c.title(w),"less":c.less,"code":c.code}))
        .collect();
    let rows: Vec<_> = table
        .items
        .iter()
        .map(|row| {
            let cells: Vec<_> = table
                .row(row, w, &vms)
                .into_iter()
                .zip(&table.columns)
                .filter_map(|(cell, c)| (!c.key).then_some(cell))
                .collect();
            let menu: Vec<_> = group
                .menu(row)
                .iter()
                .map(|cmd| {
                    let form = Form::with(cmd, row);
                    let values: Values = form
                        .fields()
                        .iter()
                        .filter(|f| !f.value.is_empty())
                        .map(|f| (f.name.clone(), f.value.clone()))
                        .collect();
                    json!({
                        "path": cmd.path,
                        "values": values,
                        "warning": form.warning(w).is_some()
                    })
                })
                .collect();
            let item = cells.first().map(String::as_str).unwrap_or_default();
            let image = row.distro().map(|d| {
                json!({"name":d.name,"logo":d.logo.key(),"alias":row.alias(),
                    "version":table.get(row,"VERSION")})
            });
            let network=(path=="network list").then_some(row.choice.value.as_str());
            let vm=(path=="vm list").then_some(row.choice.value.as_str());
            json!({"cells":cells, "network":network, "vm":vm, "image":image, "menu":menu, "more": w.fill("word.more_for", &[("item", item)])})
        })
        .collect();
    Ok(json!({"columns":columns,"rows":rows,"warning":table.warning,"empty":group.empty(w)}))
}

fn options(choices: &[Choice]) -> Vec<(&str, String)> {
    choices
        .iter()
        .map(|c| (c.value.as_str(), c.shown()))
        .collect()
}

fn field(f: &Field, w: Words, path: &str) -> Value {
    let rule = f.size_rule(path);
    let label = if rule.is_some() {
        plans::summary_label(f, w)
    } else {
        f.label(w)
    };
    let kind = match f.kind {
        Input::Flag | Input::DangerFlag => "flag",
        Input::Number => "number",
        Input::List => "list",
        Input::VmOrText => "suggest",
        Input::Folder | Input::Words => "path",
        _ if f.kind.list().is_some() || !f.choices.is_empty() => "select",
        _ if matches!(f.name.as_str(), "--api" | "--mount-path" | "<REFERENCE>") => "path",
        _ => "text",
    };
    json!({
        "name":f.name, "kind":kind, "source": f.kind.list(),
        "label":label, "rule":rule, "help":if rule.is_some(){""}else{f.help(w)}, "default":f.default, "value":f.value,
        "problem":f.problem.map(|p| w.of(p)),
        "choices":options(&f.choices), "loading":f.loading, "error":f.error.as_ref().map(|e|crate::cli::explain(e,w,None).text)
    })
}

fn question(a: plans::Asked<'_>, w: Words, around: &Around) -> Value {
    let f = a.field;
    let choices: Vec<_> = f
        .choices
        .iter()
        .map(|choice| {
            let mut name = choice.name.clone();
            let mut logo = None;
            let mut on = true;
            if a.control == Control::Cards {
                let distro = Distro::of(&choice.value);
                name = distro.name;
                logo = Some(distro.logo.key());
            } else if f.takes(Input::Vm)
                && let Some((distro, state)) = around.sandbox(&choice.value)
            {
                logo = Some(distro.logo.key());
                on = !state.can_start();
            }
            json!({"value":choice.value, "name":name, "detail":choice.detail, "logo":logo, "on":on})
        })
        .collect();
    let chips: Vec<_> =
        a.of.iter()
            .map(|value| {
                let label = a.chip(value, w);
                json!({"value":value, "name":label})
            })
            .collect();
    json!({"name":f.name, "control":film::control(a.control), "other":a.other(), "unit":a.unit(w), "label":a.label(w),
        "items":if a.control == Control::Chips { chips } else { choices }})
}

fn when(form: &Form) -> Option<Value> {
    let When { days, time } = When::read(form)?;
    let mut value = json!({"key":days.key(),"time":time});
    match days {
        Days::Once { date, offset } => {
            value["date"] = date.into();
            value["offset"] = offset.into();
        }
        Days::On(chosen) => {
            value["days"] = json!(chosen.iter().map(|d| d.key()).collect::<Vec<_>>());
        }
        _ => {}
    }
    Some(value)
}

impl State {
    fn installed_images(&self) -> Vec<String> {
        if let Some(Ok(choices)) = &self.choices {
            return choices
                .images
                .iter()
                .filter(|row| row.installed)
                .map(|row| row.alias.clone())
                .collect();
        }
        let Some(Ok(table)) = self.session.commands.tables.get("image list") else {
            return Vec::new();
        };
        table
            .items
            .iter()
            .filter(|item| {
                matches!(
                    table.get(item, "INSTALLED").to_ascii_lowercase().as_str(),
                    "yes" | "true"
                )
            })
            .map(|item| item.choice.value.clone())
            .collect()
    }

    pub fn has_commands(&self) -> bool {
        !matches!(
            self.session.state(),
            None | Some(Err(Trouble::NoCommand | Trouble::Setup(_)))
        )
    }

    fn known(&self) -> Result<&Catalog, u16> {
        self.session.commands.catalog().ok_or(400)
    }

    fn catalog(&mut self) -> Value {
        let w = self.session.words;
        if self.commands.loading {
            return json!({"loading": true});
        }
        let catalog = match &self.session.commands.catalog {
            Some(Ok(catalog)) => catalog,
            Some(Err(error)) => {
                let issue = crate::cli::explain(error, w, None);
                self.commands.needs_service =
                    matches!(issue.repair, Some(crate::cli::Repair::Service));
                let error = json!({"error":issue.text, "issue":issue});
                self.session.commands.catalog = None;
                return error;
            }
            None => {
                self.commands.loading = true;
                let _ = self.session.load_catalog();
                return json!({"loading":true});
            }
        };
        let groups: Vec<_> = catalog
            .groups
            .iter()
            .map(|group| {
                let commands: Vec<_> = group
                    .commands
                    .iter()
                    .map(|c| json!({"path":c.path,"display":c.display_path(),"name":c.name(w),"about":c.about(w)}))
                    .collect();
                let elsewhere = catalog
                    .elsewhere(group.key, &At::default())
                    .map(|c| w.elsewhere(&c.name, &c.detail));
                let name = if group.key == "image" {
                    w.t("sidebar.linux_images")
                } else {
                    w.of(group.name)
                };
                json!({"key":group.key,"name":name,"about":w.of(group.about),
                "count":w.count("manage.commands",group.commands.len() as u64),
                "root":group.path(),"list":group.list(),"commands":commands,"elsewhere":elsewhere})
            })
            .collect();
        json!({"groups":groups})
    }

    fn form(&self, input: &mut Fields) -> Result<Form, u16> {
        let command = self.known()?.command(&input.path).ok_or(400_u16)?;
        let mut form = Form::new(command);
        if input.resume
            && input.values.is_empty()
            && let Some(run) = self.commands.runs.get(&input.path)
        {
            input.values.clone_from(&run.values);
        }
        // Set the destination before fields that depend on it.
        for name in ["--api", "--host"] {
            if let Some(value) = input.values.get(name) {
                form.set(name, value);
            }
        }
        for (name, value) in &input.values {
            let field = form.field(name).ok_or(400_u16)?;
            if field.kind.flag() && !matches!(value.as_str(), "" | "true") {
                return Err(400);
            }
            form.set(name, value);
        }
        for list in &self.commands.lists {
            if list.fits(&form, list.kind) {
                form.set_choices(list.kind, list.choices.clone());
            }
        }
        form.hide_json();
        Ok(form)
    }

    fn read_form(&mut self, state: &Arc<Mutex<State>>, form: &Form) -> Result<(), u16> {
        let catalog = self.known()?;
        let command = catalog.command(&form.command.path).ok_or(400_u16)?;
        // Only these inputs affect a read. Keep all other edits in the tab.
        let mut target = Form::new(command);
        for name in ["--api", "--host"] {
            target.set(name, form.value(name));
        }
        let catalog = catalog.clone();
        self.commands.reading += 1;
        let id = self.commands.reading;
        let state = Arc::downgrade(state);
        let send = Arc::new(move |msg| {
            // A terminal can ring while its input request already holds the page lock.
            if !matches!(msg, Msg::Terminals)
                && let Some(state) = state.upgrade()
            {
                lock(&state).read_field(id, msg);
            }
        });
        let jobs = Jobs::Threads {
            send,
            refresh: std::sync::mpsc::channel().0,
        };
        let mut session = Session::new(self.host.clone(), jobs, self.session.words);
        session.commands.catalog = Some(Ok(catalog));
        session.open_form(target);
        session.commands.catalog = None;
        let readers = &mut self.commands.readers;
        readers.retain(|r| !r.fits(form));
        if readers.len() == 8 {
            readers.pop_front();
        }
        readers.push_back(Reader { id, session });
        Ok(())
    }

    fn read_field(&mut self, id: u64, msg: Msg) {
        let Some(reader) = self.commands.readers.iter_mut().find(|r| r.id == id) else {
            return;
        };
        if let Msg::Commands(reply) = &msg
            && let Reply::Choices(_, kind, result) = reply.as_ref()
            && let Some(form) = &reader.session.commands.form
        {
            let choices = match result {
                Ok((rows, _)) => Ok(rows.clone()),
                Err(error) => Err(error.clone()),
            };
            remember(&mut self.commands.lists, form, *kind, choices);
        }
        let _ = reader.session.apply(msg);
        self.lists_changed();
    }

    fn lists_changed(&mut self) {
        self.around += 1;
        self.view["around"] = self.around.into();
        self.version += 1;
    }

    fn around(&self, form: &Form) -> Around {
        let mut around = self
            .commands
            .readers
            .iter()
            .find(|reader| reader.fits(form))
            .map(|reader| reader.session.around().clone())
            .unwrap_or_default();
        around.words = Some(self.session.words);
        if form.at() != At::default() {
            return around;
        }
        let known = self.session.around();
        around.vms.clone_from(&known.vms);
        around.folders.clone_from(&known.folders);
        for (path, table) in &self.session.commands.tables {
            if let Ok(table) = table {
                around
                    .tables
                    .entry(path.clone())
                    .or_insert_with(|| table.clone());
            }
        }
        if self.session.snapshot().is_some() {
            around.tables.remove("vm list");
        }
        around
    }

    fn preview(&self, form: &mut Form, input: &Fields) -> Result<Value, u16> {
        let w = self.session.words;
        let around = self.around(form);
        if crate::service::is_resource(&input.path) {
            let count = self.session.running_count();
            let data = around.service.as_ref().and_then(|r| r.as_ref().ok());
            let mut apply = form.clone();
            apply.flag("--apply", true);
            return Ok(json!({
                "resource":data, "read":around.service.is_some(),
                "stops":(count>0).then(||w.count("sizes.stops",count)),
                "line":form.line().shown(),"restart":apply.line().shown(),
            }));
        }
        let touched = input.values.keys().cloned().collect();
        let waiting: Vec<_> = form
            .fields()
            .iter()
            .map(|f| {
                f.name != "--host"
                    && f.kind.list().is_some()
                    && !self
                        .commands
                        .lists
                        .iter()
                        .any(|list| list.fits(form, f.kind))
            })
            .collect();
        for (field, loading) in form.command.fields.iter_mut().zip(waiting) {
            field.loading = loading;
        }
        plans::fill(form, &touched, &around);
        let valid = form.check();
        let asked: Vec<_> = plans::asked(form)
            .into_iter()
            .map(|a| question(a, w, &around))
            .collect();
        let summary: Vec<_> = plans::summed(form)
            .into_iter()
            .map(|(f, value)| (plans::summary_label(f, w), value))
            .collect();
        let none = plans::none(form).map(|key| film::translated(w, &key));
        let path = &form.command.path;
        let target = self
            .known()?
            .elsewhere(path, &form.at())
            .map(|c| w.elsewhere(&c.name, &c.detail));
        let line = form.line();
        let same = self
            .session
            .commands
            .run(path)
            .filter(|r| r.line == line)
            .and_then(|_| self.commands.runs.get(path))
            .map(|r| r.id);
        let elapsed = self
            .session
            .commands
            .run(path)
            .filter(|r| r.running())
            .map(|r| r.started.elapsed().as_millis());
        let more = form.fields().len() - asked.len();
        let fields: Vec<_> = form.fields().iter().map(|f| field(f, w, path)).collect();
        Ok(json!({
            "line":line.shown(), "terminal":line.needs_terminal(), "match":same, "valid":valid, "elapsed":elapsed,
            "read":form.command.kind == Kind::Read, "error":form.command.error,
            "question":form.question(w), "warning":form.warning(w), "danger":form.command.deletes(), "confirm":form.command.confirm(w), "elsewhere":target,
            "asked":asked, "summary":summary, "none":none, "when":when(form),
            "resumed":input.resume.then_some(&input.values),
            "fields": fields,"first":form.first().len(),"more":w.more_options(more)
        }))
    }

    pub fn changed_run(&mut self, reply: &Reply) -> Option<String> {
        match reply {
            Reply::Catalog(..) => {
                self.commands.loading = false;
                self.commands.lists.clear();
                self.commands.readers.clear();
            }
            Reply::Output(path) | Reply::Ended(path, _) => {
                return Some(path.clone());
            }
            _ => {}
        }
        None
    }

    pub fn run_news(&mut self, path: &str) {
        if let Some(started) = self.commands.runs.get_mut(path)
            && let Some(run) = self.session.commands.run(path)
        {
            started.revision += 1;
            started.lines = run.output.text.lines().count();
            if !run.running()
                && run.line.kind != Kind::Read
                && matches!(path.split_whitespace().next(), Some("host" | "update"))
            {
                self.commands.loading = true;
            }
        }
        for CommandNews::Ended { path, text, .. } in self.session.commands.news() {
            if let Some(started) = self.commands.runs.get_mut(&path) {
                started.message = Some(text);
            }
        }
    }

    pub(super) fn forget_cancelled_runs(&mut self) {
        let commands = &self.session.commands;
        self.commands
            .runs
            .retain(|path, _| commands.run(path).is_some() || commands.waiting(path));
    }

    pub fn runs(&self) -> Value {
        let w = self.session.words;
        let mut runs = json!({});
        for (path, started) in &self.commands.runs {
            if self.session.commands.waiting(path) {
                runs[path] = json!({"id":started.id,"waiting":true,"running":false,"lines":0,"status":w.t("scene.all.waiting")});
                continue;
            }
            let Some(run) = self.session.commands.run(path) else {
                continue;
            };
            let terminal = run
                .terminal
                .and_then(|id| self.session.terminals.row(id))
                .map(|row| super::terminal::row(&row, w));
            let issue = self.session.command_issue(run);
            let status = issue
                .as_ref()
                .map_or_else(|| run.status(w), |i| i.text.clone());
            runs[path] = json!({"id":started.id,"revision":started.revision,"issue":issue,
                "lines":started.lines, "running":run.running(), "changed":run.changed(),
                "terminal":terminal, "failedStart":run.failed_to_start(),
                "status":status,"failed":run.end.as_ref().is_some_and(|end|!end.exit.success()),
                "message":started.message});
        }
        runs
    }

    fn read_run(&self, read: Read, stop: bool) -> Result<Value, u16> {
        let started = self.commands.runs.get(&read.path).ok_or(400_u16)?;
        let run = self.session.commands.run(&read.path).ok_or(400_u16)?;
        if read.id != started.id {
            return Err(409);
        }
        if stop {
            self.session.stop(&read.path);
            return Ok(Value::Null);
        }
        if run.terminal.is_some() {
            return Err(409);
        }
        let reset = read.revision.is_some()
            && read.revision != Some(started.revision)
            && (run.output.removed || read.offset != 0);
        let (from, offset) = if reset {
            (0, 0)
        } else {
            (read.from, read.offset)
        };
        part(
            &run.output.text,
            from,
            offset,
            started.revision,
            run.output.removed,
            reset,
        )
    }
}

// A single line can be larger than a response. Offsets always fall between UTF-8 characters.
pub(super) fn part(
    text: &str,
    from: usize,
    offset: usize,
    revision: u64,
    removed: bool,
    reset: bool,
) -> Result<Value, u16> {
    let mut rest = text;
    for _ in 0..from {
        rest = rest.split_once('\n').ok_or(400_u16)?.1;
    }
    if offset > rest.find('\n').unwrap_or(rest.len()) {
        return Err(400);
    }
    rest = rest.get(offset..).ok_or(400_u16)?;
    let mut bytes = 0;
    let mut end = 0;
    for c in rest.chars() {
        bytes += match c {
            '"' | '\\' | '\n' | '\t' | '\r' => 2,
            c if c < ' ' => 6,
            _ => c.len_utf8(),
        };
        if bytes > 256 * 1024 - 1024 {
            break;
        }
        end += c.len_utf8();
    }
    let chunk = &rest[..end];
    let next = from + chunk.matches('\n').count();
    let offset = chunk
        .rsplit_once('\n')
        .map_or(offset + end, |(_, tail)| tail.len());
    Ok(
        json!({"text":chunk,"from":next,"offset":offset,"more":end<rest.len(),
        "removed":removed,"revision":revision, "reset":reset}),
    )
}

#[cfg(test)]
#[test]
fn a_refused_command_has_no_new_run_or_reused_output() {
    let mut state = State::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        crate::settings::Store::sample(),
        Words::EN,
    );
    let _ = state.session.refresh();
    let _ = state.session.load_catalog();
    let path = "vm stop";
    let mut form = Form::new(
        state
            .session
            .commands
            .catalog()
            .unwrap()
            .command(path)
            .unwrap(),
    );
    form.set("<VM>", "1");
    let before = state.session.snapshot().unwrap().clone();
    let _ = state.session.run(form.line());
    let _ = state.session.apply(Msg::Snapshot(Ok(before)));
    state.session.foreign_write("1", None);
    let line = form.line();
    let input =
        parse(&serde_json::to_vec(&json!({"path":path,"confirm":line.shown()})).unwrap()).unwrap();
    let state = Mutex::new(state);
    let result = run(
        &state,
        lock(&state),
        form,
        input,
        Instant::now() + std::time::Duration::from_secs(5),
    );
    let mut state = lock(&state);
    assert_eq!(state.commands.next, 0);
    assert!(state.commands.runs.is_empty());
    assert!(state.session.commands.run(path).is_none());
    assert!(matches!(result, Err(Refusal::Busy(reason)) if reason == Words::EN.t("command.busy")));
    let news = state.session.run(line);
    assert!(
        matches!(news.as_slice(), [crate::session::News::Said(text, true)] if text == Words::EN.t("command.busy"))
    );
    assert!(state.session.stop_prompt().is_some());
}

#[cfg(test)]
#[test]
fn a_waiting_command_never_borrows_the_previous_output_and_cancel_clears_it() {
    let mut state = State::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        crate::settings::Store::sample(),
        Words::EN,
    );
    let _ = state.session.refresh();
    let _ = state.session.load_catalog();
    let path = "vm stop";
    let mut form = Form::new(
        state
            .session
            .commands
            .catalog()
            .unwrap()
            .command(path)
            .unwrap(),
    );
    form.set("<VM>", "1");
    let before = state.session.snapshot().unwrap().clone();
    let _ = state.session.run(form.line());
    let _ = state.session.apply(Msg::Snapshot(Ok(before)));
    state.commands.runs.insert(
        path.into(),
        Started {
            id: 2,
            revision: 0,
            values: Values::new(),
            lines: 0,
            message: None,
        },
    );
    state.session.foreign_write("1", Some(form.line()));
    let (number, ..) = state.session.stop_prompt().unwrap();
    assert_eq!(state.runs()[path]["waiting"], true);
    assert_eq!(state.runs()[path]["lines"], 0);
    assert!(state.session.commands.run(path).is_none());
    let _ = state.session.answer_stop(number, false);
    assert!(state.runs()[path].is_null());
    assert!(state.session.commands.can_run(path));
}

#[cfg(test)]
#[test]
fn a_delete_from_the_command_form_reaches_the_icon_and_every_open_tab() {
    use crate::identity::{Art, Target};
    use crate::nav::Section;
    let mut state = State::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        crate::settings::Store::sample(),
        Words::EN,
    );
    let _ = state.session.refresh();
    let _ = state.session.load_catalog();
    let target = Target::sandbox(state.session.vm("2").unwrap());
    state
        .hints
        .store_mut()
        .set_icon(&target, Some(Art::Line("bolt")))
        .unwrap();
    for tab in ["a", "b"] {
        state.tabs.open(tab.into()).show("2", Section::Images);
    }
    let path = "vm delete";
    let mut form = Form::new(
        state
            .session
            .commands
            .catalog()
            .unwrap()
            .command(path)
            .unwrap(),
    );
    form.set("<VM>", "2");
    let input =
        parse(&serde_json::to_vec(&json!({"path":path, "confirm":form.line().shown()})).unwrap())
            .unwrap();
    let state = Mutex::new(state);
    let result = run(
        &state,
        lock(&state),
        form,
        input,
        Instant::now() + std::time::Duration::from_secs(5),
    );
    assert!(result.is_ok());
    let mut state = lock(&state);
    assert!(state.hints.icons().chosen(&target.key).is_none());
    for tab in ["a", "b"] {
        assert_eq!(state.tabs.open(tab.into()).section("2"), Section::Overview);
    }
}
