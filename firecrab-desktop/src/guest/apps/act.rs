use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};

use super::super::shell::{End, Limit, Line, Stop, nonce};
use super::desktop::{LEDGER, Ledger};
use super::lists::activity;
use super::query::{last_lines, query};
use super::{Act, Apps, Changes, Family, Plan, Problem, check, prepare, valid_id};

const INIT: &str = include_str!("init.sh");
const FREE: &str = "df -Pk / | awk 'END {print $4}'";
const AUDIT: &str = "dpkg --audit";
const BASELINE: &str = apt_read!("apt-get -s -y -o Debug::NoLocking=1", "autoremove");
const EXACT: &str = apt_read!(
    "apt-get -s -y -o Debug::NoLocking=1",
    r#"-o APT::Get::AutomaticRemove=false remove "$@""#
);
const EMPTY: &str = ":";

struct Preview {
    plan: Plan,
    names: Vec<String>,
    dry: String,
}

impl Family {
    fn commands(self, act: &Act) -> Result<(&'static str, &'static str), Problem> {
        use Act::*;
        use Family::*;
        let operation = match act {
            Install(_) | PrepareWindows => "install",
            Shelf { .. } => "shelf",
            Remove(_) => "remove",
            Update(_) => "update",
            Repair if self == Apt => {
                return Ok((EMPTY, "dpkg --force-confdef --force-confold --configure -a"));
            }
            Repair if self == Pacman => return Ok((EMPTY, EMPTY)),
            _ => return Err(Problem::Invalid),
        };
        Ok(match (self, operation) {
            (Apt, "remove") => (
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    r#"-o 'APT::NeverAutoRemove::=^(@keep@)$' remove --autoremove "$@""#
                ),
                r#"apt_run -o APT::Get::AutomaticRemove=false remove "$@""#,
            ),
            (Apt, "update") if matches!(act, Update(None)) => (
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    "--no-remove -o APT::Get::Always-Include-Phased-Updates=true dist-upgrade"
                ),
                "apt_run --no-remove -o APT::Get::Always-Include-Phased-Updates=true dist-upgrade",
            ),
            (Apt, "update") => (
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    r#"--no-remove install --only-upgrade "$@""#
                ),
                r#"apt_run --no-remove install --only-upgrade "$@""#,
            ),
            (Apt, "shelf") => (
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    r#"--no-remove --no-install-recommends install "$@" $(firecrab_apt_session "$@")"#
                ),
                r#"apt_run --no-remove --no-install-recommends install "$@" $(firecrab_apt_session "$@")"#,
            ),
            (Apt, _) => (
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    r#"--no-remove install "$@" $(firecrab_apt_session "$@")"#
                ),
                r#"apt_run --no-remove install "$@" $(firecrab_apt_session "$@")"#,
            ),
            (Dnf4, "remove") => (
                r#"dnf -C --setopt=exit_on_lock=True --assumeno remove "$@""#,
                r#"dnf -y --setopt=exit_on_lock=True remove "$@""#,
            ),
            (Dnf4, "update") => (
                r#"dnf -C --setopt=exit_on_lock=True --assumeno upgrade "$@""#,
                r#"dnf -y --setopt=exit_on_lock=True upgrade "$@""#,
            ),
            (Dnf4, "shelf") => (
                r#"dnf -C --setopt=exit_on_lock=True --setopt=install_weak_deps=False --assumeno install "$@""#,
                r#"dnf -y --setopt=exit_on_lock=True --setopt=install_weak_deps=False install "$@""#,
            ),
            (Dnf4, _) => (
                r#"dnf -C --setopt=exit_on_lock=True --assumeno install "$@""#,
                r#"dnf -y --setopt=exit_on_lock=True install "$@""#,
            ),
            (Dnf5, "remove") => (
                r#"dnf5 --cacheonly --assumeno remove "$@""#,
                r#"dnf5 -y remove "$@""#,
            ),
            (Dnf5, "update") => (
                r#"dnf5 --cacheonly --assumeno upgrade "$@""#,
                r#"dnf5 -y upgrade "$@""#,
            ),
            (Dnf5, "shelf") => (
                r#"dnf5 --cacheonly --setopt=install_weak_deps=False --assumeno install "$@""#,
                r#"dnf5 -y --setopt=install_weak_deps=False install "$@""#,
            ),
            (Dnf5, _) => (
                r#"dnf5 --cacheonly --assumeno install "$@""#,
                r#"dnf5 -y install "$@""#,
            ),
            // ready() owns index refresh. Allow uncached packages in the solver
            // and keep the existing indexes for the simulation (age in minutes).
            (Apk2 | Apk3, "remove") => (r#"apk --no-network -s -v del "$@""#, r#"apk del "$@""#),
            (Apk2, "update") if matches!(act, Update(Some(_))) => (
                r#"apk --cache-max-age 525600 -s -vv upgrade --no-self-upgrade "$@""#,
                r#"apk upgrade --no-self-upgrade "$@""#,
            ),
            (Apk3, "update") if matches!(act, Update(Some(_))) => (
                r#"apk --cache-max-age 525600 -s -vv upgrade --preupgrade=no "$@""#,
                r#"apk upgrade --preupgrade=no "$@""#,
            ),
            (Apk2, "update") => (
                r#"apk --cache-max-age 525600 -s -vv upgrade --self-upgrade-only && printf '\n---\n' && apk --cache-max-age 525600 -s -vv upgrade --no-self-upgrade"#,
                "apk upgrade",
            ),
            (Apk3, "update") => (
                r#"apk --cache-max-age 525600 -s -vv upgrade --preupgrade-only && printf '\n---\n' && apk --cache-max-age 525600 -s -vv upgrade --preupgrade=no"#,
                "apk upgrade",
            ),
            (Apk2 | Apk3, _) => (
                r#"apk --cache-max-age 525600 -s -vv add "$@""#,
                r#"apk add "$@""#,
            ),
            (Zypper, "remove") => (
                r#"zypper -n --no-refresh -x rm -u -D "$@""#,
                r#"zypper -n rm -u "$@""#,
            ),
            (Zypper, "update") => (
                r#"zypper -n --no-refresh -x up -D "$@""#,
                r#"zypper -n up "$@""#,
            ),
            (Zypper, "shelf") => (
                r#"zypper -n --no-refresh -x in --no-recommends -D "$@""#,
                r#"zypper -n in --no-recommends "$@""#,
            ),
            (Zypper, _) => (
                r#"zypper -n --no-refresh -x in -D "$@""#,
                r#"zypper -n in "$@""#,
            ),
            (Pacman, "remove") => (
                r#"pacman -Rs -p --noconfirm --print-format '%n	%v	%s' "$@""#,
                r#"pacman -Rs --noconfirm "$@""#,
            ),
            (Pacman, _) => (
                r#"pacman -Su --needed --noconfirm -p --dbpath /var/lib/firecrab/pacman/preview --print-format '%n	%v	%s	%R	%H' "$@" && printf '\n' && pacman -Qq"#,
                r#"pacman -Syu --needed --noconfirm "$@""#,
            ),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Job(pub(super) String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Running,
    Finished,
    Interrupted,
    Changed,
    Failed(Vec<String>),
}

#[derive(Default)]
pub(super) struct Orders {
    active: Mutex<Option<Order>>,
    changed: Condvar,
}

enum Order {
    Preview,
    Submit,
}

struct Guard<'a>(&'a Orders);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        *self.0.active.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.0.changed.notify_one();
    }
}

impl Orders {
    // Only one solver runs at a time. Never queue an approval behind another change.
    fn enter(&self, order: Order, start: Instant) -> Result<Guard<'_>, Problem> {
        let mut active = self.active.lock().map_err(|_| Problem::Busy)?;
        if matches!(order, Order::Preview) {
            let remaining = Limit::PACKAGES.time.saturating_sub(start.elapsed());
            let (current, timeout) = self
                .changed
                .wait_timeout_while(active, remaining, |current| {
                    matches!(current, Some(Order::Preview))
                })
                .map_err(|_| Problem::Busy)?;
            if timeout.timed_out() {
                return Err(Problem::NoAnswer);
            }
            active = current;
        }
        if active.is_some() {
            return Err(Problem::Busy);
        }
        *active = Some(order);
        Ok(Guard(self))
    }
}

impl Apps<'_> {
    pub fn plan(&self, act: &Act) -> Result<Plan, Problem> {
        let plan = self.review(act)?;
        if plan.short() > 0 {
            return Err(Problem::NoSpace);
        }
        Ok(plan)
    }

    pub fn review(&self, act: &Act) -> Result<Plan, Problem> {
        self.review_since(act, Instant::now())
    }

    pub(crate) fn review_since(&self, act: &Act, start: Instant) -> Result<Plan, Problem> {
        let _guard = self.orders.enter(Order::Preview, start)?;
        Ok(self.preview(act, start)?.plan)
    }

    fn preview(&self, act: &Act, start: Instant) -> Result<Preview, Problem> {
        let family = self.family;
        check(family, act)?;
        let (command, _) = family.commands(act)?;
        let names = act.names(family)?;
        let remove = matches!(act, Act::Remove(_));
        let apt = family == Family::Apt;
        let lists = !matches!(act, Act::Repair)
            && (!remove || matches!(family, Family::Dnf4 | Family::Dnf5 | Family::Zypper));
        self.ready(start, lists, false)?;
        let audit = if apt && !matches!(act, Act::Repair) {
            AUDIT
        } else {
            EMPTY
        };
        let baseline = if apt && remove { BASELINE } else { EMPTY };
        let (owners, details) = family.inventory();
        let dry = if apt && remove {
            // Keep protected roots in the solver so it keeps their dependencies too.
            command.replace("@keep@", &prepare(family).replace(' ', "|"))
        } else if apt
            && matches!(
                act,
                Act::Install(_) | Act::Shelf { .. } | Act::PrepareWindows
            )
        {
            format!("{INIT}\n{command}")
        } else if matches!(family, Family::Dnf4 | Family::Dnf5) {
            format!(r#"{command} || [ "$?" = 1 ]"#)
        } else {
            command.into()
        };
        let mut parts = vec![
            ("audit", audit),
            ("ledger", LEDGER),
            ("free", FREE),
            ("baseline", baseline),
            ("required", if apt && remove { EXACT } else { EMPTY }),
            ("dry", dry.as_str()),
        ];
        if remove || apt {
            parts.push(("owners", owners));
            parts.push(("details", details));
        }
        let args: Vec<_> = names.iter().map(String::as_str).collect();
        let result = self.ask_until(&parts, &args, start)?;
        if !result.get("audit")?.trim().is_empty() {
            return Err(Problem::RepairNeeded);
        }
        let free = result
            .get("free")?
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(1024));
        let ledger = result.get("ledger").ok().and_then(Ledger::read);
        let dry = result.get("dry")?;
        if matches!(family, Family::Dnf4 | Family::Dnf5) && !dry.contains("Transaction Summary") {
            return Err(Problem::Program(last_lines(dry)));
        }
        let mut changes = if let Act::Remove(name) = act {
            let mut change = family.removals(
                dry,
                result.get("baseline")?,
                if apt {
                    Some(result.get("required")?)
                } else {
                    None
                },
            )?;
            if !change.goes.iter().any(|p| p.name == *name) {
                return Err(Problem::Invalid);
            }
            let db = family.installed(result.get("owners")?, result.get("details")?);
            for p in &mut change.goes {
                if db
                    .owners
                    .iter()
                    .any(|(path, owner)| owner == &p.name && !path.ends_with(".desktop"))
                    || ledger
                        .as_ref()
                        .is_some_and(|l| l.prepared.contains(&p.name))
                {
                    return Err(Problem::Protected(p.name.clone()));
                }
                if let Some(row) = db.packages.get(&p.name) {
                    p.bytes = row.bytes.or(p.bytes);
                }
            }
            if change.disk.is_none() {
                change.disk = change
                    .goes
                    .iter()
                    .try_fold(0i64, |n, p| n.checked_sub(i64::try_from(p.bytes?).ok()?));
            }
            change
        } else if *act == Act::Repair {
            Changes::default()
        } else if apt {
            let mut pkgs = args.clone();
            for name in dry
                .lines()
                .filter_map(|l| l.strip_prefix("Inst ")?.split_whitespace().next())
            {
                if !super::valid_package(name) {
                    return Err(Problem::Invalid);
                }
                if !pkgs.contains(&name) {
                    pkgs.push(name);
                }
            }
            if pkgs.is_empty() || pkgs.len() > 4096 {
                return Err(Problem::Invalid);
            }
            let info = self.ask_until(
                &[(
                    "info",
                    apt_read!("apt-cache show", r#"--no-all-versions "$@""#),
                )],
                &pkgs,
                start,
            )?;
            let mut change = family.plan_install(dry, info.get("info")?)?;
            let old = family.installed("", result.get("details")?);
            for p in &change.packages {
                if let Some(bytes) = old.packages.get(&p.name).and_then(|p| p.bytes) {
                    change.disk = change
                        .disk
                        .and_then(|n| n.checked_sub(i64::try_from(bytes).ok()?));
                }
            }
            change
        } else if family == Family::Pacman {
            let (rows, installed) = dry.split_once("\n\n").ok_or(Problem::Invalid)?;
            if installed.trim().is_empty() || rows.lines().any(|l| l.split('\t').count() != 5) {
                return Err(Problem::Invalid);
            }
            family.plan_install(rows, installed)?
        } else {
            family.plan_install(dry, "")?
        };
        if !remove && !matches!(act, Act::Repair) {
            if matches!(
                act,
                Act::Install(_) | Act::Shelf { .. } | Act::Update(Some(_))
            ) && !changes
                .packages
                .iter()
                .any(|p| Some(&p.name) == names.first())
            {
                return Err(Problem::Invalid);
            }
            if changes.disk.is_none() && !matches!(family, Family::Pacman) {
                changes.disk = changes
                    .packages
                    .iter()
                    .try_fold(0i64, |n, p| n.checked_add(i64::try_from(p.bytes?).ok()?));
            }
            free.ok_or(Problem::Invalid)?;
        }
        Ok(Preview {
            plan: Plan {
                act: act.clone(),
                changes,
                free,
            },
            names,
            dry: dry.into(),
        })
    }

    /// Submitting work and observing it are independent. A failed connection never cancels a job.
    pub fn apply(&self, approved: &Plan, now: u64) -> Result<Job, Problem> {
        let start = Instant::now();
        let _guard = self.orders.enter(Order::Submit, start)?;
        let current = self.preview(&approved.act, start)?;
        if current.plan.short() > 0 {
            return Err(Problem::NoSpace);
        }
        if current.plan.changes != approved.changes {
            return Err(Problem::Changed(Box::new(current.plan)));
        }

        let (mut dry, run) = self.family.commands(&approved.act)?;
        let mut args: Vec<_> = current.names.iter().map(String::as_str).collect();
        let remove = matches!(approved.act, Act::Remove(_));
        let apt_remove = remove && self.family == Family::Apt;
        let expected = if apt_remove {
            args = approved
                .changes
                .goes
                .iter()
                .map(|p| p.name.as_str())
                .collect();
            dry = EXACT;
            approved
                .changes
                .goes
                .iter()
                .map(|p| format!("{} {}\n", p.name, p.version))
                .collect()
        } else {
            current.dry
        };
        let add = if matches!(approved.act, Act::Install(_) | Act::Shelf { .. }) {
            *args.first().ok_or(Problem::Invalid)?
        } else {
            ""
        };
        let prepare = if approved.act == Act::PrepareWindows {
            approved
                .changes
                .packages
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            String::new()
        };
        let task = include_str!("job.sh")
            .replace("@loading@", "no")
            .replace("@add@", add)
            .replace("@prepare@", &prepare)
            .replace("@stamp@", &now.to_string())
            .replace("@dry@", dry)
            .replace("@run@", run)
            .replace("@approved@", &STANDARD.encode(expected.as_bytes()))
            .replace("@remove@", if apt_remove { "yes" } else { "no" })
            .replace(
                "@auto@",
                if self.family == Family::Apt && matches!(approved.act, Act::Update(_)) {
                    "yes"
                } else {
                    "no"
                },
            )
            .replace(
                "@gone@",
                &approved
                    .changes
                    .goes
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        // The transport cancels reads on disconnect. Submitting an approved change is a write.
        self.submit(task, &args, None)
    }

    pub(super) fn load_lists(&self, start: Instant) -> Result<Job, Problem> {
        let task = include_str!("job.sh")
            .replace("@loading@", "yes")
            .replace("@dry@", EMPTY)
            .replace("@run@", self.family.refresh())
            .replace("@remove@", "no")
            .replace("@auto@", "no");
        self.submit(task, &[], Some(start))
    }

    fn submit(
        &self,
        task: String,
        args: &[&str],
        read_start: Option<Instant>,
    ) -> Result<Job, Problem> {
        let id = nonce()?;
        let task = task
            .replace("@id@", &id)
            .replace("@life@", include_str!("life.sh"))
            .replace("@init@", INIT)
            .replace("@indexes@", self.family.cache().1)
            .replace("@family@", &format!("{:?}", self.family))
            .replace("@ledger@", include_str!("ledger.awk"))
            .replace("@approved@", "")
            .replace("@gone@", "")
            .replace("@stamp@", "")
            .replace("@prepare@", "")
            .replace("@add@", "");
        let parts = [("job", task.as_str())];
        let reply = if let Some(start) = read_start {
            self.ask_until(&parts, args, start)?
        } else {
            query(
                self.shell,
                &self.vm,
                &parts,
                args,
                Limit::write(Duration::from_secs(20), Limit::READ.bytes),
            )?
        };
        match reply.get("job")?.trim() {
            "started" => {
                self.invalidate();
                Ok(Job(id))
            }
            state => Err(activity(state)),
        }
    }

    pub fn current(&self) -> Result<Option<Job>, Problem> {
        let read =
            "if [ -f /var/lib/firecrab/current ]; then head -c 128 /var/lib/firecrab/current; fi";
        let reply = self.ask(&[("current", read)], &[])?;
        let id = reply.get("current")?.trim();
        if id.is_empty() {
            return Ok(None);
        }
        if !valid_id(id) {
            return Err(Problem::Invalid);
        }
        Ok(Some(Job(id.into())))
    }

    pub fn status(&self, job: &Job) -> Result<Status, Problem> {
        let reply = self.ask(
            &[(
                "status",
                &[include_str!("life.sh"),r#"
cd "/var/lib/firecrab/jobs/$1" || exit 1
if [ -f result ]; then
    cat result
    if [ "$(cat result)" = 0 ]; then cat gone; elif [ -s recent ]; then tail -n 20 recent; else tail -n 20 log | cut -c 1-800; fi
elif alive .; then echo running
else echo lost; fi
"#].concat(),
            )],
            &[&job.0],
        )?;
        let body = reply.get("status")?;
        let (code, tail) = body.split_once('\n').unwrap_or((body, ""));
        match code {
            "running" => Ok(Status::Running),
            "lost" => Ok(Status::Interrupted),
            "93" => Ok(Status::Changed),
            "0" => {
                self.invalidate();
                if let Some(store) = &self.launchers {
                    for name in tail.split_whitespace() {
                        store.remove_package(&self.vm, name)?;
                    }
                }
                Ok(Status::Finished)
            }
            _ => Ok(Status::Failed(last_lines(tail))),
        }
    }

    pub fn follow(&self, job: &Job, stop: &Stop, line: &mut dyn FnMut(Line)) -> End {
        self.shell.follow(
            &self.vm,
            &[
                include_str!("life.sh"),
                r#"
export LC_ALL=C
cd "/var/lib/firecrab/jobs/$1" || exit 1
seen=0
while :; do
    if [ -f result ]; then
        sed -n "$((seen+1)),\$p" log
        exit "$(cat result)"
    fi
    count=$(wc -l < log)
    if [ "$count" -gt "$seen" ]; then sed -n "$((seen+1)),${count}p" log; seen=$count; fi
    alive . || [ -f result ] || exit 1
    sleep 1
done
"#,
            ]
            .concat(),
            &[&job.0],
            stop,
            line,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_check_wait_uses_the_same_deadline_and_never_queues_a_write() {
        let orders = Orders::default();
        let start = Instant::now();
        let _first = orders.enter(Order::Preview, start).unwrap();
        assert!(matches!(
            orders.enter(Order::Preview, start - Limit::PACKAGES.time),
            Err(Problem::NoAnswer)
        ));
        assert!(matches!(
            orders.enter(Order::Submit, start),
            Err(Problem::Busy)
        ));
    }

    #[test]
    fn apk_previews_use_the_local_indexes_without_requiring_cached_archives() {
        use Family::{Apk2, Apk3};
        for family in [Apk2, Apk3] {
            let dry = |act| family.commands(&act).unwrap().0;
            assert_eq!(
                dry(Act::Install("foot".into())),
                r#"apk --cache-max-age 525600 -s -vv add "$@""#
            );
            assert_eq!(
                dry(Act::Remove("foot".into())),
                r#"apk --no-network -s -v del "$@""#
            );
            let single = match family {
                Apk2 => r#"apk --cache-max-age 525600 -s -vv upgrade --no-self-upgrade "$@""#,
                _ => r#"apk --cache-max-age 525600 -s -vv upgrade --preupgrade=no "$@""#,
            };
            assert_eq!(dry(Act::Update(Some("foot".into()))), single);
            let all = match family {
                Apk2 => {
                    r#"apk --cache-max-age 525600 -s -vv upgrade --self-upgrade-only && printf '\n---\n' && apk --cache-max-age 525600 -s -vv upgrade --no-self-upgrade"#
                }
                _ => {
                    r#"apk --cache-max-age 525600 -s -vv upgrade --preupgrade-only && printf '\n---\n' && apk --cache-max-age 525600 -s -vv upgrade --preupgrade=no"#
                }
            };
            assert_eq!(dry(Act::Update(None)), all);
        }
    }
}
