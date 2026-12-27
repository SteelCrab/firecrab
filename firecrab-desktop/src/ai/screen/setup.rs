//! The shared Apps runner owns the transaction even after a lost connection.
use super::{Need, Shared, View, bad, install};
use crate::ai::{Host, mask, wire::quote};
use crate::guest::apps;
use crate::words::Words;
use std::{io, thread, time::Duration};

const LIFE: &str = include_str!("../../guest/apps/life.sh");
const INIT: &str = include_str!("../../guest/apps/init.sh");
const LEDGER: &str = include_str!("../../guest/apps/ledger.awk");
const JOB: &str = include_str!("../../guest/apps/job.sh");
const READ: &str = include_str!("probe.sh");
const SETUP: &str = concat!(include_str!("probe.sh"), "\n", include_str!("setup.sh"));

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Sizes {
    pub download: u64,
    pub disk: u64,
}

pub const BUTTON: &str = "screen.setup";
pub const REMOVE: &str = "screen.remove";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Task {
    Check,
    Preview,
    Start,
    Install,
    Remove,
}

pub(super) fn elevated(script: &str) -> String {
    let body = quote(&format!("umask 077\nexport LC_ALL=C\n{script}"));
    format!(
        r#"uid=$(id -u) || exit 1
set -- sh -c {body} sh "$uid"
if [ "$uid" = 0 ]; then exec "$@"; fi
exec sudo -n "$@""#
    )
}

const RUNTIME: &str = r#"set -eu
if [ ! -d /dev/shm ] || ! awk '$2=="/dev/shm"{seen=1} END{exit !seen}' /proc/mounts; then
    [ ! -L /dev/shm ]
    mkdir -p /dev/shm
    mount -t tmpfs -o nosuid,nodev,size=256m,mode=1777 tmpfs /dev/shm
fi
dir=/run/fc-screen
[ ! -L "$dir" ]
if [ ! -d "$dir" ]; then
    mkdir -m 700 "$dir"
fi
[ "$(stat -c %u "$dir")" = 0 ]
chmod 700 "$dir""#;

const FAMILY: &str = r#"
if command -v apt-get >/dev/null; then
    if grep -Eq '^ID="?ubuntu"?$' /etc/os-release; then echo ubuntu; else echo apt; fi
elif command -v apk >/dev/null; then echo apk
elif command -v zypper >/dev/null; then echo zypper
elif command -v dnf5 >/dev/null; then echo dnf5
elif command -v dnf >/dev/null; then echo dnf
elif command -v pacman >/dev/null; then echo pacman
else echo unsupported; fi"#;

const RECEIPTS: &str = r#"if [ -s /var/lib/firecrab/screen.owned ] || [ -s /var/lib/firecrab/screen.mozilla ]; then echo receipts; fi"#;

fn with_receipts<'a>(reply: &'a str, shared: &Shared) -> &'a str {
    let body = reply.strip_prefix("receipts\n");
    // A failed transaction can roll back a receipt that was present during a step.
    let answer = body.unwrap_or(reply);
    if !answer.starts_with("step ") {
        shared.lock().receipts = body.is_some();
    }
    answer
}

fn probe(language: &str) -> String {
    format!(
        "export LC_ALL=C\nmanager() {{ \"$@\"; }}\n{READ}\n{RECEIPTS}\nfamily=$({FAMILY}\n)\nif [ \"$family\" = unsupported ]; then echo unsupported; else screen_probe \"$family\" {language}; fi"
    )
}

const STATUS: &str = r#"
cd "$root/jobs/@id@" || exit 1
if [ ! -s result ] && alive .; then
    if [ "@stop@" = yes ]; then : > stop; fi
    echo "step $(cat phase 2>/dev/null || echo check)"
elif [ -s result ]; then
    if [ "$(cat phase 2>/dev/null)" = stopped ]; then echo stopped
    elif [ "$(cat result)" = 0 ] && [ -s outcome ]; then
        cat outcome
        if [ -s details ] && grep -Eq '^(packages|disk) ' outcome; then cat details; fi
    else echo error; tail -n 8 recent | cut -c 1-480; fi
else echo lost; fi"#;

fn job(id: &str, family: &str, language: &str, action: &str, proof: &str) -> String {
    let guard = if family == "ubuntu" { "apt" } else { family };
    JOB.replace("@life@", LIFE)
        .replace("@init@", &format!("{INIT}\n{SETUP}"))
        .replace("@ledger@", LEDGER)
        .replace("@loading@", "no")
        .replace("@family@", guard)
        .replace("@auto@", "no")
        .replace("@remove@", "no")
        .replace("@dry@", ":")
        .replace(
            "@run@",
            &format!("screen_job {family} {language} {action} {proof}"),
        )
        .replace("@id@", id)
        .replace("@approved@", "")
        .replace("@add@", "")
        .replace("@stamp@", "")
        .replace("@prepare@", "")
        .replace("@indexes@", "/dev/null")
        .replace("@gone@", "")
}

fn diagnostic(answer: &str) -> Option<String> {
    answer
        .strip_prefix("error\n")
        .map(|s| crate::guest::shell::clean(&mask(s)))
}

fn progress(step: &str) -> io::Result<&'static str> {
    Ok(match step {
        "check" => "screen.space",
        "lists" => "screen.lists",
        "packages" => "screen.install",
        "fonts" => "screen.fonts",
        "start" => "screen.start",
        "removing" => "screen.removing",
        _ => return Err(bad()),
    })
}

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) struct Review {
    plan: apps::Plan,
    short: u64,
}

impl Review {
    pub(super) fn question(&self, vm: &str, w: Words) -> apps::install::Review {
        let mut question = self
            .plan
            .review(vm, w.t("scene.all.screen"), w, self.short, None);
        if self.short > 0 && self.short <= 500_000_000 {
            let size = w.count("unit.mb", 500);
            question.summary.push_str(" · ");
            question
                .summary
                .push_str(&w.fill("install.keeps", &[("size", &size)]));
        }
        question
    }

    fn read(details: &str) -> io::Result<Self> {
        let mut lines = details.lines();
        let mut fields = lines.next().ok_or_else(bad)?.split_ascii_whitespace();
        if fields.next() != Some("items") {
            return Err(bad());
        }
        let mut number = || {
            fields
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(bad)
        };
        let free = number()?;
        let download = number()?;
        let disk = number()?;
        if fields.next().is_some() {
            return Err(bad());
        }
        let mut packages = Vec::new();
        let mut goes = Vec::new();
        for line in lines {
            let gone = line.strip_prefix("gone ");
            let name = gone.unwrap_or(line);
            if packages.len() + goes.len() >= 4096
                || name.is_empty()
                || name.len() > 255
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-+_:.".contains(&c))
            {
                return Err(bad());
            }
            let rows = if gone.is_some() {
                &mut goes
            } else {
                &mut packages
            };
            rows.push(apps::Package {
                name: name.into(),
                ..Default::default()
            });
        }
        Ok(Self {
            plan: apps::Plan {
                act: apps::Act::PrepareWindows,
                changes: apps::Changes {
                    packages,
                    goes,
                    download: Some(download),
                    disk: Some(i64::try_from(disk).map_err(|_| bad())?),
                },
                free: Some(free),
            },
            short: disk.saturating_add(500_000_000).saturating_sub(free),
        })
    }
}

fn outcome(value: &str, shared: &Shared) -> io::Result<Need> {
    let (value, details) = value
        .split_once('\n')
        .map_or((value, None), |(head, rest)| (head, Some(rest)));
    if let Some(text) = details {
        shared.lock().review = Some(Review::read(text)?);
    }
    let number = |s: &str| s.parse::<u64>().map_err(|_| bad());
    let mut items: Vec<_> = value.split_ascii_whitespace().collect();
    if items.len() == 6 && items[0] == "packages" && items[5] == "mozilla" {
        items.pop();
        shared.lock().mozilla = true;
    }
    Ok(match items.as_slice() {
        ["ready", "0"] => Need::Ready,
        ["ready", "1"] => Need::Tight(Sizes::default()),
        ["memory"] => Need::Memory,
        ["disk", disk, free] => Need::Space {
            disk: number(disk)?,
            free: number(free)?,
        },
        ["busy"] => Need::Busy,
        ["unsupported"] => Need::Unsupported,
        ["changed", path] => Need::Changed(
            [
                "/etc/apt/sources.list.d/firecrab-browser.sources",
                "/etc/apt/keyrings/firecrab-screen.gpg",
                "/etc/apt/preferences.d/firecrab-screen",
            ]
            .into_iter()
            .find(|file| file == path)
            .ok_or_else(bad)?,
        ),
        ["unsupported", "init"] => Need::Init,
        ["repair"] => Need::Repair,
        ["packages"] => Need::Packages(Sizes::default()),
        ["cached", load, disk] => Need::Packages(Sizes {
            download: number(load)?,
            disk: number(disk)?,
        }),
        ["packages", load, disk, tight, proof] if digest(proof) => {
            let sizes = Sizes {
                download: number(load)?,
                disk: number(disk)?,
            };
            if (sizes.disk == 0 && sizes.download != 0) || !matches!(*tight, "0" | "1") {
                return Err(bad());
            }
            shared.lock().approved = Some((*proof).into());
            if *tight == "1" && sizes.disk > 0 {
                Need::Tight(sizes)
            } else {
                Need::Packages(sizes)
            }
        }
        _ => return Err(bad()),
    })
}

fn submit(
    host: &dyn Host,
    shared: &Shared,
    vm: &str,
    task: Task,
    words: Words,
    approved: Option<String>,
) -> io::Result<String> {
    let probe = install::run(
        host,
        shared,
        vm,
        &elevated(&[LIFE, "\nif working; then exit 0; fi\n", FAMILY].concat()),
        b"",
    )?;
    let family = probe.trim();
    if let Some(id) = family.strip_prefix("working screen-") {
        if task == Task::Remove {
            return Ok("busy".into());
        }
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        return Ok(format!("screen-{id}"));
    }
    match family {
        "apt" | "ubuntu" | "dnf" | "dnf5" | "apk" | "pacman" | "zypper" => {}
        "unsupported" => return Ok("unsupported".into()),
        _ => return Ok("busy".into()),
    }
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| bad())?;
    let nonce = u128::from_le_bytes(bytes);
    let id = format!("screen-{nonce:032x}");
    let (action, proof) = match (task, approved.as_deref()) {
        (Task::Remove, _) => ("remove", "none"),
        (Task::Install, Some(value)) if digest(value) => ("install", value),
        _ => ("scan", "none"),
    };
    let script = job(&id, family, words.lang.tag(), action, proof);
    let answer = install::run(host, shared, vm, &elevated(&script), b"")?;
    match answer.trim() {
        "started" => Ok(id),
        s if s == "busy" || s.starts_with("working ") || s.starts_with("loading ") => {
            Ok("busy".into())
        }
        _ => Err(bad()),
    }
}

fn wait(host: &dyn Host, vm: &str, id: &str, shared: &Shared) -> io::Result<String> {
    if matches!(id, "unsupported" | "busy") {
        return Ok(id.into());
    }
    let script = [LIFE, RECEIPTS, "\n", STATUS].concat().replace("@id@", id);
    loop {
        let stop = shared.lock().stop;
        let status = script.replace("@stop@", if stop { "yes" } else { "no" });
        let reply = install::run(host, shared, vm, &elevated(&status), b"")?;
        let line = with_receipts(reply.trim(), shared);
        if let Some(step) = line.strip_prefix("step ") {
            shared.set(View::Preparing(progress(step)?));
            thread::sleep(Duration::from_millis(400));
        } else {
            return Ok(line.into());
        }
    }
}

pub(super) fn run(
    host: &dyn Host,
    vm: &str,
    shared: &Shared,
    words: Words,
    task: Task,
    approved: Option<String>,
) -> io::Result<bool> {
    let Some(install::Image {
        bytes: image,
        hash,
        present,
        found,
    }) = install::image_for(host, shared, vm)?
    else {
        shared.set(View::Missing(Need::Architecture));
        return Ok(false);
    };
    {
        let mut state = shared.lock();
        state.found = found;
        state.installed = present;
    }
    let answer = if matches!(task, Task::Check | Task::Start) {
        let reply = install::run(host, shared, vm, &probe(words.lang.tag()), b"")?;
        with_receipts(reply.trim(), shared).to_owned()
    } else {
        let id = submit(host, shared, vm, task, words, approved)?;
        wait(host, vm, &id, shared)?
    };
    if answer == "removed" || answer.starts_with("removed ") {
        let need = Need::Packages(Sizes::default());
        let mut state = shared.lock();
        state.installed = false;
        state.found = false;
        state.receipts = false;
        state.removal = false;
        state.need = Some(need);
        state.kept = answer
            .strip_prefix("removed ")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        drop(state);
        shared.set(View::Missing(need));
        return Ok(false);
    }
    if let Some(owner) = answer.strip_prefix("in-use ") {
        let message = match owner {
            "agent" => "screen.agent_busy",
            "screen" => "screen.busy",
            _ => return Err(bad()),
        };
        shared.set(View::Failed(message));
        return Ok(false);
    }
    if answer == "stopped" {
        shared.set(View::Off);
        return Ok(false);
    }
    if answer == "lost" {
        shared.set(View::Lost);
        return Ok(false);
    }
    if answer.starts_with("error") {
        shared.lock().diagnostic = diagnostic(&answer);
        shared.set(View::Failed("screen.failed"));
        return Ok(false);
    }
    let mut need = outcome(&answer, shared)?;
    let ready = matches!(need, Need::Ready | Need::Tight(Sizes { disk: 0, .. }));
    let upgrade = ready && !present && found && shared.lock().receipts;
    if task == Task::Preview && ready && !present {
        shared.lock().review = Some(Review {
            plan: apps::Plan {
                act: apps::Act::PrepareWindows,
                changes: apps::Changes {
                    disk: Some(image.len() as i64),
                    ..Default::default()
                },
                free: None,
            },
            short: 0,
        });
    }
    if ready && !present && !upgrade && task != Task::Install {
        need = Need::Program;
    }
    if task == Task::Check && upgrade {
        let mut state = shared.lock();
        state.installed = true;
        state.upgrade = true;
        state.need = None;
        drop(state);
        shared.set(View::Off);
        return Ok(false);
    }
    let mut held = None;
    if ready && (task == Task::Check && present || task == Task::Start && upgrade) {
        let status = install::run(
            host,
            shared,
            vm,
            &format!("{} check", install::PROGRAM),
            b"",
        )
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        if let Some(status) = status.filter(|v| v["running"] == true) {
            shared.lock().running = true;
            if upgrade {
                held = match status["server"]["holder"].as_str() {
                    Some("agent") => Some("screen.agent_busy"),
                    Some("person") => Some("screen.busy"),
                    _ => None,
                };
            }
        }
    }
    shared.lock().need = Some(need);
    if matches!(task, Task::Check | Task::Preview) || !ready || need == Need::Program {
        let running = shared.lock().running;
        shared.set(if need == Need::Ready || running {
            View::Off
        } else {
            View::Missing(need)
        });
        return Ok(false);
    }
    if let Some(reason) = held {
        // Keep the running helper until the next start. HELLO checks its protocol.
        let mut state = shared.lock();
        state.deferred = Some(reason);
        state.need = None;
        return Ok(true);
    }
    if !present {
        shared.set(View::Preparing("screen.copy"));
        if !install::upload(host, shared, vm, &hash, image)? {
            shared.set(View::Missing(Need::Busy));
            return Ok(false);
        }
    }
    install::run(host, shared, vm, &elevated(RUNTIME), b"")?;
    shared.lock().installed = true;
    Ok(true)
}

#[cfg(test)]
mod tests;
