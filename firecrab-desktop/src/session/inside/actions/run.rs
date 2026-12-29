use super::*;
use crate::guest::shell::upload;
use std::time::Instant;

pub(super) enum Output {
    Waiting(Box<Request>, Activity),
    Question {
        act: Act,
        changes: Box<Plan>,
        changed: bool,
    },
    Done(podbag::Done, Option<(String, Secret)>),
    Unconfirmed(podbag::Error, Option<(String, Secret)>),
    Window(apps::Window, bool),
    Address {
        port: u16,
        ipv6: bool,
        local: u16,
        forward: Option<Arc<Tunnel>>,
        browser: bool,
    },
    Terminal(Command),
    Processes(Vec<String>),
    Found(Vec<apps::Found>),
}

fn preview(
    apps: &dyn Applications,
    act: &App,
    words: Words,
    start: Instant,
) -> Result<apps::Plan, Problem> {
    if let App::Close(id) | App::Launcher { id, .. } = act {
        if !apps
            .installed(words.lang.tag())?
            .iter()
            .any(|a| a.id == *id)
        {
            return Err(Problem::Missing);
        }
        return Ok(apps::Plan {
            act: act.clone(),
            changes: apps::Changes::default(),
            free: None,
        });
    }
    apps.plan(act, start)
}

fn change(
    apps: &mut dyn Applications,
    link: &Connection,
    act: &App,
    approved: Option<&apps::Plan>,
    words: Words,
    stop: &Stop,
    tracker: Option<&Tracker>,
) -> Result<Option<apps::Window>, Problem> {
    if stop.asked() {
        return Err(Lack::Stopped.into());
    }
    if matches!(act, App::Close(_) | App::Launcher { .. }) {
        return apps.direct(link, act, words);
    }
    let Some(job) = apps.apply(approved.ok_or(Problem::Invalid)?, seconds())? else {
        return Ok(None);
    };
    apps.follow(&job, stop, tracker.ok_or(Problem::Invalid)?)?;
    match apps.status(&job)? {
        apps::Status::Finished => Ok(None),
        apps::Status::Running => Err(Problem::Busy),
        apps::Status::Interrupted => Err(Problem::RepairNeeded),
        apps::Status::Changed => Err(Problem::Changed(Box::new(apps.plan(act, Instant::now())?))),
        apps::Status::Failed(lines) => Err(Problem::Program(lines)),
    }
}

fn program(
    link: Arc<Connection>,
    act: App,
    request: &Request,
    words: Words,
    stop: &Stop,
    tell: impl FnMut(Step) + Send + 'static,
) -> Result<Output, Problem> {
    let real_act = act.clone();
    if request.preview {
        // The per-sandbox worker may still be answering a dismissed preview.
        let start = Instant::now();
        let stop = stop.clone();
        let plan = link.programs(words, false, move |apps| {
            if stop.asked() {
                return Err(Lack::Stopped.into());
            }
            preview(apps, &real_act, words, start)
        })?;
        return Ok(Output::Question {
            act: act.into(),
            changes: Box::new(Plan::Apps(plan)),
            changed: request.approved.is_some(),
        });
    }
    let tracker = request.tracker.clone();
    let plan = match request.approved.clone() {
        Some(Plan::Apps(plan)) => Some(plan),
        None if matches!(act, App::Launcher { put: true, .. }) => None,
        _ => return Err(Problem::Invalid),
    };
    let real = link.clone();
    let stop = stop.clone();
    let create_menu = matches!(act, App::Launcher { put: true, .. });
    let result = link.programs(words, create_menu, move |apps| {
        let apply = || {
            change(
                apps,
                &real,
                &real_act,
                plan.as_ref(),
                words,
                &stop,
                tracker.as_deref(),
            )
        };
        upload::watch(tell, apply)
    });
    match result {
        Ok(Some(window)) => Ok(Output::Window(window, false)),
        Ok(None) => Ok(Output::Done(podbag::Done::default(), None)),
        Err(Problem::Changed(plan)) => Ok(Output::Question {
            act: act.into(),
            changes: Box::new(Plan::Apps(*plan)),
            changed: true,
        }),
        Err(error) => Err(error),
    }
}

fn retry<T>(
    stop: &Stop,
    mut call: impl FnMut() -> Result<T, podbag::Error>,
) -> Result<T, podbag::Error> {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let pause = Duration::from_millis(300);
    loop {
        if stop.asked() {
            return Err(Lack::Stopped.into());
        }
        match call() {
            Err(podbag::Error::Lack(Lack::Busy))
                if start.elapsed() + pause <= Duration::from_secs(10) =>
            {
                std::thread::sleep(pause)
            }
            answer => return answer,
        }
    }
}

fn container(
    link: &Connection,
    mut act: Pod,
    approved: Option<Plan>,
    ask: bool,
    stop: &Stop,
    tell: &mut dyn FnMut(Step),
    secret: Option<usize>,
) -> Result<Output, podbag::Error> {
    let guest = if matches!(
        act,
        Pod::Prepare | Pod::Pull(_) | Pod::Update | Pod::Create(_) | Pod::Up(_)
    ) {
        &link.long
    } else {
        &link.short
    }
    .as_deref()
    .map_err(Clone::clone)?;
    let vm = &link.vm;
    let confirmed = match approved {
        Some(Plan::Podbag(plan)) => plan,
        Some(_) => return Err(podbag::Error::Invalid),
        None => retry(stop, || guest.plan(vm, &act))?,
    };
    if ask {
        return Ok(Output::Question {
            act: act.into(),
            changes: Box::new(Plan::Podbag(confirmed)),
            changed: false,
        });
    }
    if stop.asked() {
        return Err(Lack::Stopped.into());
    }
    let result = retry(stop, || guest.apply(vm, &act, &confirmed, stop, tell));
    let secret = match &mut act {
        Pod::Create(new) => secret.map(|i| {
            let (name, value) = new.environment.swap_remove(i);
            (name, Secret(value))
        }),
        _ => None,
    };
    match result {
        Ok(done) => Ok(Output::Done(done, secret)),
        Err(podbag::Error::Changed(plan)) => {
            let act = match act {
                Pod::Create(new) => Act::Create(super::super::draft::Creation {
                    new,
                    secret,
                    pull: false,
                }),
                other => other.into(),
            };
            Ok(Output::Question {
                act,
                changes: Box::new(Plan::Podbag(*plan)),
                changed: true,
            })
        }
        Err(error @ (podbag::Error::Incomplete | podbag::Error::Lack(Lack::Timeout)))
            if secret.is_some() =>
        {
            Ok(Output::Unconfirmed(error, secret))
        }
        Err(error) => Err(error),
    }
}

impl Request {
    pub(super) fn run(
        self,
        link: Arc<Connection>,
        words: Words,
        stop: &Stop,
        existing: Option<Arc<Tunnel>>,
        activity: Option<Activity>,
        mut tell: impl FnMut(Step) + Clone + Send + 'static,
    ) -> Result<Output, Failure> {
        if stop.asked() {
            return Err(Lack::Stopped.into());
        }
        let vm = &link.vm;
        let pod = |e| Failure::podbag(e, words);
        let app = |e| Failure::apps(e, words);
        if let Some(wait) = activity
            && wait.running(&link, words).map_err(app)?
        {
            return Ok(Output::Waiting(Box::new(self), wait));
        }
        let registered = matches!(self.act, Act::Registered(_));
        match self.act {
            Act::Podbag(act) => container(
                &link,
                act,
                self.approved,
                self.preview,
                stop,
                &mut tell,
                None,
            )
            .map_err(pod),
            Act::Create(mut c) => {
                if c.pull {
                    let guest = link.long.as_deref().map_err(Clone::clone)?;
                    guest.requirements(vm)?;
                    let pull = Pod::Pull(c.new.image.clone());
                    let plan = retry(stop, || guest.plan(vm, &pull)).map_err(pod)?;
                    if stop.asked() {
                        return Err(Lack::Stopped.into());
                    }
                    tell(Step::Downloading { part: 0, of: None });
                    retry(stop, || guest.apply(vm, &pull, &plan, stop, &mut tell)).map_err(pod)?;
                }
                let secret = c.secret.map(|(name, mut value)| {
                    let index = c.new.environment.len();
                    c.new.environment.push((name, std::mem::take(&mut value.0)));
                    index
                });
                container(
                    &link,
                    Pod::Create(c.new),
                    self.approved,
                    false,
                    stop,
                    &mut tell,
                    secret,
                )
                .map_err(pod)
            }
            Act::Address {
                port,
                browser,
                name,
            } => {
                if port == 0 {
                    return Err(Lack::Invalid.into());
                }
                let ipv6 = name == "::1";
                let (local, forward) = if let Some(local) = existing.and_then(|f| f.port()) {
                    (local, None)
                } else {
                    let tunnel = match link.local_access()? {
                        Some(access) => Tunnel::Local(access.access.loopback(vm, port, ipv6)?),
                        None => Tunnel::Sample(port),
                    };
                    (tunnel.port().ok_or(Lack::Invalid)?, Some(Arc::new(tunnel)))
                };
                Ok(Output::Address {
                    port,
                    ipv6,
                    local,
                    forward,
                    browser,
                })
            }
            Act::Terminal(name) => link
                .reader()?
                .terminal(vm, &name)
                .map(Output::Terminal)
                .map_err(pod),
            Act::Processes(name) => link
                .reader()?
                .processes(vm, &name)
                .map(Output::Processes)
                .map_err(pod),
            Act::Find(ref query) => {
                if apps::search::term(query).is_none() {
                    return Ok(Output::Found(vec![]));
                }
                let query = query.clone();
                match link.programs(words, false, move |apps| apps.find(&query)) {
                    Ok(rows) => Ok(Output::Found(rows)),
                    Err(error) => Ok(Output::Waiting(
                        Box::new(self),
                        Activity::from_problem(error).map_err(app)?,
                    )),
                }
            }
            Act::Registered(id) | Act::Apps(App::Launch(id)) => {
                let connection = link.clone();
                let stop = stop.clone();
                match link
                    .programs(words, false, move |apps| {
                        if stop.asked() {
                            return Err(Lack::Stopped.into());
                        }
                        let mut step = tell.clone();
                        let window = upload::watch(tell, || {
                            apps.launch(&connection, &id, words, registered, &mut || {
                                step(Step::Account)
                            })
                        })?;
                        step(Step::Starting);
                        Ok(window)
                    })
                    .map_err(app)?
                {
                    Some(window) => Ok(Output::Window(window, registered)),
                    None => Ok(Output::Done(podbag::Done::default(), None)),
                }
            }
            Act::Apps(ref act) => match program(link, act.clone(), &self, words, stop, tell) {
                Ok(result) => Ok(result),
                Err(error) => {
                    let wait = Activity::from_problem(error).map_err(app)?;
                    let mut request = self;
                    if request.approved.is_some() {
                        request.preview = true;
                    }
                    Ok(Output::Waiting(Box::new(request), wait))
                }
            },
        }
    }
}
