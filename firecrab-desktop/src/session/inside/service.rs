use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::time::{Duration, SystemTime};

use crate::guest::access::Access;
use crate::guest::apps::launchers::{Launchers, Menu};
use crate::guest::apps::{self, Problem};
use crate::guest::podbag::{self, Podbag};
use crate::guest::{Lack, Place};
use crate::nav::Shelf;
use crate::words::Words;

use super::{Applications, Programs};

pub(super) fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) struct Local {
    pub access: Arc<Access>,
    pub display: apps::Display,
    cache: PathBuf,
}

impl Local {
    fn new(root: &std::path::Path, url: &str) -> Result<Self, Lack> {
        Ok(Self {
            access: Arc::new(Access::at(root.join("ssh"), url)?),
            display: apps::Display::new(root.join("display")).map_err(|_| Lack::Invalid)?,
            cache: root.join("downloads"),
        })
    }
}

type Sample = Arc<Mutex<apps::mock::Mock>>;

enum Source {
    Local {
        root: PathBuf,
        current: Mutex<Result<Arc<Local>, Lack>>,
    },
    Sample {
        podbag: Arc<podbag::Mock>,
        apps: Mutex<HashMap<String, Sample>>,
    },
}

/// Faces of the same host use the same access, sample and action locks.
pub struct Guests {
    source: Source,
    busy: Mutex<HashSet<(String, String)>>,
    boots: Mutex<HashMap<String, Weak<Connection>>>,
    /// The window and the browser of one app show the same terminals.
    pub(crate) terminals: crate::terminals::Hub,
    pub(crate) work: crate::session::work::Process,
}

impl Guests {
    pub fn local() -> Arc<Self> {
        let root = crate::settings::folder()
            .map(|p| p.join("firecrab-desktop"))
            .unwrap_or_default();
        let url = std::env::var("FIRECRAB_API").unwrap_or_else(|_| "http://127.0.0.1:5523".into());
        Self::at(root, &url)
    }

    pub(crate) fn at(root: PathBuf, url: &str) -> Arc<Self> {
        let current = Mutex::new(Local::new(&root, url).map(Arc::new));
        Arc::new(Self {
            source: Source::Local { root, current },
            busy: Mutex::default(),
            boots: Mutex::default(),
            terminals: Default::default(),
            work: Default::default(),
        })
    }

    pub fn sample() -> Arc<Self> {
        Arc::new(Self {
            source: Source::Sample {
                podbag: Arc::new(podbag::Mock::sample()),
                apps: Mutex::default(),
            },
            busy: Mutex::default(),
            boots: Mutex::default(),
            terminals: Default::default(),
            work: Default::default(),
        })
    }

    pub(crate) fn removed(&self, vm: &crate::host::Vm) {
        match &self.source {
            Source::Local { .. } if self.access().is_some() => {
                match launchers(false).and_then(|store| store.remove_sandbox(&vm.into())) {
                    Ok(()) | Err(Problem::Missing) => {}
                    Err(error) => eprintln!(
                        "firecrab-desktop: launcher cleanup: {}",
                        super::Failure::apps(error, Words::EN).message(Words::EN)
                    ),
                }
            }
            Source::Sample { apps, .. } => {
                if let Ok(mut apps) = apps.lock() {
                    apps.remove(&vm.id);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn repair_launchers(&self, vms: &[crate::host::Vm]) {
        if !matches!(self.local_access(), Ok(Some(_))) {
            return;
        }
        let places: Vec<Place> = vms.iter().map(Place::from).collect();
        match launchers(false).and_then(|store| store.repair(&places)) {
            Ok(()) | Err(Problem::Missing) => {}
            Err(error) => eprintln!(
                "firecrab-desktop: {}",
                super::Failure::apps(error, Words::EN).message(Words::EN)
            ),
        }
    }

    pub(crate) fn registered(
        self: &Arc<Self>,
        name: &str,
        candidates: &[Place],
        id: &str,
        words: Words,
    ) -> Result<String, String> {
        // Check the local allow-list before starting a stopped sandbox.
        let check = || match &self.source {
            Source::Local { .. } => {
                self.local_access()?;
                launchers(false)?
                    .open_from(name, candidates, id)?
                    .vm_id
                    .ok_or(Problem::Missing)
            }
            Source::Sample { .. } => {
                let mut matching = candidates
                    .iter()
                    .filter(|vm| vm.name == name || vm.id == name);
                let Some(vm) = matching.next() else {
                    return Err(Problem::Missing);
                };
                if matching.next().is_some() {
                    return Err(Problem::Missing);
                };
                let id = id.to_owned();
                self.connect(vm.clone(), false)
                    .programs(words, false, move |apps| {
                        if apps
                            .installed(words.lang.tag())?
                            .iter()
                            .any(|a| a.id == id && a.in_launcher)
                        {
                            Ok(())
                        } else {
                            Err(Problem::Missing)
                        }
                    })?;
                Ok(vm.id.clone())
            }
        };
        check().map_err(|error| super::Failure::apps(error, words).message(words))
    }

    pub fn sample_podbag(&self) -> Option<&podbag::Mock> {
        match &self.source {
            Source::Sample { podbag, .. } => Some(podbag),
            _ => None,
        }
    }

    pub(super) fn claim(self: &Arc<Self>, id: &str, name: &str) -> Result<Claim, Lack> {
        let key = (id.to_owned(), name.to_owned());
        if !self
            .busy
            .lock()
            .map_err(|_| Lack::Busy)?
            .insert(key.clone())
        {
            return Err(Lack::Busy);
        }
        Ok(Claim {
            guests: self.clone(),
            key,
        })
    }

    pub fn access(&self) -> Option<Arc<Access>> {
        self.local_access()
            .ok()
            .flatten()
            .map(|local| local.access.clone())
    }
    pub(crate) fn destination(&self, api: Option<&str>, hosts: Option<&crate::commands::Table>) {
        let Source::Local { root, current } = &self.source else {
            return;
        };
        let url = api
            .filter(|s| !s.trim().is_empty())
            .or_else(|| hosts.map(crate::commands::Table::current_url))
            .unwrap_or_default();
        let Ok(mut state) = current.lock() else {
            return;
        };
        if let Ok(old) = &*state {
            if old.access.serves(url) {
                return;
            }
            old.access.retire();
        }
        *state = Local::new(root, url).map(Arc::new);
    }
    fn local_access(&self) -> Result<Option<Arc<Local>>, Lack> {
        match &self.source {
            Source::Local { current, .. } => {
                current.lock().map_err(|_| Lack::Busy)?.clone().map(Some)
            }
            Source::Sample { .. } => Ok(None),
        }
    }
    pub(crate) fn elsewhere(&self) -> bool {
        matches!(self.local_access(), Err(Lack::Elsewhere))
    }

    fn podbag(&self, local: &Result<Option<Arc<Local>>, Lack>) -> Result<Arc<dyn Podbag>, Lack> {
        match &self.source {
            Source::Sample { podbag, .. } => Ok(podbag.clone()),
            Source::Local { .. } => {
                let local = local
                    .as_ref()
                    .map_err(Clone::clone)?
                    .as_ref()
                    .ok_or(Lack::Elsewhere)?;
                Ok(Arc::new(podbag::Guest::new(
                    local.access.clone(),
                    &local.cache,
                )))
            }
        }
    }

    pub(super) fn connect(self: &Arc<Self>, vm: Place, boot: bool) -> Arc<Connection> {
        let mut boots = self.boots.lock().unwrap_or_else(|e| e.into_inner());
        boots.retain(|_, link| link.strong_count() > 0);
        if let Some(link) = boots.get(&vm.id).and_then(Weak::upgrade)
            && link.vm == vm
            && link.current()
        {
            return link;
        }
        let local = self.local_access();
        if boot && let Ok(Some(local)) = &local {
            local.access.started(&vm, Duration::ZERO);
        }
        let link = Arc::new(Connection {
            guests: self.clone(),
            vm,
            reader: self.podbag(&local),
            short: self.podbag(&local),
            long: self.podbag(&local),
            local,
            requests: OnceLock::new(),
        });
        boots.insert(link.vm.id.clone(), Arc::downgrade(&link));
        link
    }
}

pub(super) struct Claim {
    guests: Arc<Guests>,
    key: (String, String),
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.guests.busy.lock() {
            busy.remove(&self.key);
        }
    }
}

// Apps borrows its Shell. Keep both on the worker for this boot.
type Reply = Box<dyn FnOnce(Result<&mut dyn Applications, Problem>) + Send>;

struct Request {
    create_menu: bool,
    reply: Reply,
}

pub(super) struct Connection {
    local: Result<Option<Arc<Local>>, Lack>,
    pub guests: Arc<Guests>,
    pub vm: Place,
    pub(super) reader: Result<Arc<dyn Podbag>, Lack>,
    pub(super) short: Result<Arc<dyn Podbag>, Lack>,
    pub(super) long: Result<Arc<dyn Podbag>, Lack>,
    requests: OnceLock<mpsc::Sender<Request>>,
}

fn desktop(mut exe: PathBuf) -> PathBuf {
    if exe.file_stem().is_some_and(|name| name == "firecrab-ui") {
        exe.set_file_name(format!("firecrab-desktop{}", std::env::consts::EXE_SUFFIX));
    }
    exe
}

#[test]
fn launchers_created_from_the_terminal_and_browser_open_the_window() {
    let bin = |name| PathBuf::from("bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(desktop(bin("firecrab-ui")), bin("firecrab-desktop"));
    assert_eq!(desktop(bin("firecrab-desktop")), bin("firecrab-desktop"));
}

fn launchers(create: bool) -> Result<Launchers, Problem> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let root = match Menu::native() {
        Menu::Linux => std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".local/share")))
            .map(|p| p.join("applications")),
        Menu::Mac => home().map(|h| h.join("Applications")),
        Menu::Windows => crate::settings::folder()
            .map(|h| h.join("Microsoft/Windows/Start Menu/Programs/Firecrab")),
    };
    let root = root.ok_or(Problem::Invalid)?;
    if !create && !root.is_dir() {
        return Err(Problem::Missing);
    }
    let exe = desktop(std::env::current_exe().map_err(Lack::from)?);
    if !exe.is_file() {
        return Err(Problem::Missing);
    }
    Launchers::new(root, exe, Menu::native())
}

impl Connection {
    pub(super) fn current(&self) -> bool {
        match (&self.local, self.guests.local_access()) {
            (Ok(Some(a)), Ok(Some(b))) => Arc::ptr_eq(a, &b),
            (Ok(None), Ok(None)) => true,
            (Err(a), Err(b)) => *a == b,
            _ => false,
        }
    }
    pub(super) fn local_access(&self) -> Result<Option<&Local>, Lack> {
        if !self.current() {
            return Err(Lack::Elsewhere);
        }
        self.local
            .as_ref()
            .map(|item| item.as_deref())
            .map_err(Clone::clone)
    }
    pub fn reader(&self) -> Result<&dyn Podbag, Lack> {
        self.reader.as_deref().map_err(Clone::clone)
    }

    fn worker(&self, access: Arc<Access>) -> mpsc::Sender<Request> {
        let (tx, rx) = mpsc::channel::<Request>();
        let vm = self.vm.clone();
        std::thread::spawn(move || {
            let mut current = None;
            let mut menu = false;
            for request in rx {
                if super::try_job(|| {
                    if current.is_none() {
                        match apps::Apps::connect(&access, vm.clone()) {
                            Ok(apps) => current = Some(apps),
                            Err(problem) => {
                                (request.reply)(Err(problem));
                                return;
                            }
                        }
                    }
                    if !menu && let Ok(store) = launchers(request.create_menu) {
                        current = current.take().map(|apps| apps.with_launchers(store));
                        menu = true;
                    }
                    (request.reply)(
                        current
                            .as_mut()
                            .map(|app| app as &mut dyn Applications)
                            .ok_or(Problem::Missing),
                    );
                })
                .is_err()
                {
                    current = None;
                    menu = false;
                }
            }
        });
        tx
    }

    pub fn programs<T: Send + 'static>(
        &self,
        words: Words,
        create_menu: bool,
        run: impl FnOnce(&mut dyn Applications) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        match &self.guests.source {
            Source::Sample { apps, .. } => {
                let mut all = apps.lock().map_err(|_| Problem::Busy)?;
                let vm = all
                    .entry(self.vm.id.clone())
                    .or_insert_with(|| {
                        let mut mock =
                            apps::mock::Mock::sample(&self.vm.name, words == Words::KO, seconds());
                        mock.on = true;
                        Arc::new(Mutex::new(mock))
                    })
                    .clone();
                drop(all);
                let mut mock = vm.lock().map_err(|_| Problem::Busy)?;
                run(&mut *mock)
            }
            Source::Local { .. } => {
                let local = self.local_access()?.ok_or(Problem::Invalid)?;
                let worker = self
                    .requests
                    .get_or_init(|| self.worker(local.access.clone()));
                let (tx, rx) = mpsc::channel();
                worker
                    .send(Request {
                        create_menu,
                        reply: Box::new(move |apps| {
                            let _ = tx.send(apps.and_then(run));
                        }),
                    })
                    .map_err(|_| Problem::NoAnswer)?;
                rx.recv().map_err(|_| Problem::NoAnswer)?
            }
        }
    }

    pub fn installed(&self, words: Words, which: Shelf, force: bool) -> Result<Programs, Problem> {
        self.programs(words, false, move |apps| {
            let shelf = (which == Shelf::Add).then(|| apps.shelf()).transpose()?;
            let updates = (which == Shelf::Updates)
                .then(|| apps.updates(seconds(), force))
                .transpose()?;
            let rows = apps.installed(words.lang.tag())?;
            let icons = rows
                .iter()
                .filter_map(|a| a.icon.as_ref())
                .filter_map(|hash| Some((hash.clone(), apps.icon(hash)?)))
                .collect();
            Ok(Programs {
                family: apps.family(),
                rows,
                icons,
                updates,
                shelf,
            })
        })
    }
}

#[cfg(test)]
impl Connection {
    pub(super) fn stand_in(&self, guest: Arc<dyn Podbag>) -> Arc<Self> {
        Arc::new(Self {
            guests: self.guests.clone(),
            local: self.local.clone(),
            vm: self.vm.clone(),
            reader: Ok(guest.clone()),
            short: Ok(guest.clone()),
            long: Ok(guest),
            requests: OnceLock::new(),
        })
    }
}

#[cfg(test)]
mod routing;
