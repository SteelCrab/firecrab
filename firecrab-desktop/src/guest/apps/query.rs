use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use base64::{Engine, engine::general_purpose::STANDARD};

use super::super::shell::{Lack, Limit, Place, Shell, clean, nonce, sections};
use super::desktop::{self, Entry, Ledger};
use super::{App, Family, Found, Icon, Package, Problem, valid_id};

const DETECT: &str = r#"
if command -v apt-get >/dev/null; then echo apt
elif command -v zypper >/dev/null; then echo zypper
elif command -v dnf5 >/dev/null; then echo dnf5
elif command -v dnf >/dev/null; then dnf --version | head -n 1
elif command -v apk >/dev/null; then apk --version | head -n 1
elif command -v pacman >/dev/null; then echo pacman
else exit 1; fi
"#;

impl From<Lack> for Problem {
    fn from(lack: Lack) -> Self {
        match lack {
            Lack::Off => Self::Off,
            Lack::Busy => Self::Busy,
            Lack::Timeout => Self::NoAnswer,
            Lack::Invalid | Lack::TooLarge => Self::Invalid,
            _ => Self::Access(lack),
        }
    }
}

pub(super) fn last_lines(text: &str) -> Vec<String> {
    let mut tail: Vec<_> = text
        .lines()
        .rev()
        .filter(|s| !s.is_empty())
        .take(20)
        .map(clean)
        .collect();
    tail.reverse();
    tail
}

pub(super) struct Answer(BTreeMap<String, (i32, String)>);

impl Answer {
    pub(super) fn entry(&self, id: &str, lang: &str) -> Result<Entry, Problem> {
        if !valid_id(id) {
            return Err(Problem::Invalid);
        }
        desktop::entries(self.get("files")?, lang, &Default::default(), None)
            .into_iter()
            .find(|entry| entry.app.id == id)
            .ok_or(Problem::Missing)
    }

    pub(super) fn get(&self, key: &str) -> Result<&str, Problem> {
        match self.0.get(key) {
            Some((0, body)) => Ok(body),
            Some((_, body)) if body.contains("dpkg was interrupted") => Err(Problem::RepairNeeded),
            Some((_, body)) if !body.is_empty() => Err(Problem::Program(last_lines(body))),
            _ => Err(Problem::Invalid),
        }
    }
}

pub(super) fn query(
    shell: &dyn Shell,
    vm: &Place,
    parts: &[(&str, &str)],
    args: &[&str],
    limit: Limit,
) -> Result<Answer, Problem> {
    if !vm.on {
        return Err(Problem::Off);
    }
    if limit.time.is_zero() {
        return Err(Problem::NoAnswer);
    }
    let word = nonce()?;
    let mut script = String::from(
        "export LC_ALL=C DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a COLUMNS=512\numask 077\n",
    );
    for (name, cmd) in parts {
        script.push_str(&format!("printf '{word} BEGIN {name}\\n'\n(\n{cmd}\n) 2>&1\nprintf '\\n{word} END {name} %s\\n' \"$?\"\n"));
    }
    let output = shell.run(vm, &script, args, limit)?;
    if output.code != 0 {
        return Err(Problem::Program(last_lines(&String::from_utf8_lossy(
            &output.err,
        ))));
    }
    let bytes = String::from_utf8_lossy(&output.out);
    let split = sections(&bytes, &word)?;
    if split.len() != parts.len() {
        return Err(Problem::Invalid);
    }
    let mut answer = BTreeMap::new();
    for ((name, _), section) in parts.iter().zip(split) {
        if section.name != *name {
            return Err(Problem::Invalid);
        }
        answer.insert(name.to_string(), (section.code, section.body.to_string()));
    }
    Ok(Answer(answer))
}

#[derive(Default)]
struct Updates {
    at: Option<u64>,
    list: Vec<Package>,
}

/// Share this handle across views. Recreate it after a sandbox starts.
pub struct Apps<'s> {
    pub(super) shell: &'s dyn Shell,
    pub(super) vm: Place,
    pub(super) family: Family,
    pub(super) orders: super::act::Orders,
    reading: Mutex<()>,
    finding: Mutex<()>,
    updating: Mutex<Option<super::Job>>,
    updates: Mutex<Updates>,
    icons: Mutex<BTreeMap<String, Arc<Icon>>>,
    /// Apps that said they need root, so they no longer open as the account of
    /// `firecrab shell`.
    pub(super) needs_root: Arc<Mutex<BTreeSet<String>>>,
    pub(super) launchers: Option<super::launchers::Launchers>,
}

impl<'s> Apps<'s> {
    pub fn connect(shell: &'s dyn Shell, vm: Place) -> Result<Self, Problem> {
        let answer = query(shell, &vm, &[("family", DETECT)], &[], Limit::READ)?;
        let family = match answer.get("family")?.trim() {
            "apt" => Family::Apt,
            "pacman" => Family::Pacman,
            "zypper" => Family::Zypper,
            s if s.starts_with("dnf5") || s.starts_with("5.") => Family::Dnf5,
            s if s.starts_with("4.") => Family::Dnf4,
            s if s.contains("apk-tools 2.") => Family::Apk2,
            s if s.contains("apk-tools 3.") => Family::Apk3,
            _ => return Err(Problem::Missing),
        };
        Ok(Self {
            shell,
            vm,
            family,
            reading: Mutex::default(),
            finding: Mutex::default(),
            updating: Mutex::default(),
            orders: Default::default(),
            updates: Mutex::default(),
            icons: Mutex::default(),
            needs_root: Arc::default(),
            launchers: None,
        })
    }

    pub fn family(&self) -> Family {
        self.family
    }

    pub fn with_launchers(mut self, launchers: super::launchers::Launchers) -> Self {
        self.launchers = Some(launchers);
        self
    }

    pub(super) fn ask(&self, parts: &[(&str, &str)], args: &[&str]) -> Result<Answer, Problem> {
        query(self.shell, &self.vm, parts, args, Limit::READ)
    }

    pub(super) fn ask_until(
        &self,
        parts: &[(&str, &str)],
        args: &[&str],
        start: Instant,
    ) -> Result<Answer, Problem> {
        query(
            self.shell,
            &self.vm,
            parts,
            args,
            Limit {
                time: Limit::PACKAGES.time.saturating_sub(start.elapsed()),
                ..Limit::PACKAGES
            },
        )
    }

    pub fn installed(&self, lang: &str) -> Result<Vec<App>, Problem> {
        let _guard = self.reading.try_lock().map_err(|_| Problem::Busy)?;
        let start = Instant::now();
        let (owners, details) = self.family.inventory();
        let answer = self.ask(
            &[
                ("files", desktop::FILES),
                ("owners", owners),
                ("details", details),
                ("ledger", desktop::LEDGER),
                ("running", &super::running::scan()),
            ],
            &[],
        )?;
        let ledger = answer.get("ledger").ok().and_then(Ledger::read);
        let db = self.family.installed(
            answer.get("owners").unwrap_or_default(),
            answer.get("details").unwrap_or_default(),
        );
        let entries = desktop::entries(answer.get("files")?, lang, &db, ledger.as_ref());
        let mut runs = super::running::runs(answer.get("running").unwrap_or_default());
        let pins = match &self.launchers {
            Some(store) => store.list()?,
            None => vec![],
        };
        let names: Vec<_> = entries
            .iter()
            .filter_map(|e| e.icon.as_deref())
            .take(64)
            .collect();
        let icons = self.load_icons(&names, start).unwrap_or_default();
        let updates = self.updates.lock().map_err(|_| Problem::Busy)?;
        let mut rows = vec![];
        for entry in entries {
            let mut app = entry.app;
            app.icon = entry
                .icon
                .and_then(|name| icons.get(&name).map(|icon| icon.hash.clone()));
            app.in_launcher = pins
                .iter()
                .any(|p| p.belongs_to(&self.vm) && p.id == app.id);
            app.runs = runs.remove(&app.id);
            app.update = updates
                .list
                .iter()
                .find(|p| Some(&p.name) == app.package.as_ref())
                .map(|p| p.version.clone());
            rows.push(app);
        }
        *self.icons.lock().map_err(|_| Problem::Busy)? = icons;
        Ok(rows)
    }

    pub(super) fn launch_icon(&self, name: &str) -> Option<Arc<Icon>> {
        if let Some(icon) = self.icons.lock().ok()?.get(name) {
            return Some(icon.clone());
        }
        self.load_icons(&[name], Instant::now()).ok()?.remove(name)
    }

    fn load_icons(
        &self,
        names: &[&str],
        start: Instant,
    ) -> Result<BTreeMap<String, Arc<Icon>>, Problem> {
        let mut icons = BTreeMap::new();
        if names.is_empty() {
            return Ok(icons);
        }
        let paths = ["128x128", "64x64", "48x48", "256x256"]
            .map(|size| format!("/usr/share/icons/hicolor/{size}/apps/\"$1\".png"))
            .join(" ");
        let icon = desktop::ICON.replace("/usr/share/icons/hicolor/{SIZE}/apps/\"$1\".png", &paths);
        let script = format!(
            "while [ \"$#\" -gt 0 ]; do\nprintf '%s\\t' \"$1\"\n( {icon}\n) | tr -d '\\n'\nprintf '\\n'\nshift\ndone"
        );
        let answer = query(
            self.shell,
            &self.vm,
            &[("icons", &script)],
            names,
            Limit {
                time: Limit::READ.time.saturating_sub(start.elapsed()),
                ..Limit::READ
            },
        )?;
        for (name, b64) in answer
            .get("icons")?
            .lines()
            .filter_map(|l| l.split_once('\t'))
        {
            if names.contains(&name)
                && let Ok(bytes) = STANDARD.decode(b64)
                && let Some(icon) = Icon::read(bytes)
            {
                icons.insert(name.into(), Arc::new(icon));
            }
        }
        Ok(icons)
    }

    pub fn icon(&self, hash: &str) -> Option<Arc<Icon>> {
        self.icons
            .lock()
            .ok()?
            .values()
            .find(|icon| icon.hash == hash)
            .cloned()
    }

    pub fn find(&self, text: &str) -> Result<Vec<Found>, Problem> {
        let Some(term) = super::search::term(text) else {
            return Ok(Vec::new());
        };
        let _guard = self.finding.try_lock().map_err(|_| Problem::Busy)?;
        let start = Instant::now();
        self.ready(start, true, false)?;
        let needle = term.to_ascii_lowercase();
        let answer = self.ask_until(&[("find", self.family.search())], &[&needle], start)?;
        Ok(self
            .family
            .find(answer.get("find")?)
            .into_iter()
            .filter(|hit| {
                super::search::matches(text, &format!("{} {}", hit.package.name, hit.about))
            })
            .take(100)
            .collect())
    }

    /// Only offer GIMP when the repository does not require GTK 2.
    pub fn shelf(&self) -> Result<Vec<super::Choice>, Problem> {
        let mut choices = super::shelf()?;
        if self.find("gimp")?.iter().any(|hit| {
            let version = hit.package.version.rsplit(':').next().unwrap_or_default();
            hit.package.name == "gimp" && version.starts_with("2.")
        }) {
            choices.retain(|choice| choice.key != "gimp");
        }
        Ok(choices)
    }

    /// Call on opening the page, or with force after a press. Times are Unix seconds.
    pub fn updates(&self, now: u64, force: bool) -> Result<Vec<Package>, Problem> {
        let mut pending = self.updating.try_lock().map_err(|_| Problem::Busy)?;
        let start = Instant::now();
        let mut refresh = force;
        if !force && pending.is_none() {
            let cache = self.updates.lock().map_err(|_| Problem::Busy)?;
            refresh = cache.at.is_some();
            if cache.at.is_some_and(|t| now >= t && now - t <= 21600) {
                return Ok(cache.list.clone());
            }
        }
        match self.ready(start, true, refresh && pending.is_none()) {
            Err(Problem::Loading(job)) => {
                *pending = Some(job.clone());
                return Err(Problem::Loading(job));
            }
            result => result?,
        }
        *pending = None;
        let answer = self.ask_until(&[("updates", self.family.check_updates())], &[], start)?;
        let list = self.family.updates(answer.get("updates")?);
        *self.updates.lock().map_err(|_| Problem::Busy)? = Updates {
            at: Some(now),
            list: list.clone(),
        };
        Ok(list)
    }

    pub(super) fn invalidate(&self) {
        if let Ok(mut cache) = self.updates.lock() {
            *cache = Updates::default();
        }
    }
}

impl Family {
    pub(super) fn inventory(self) -> (&'static str, &'static str) {
        match self {
            Self::Apt => (
                r#"dpkg-query -S '/usr/share/applications/*.desktop' '/usr/local/share/applications/*.desktop' /bin/sh /sbin/init /usr/bin/dbus-run-session /usr/sbin/sshd /usr/bin/apt-get /usr/bin/podbag 2>/dev/null || [ "$?" = 1 ]"#,
                r#"dpkg --print-architecture && dpkg-query -W -f='${binary:Package}\t${Version}\t${Installed-Size}\t${db:Status-Abbrev}\n'"#,
            ),
            Self::Dnf4 | Self::Dnf5 | Self::Zypper => (
                r#"rpm -qa --qf '[%{FILENAMES}\t%{NAME}\n]' | awk -F '\t' '$1 ~ /\/applications\/[^\/]+\.desktop$/ || $1 ~ /\/(init|sh|sshd|dbus-run-session|dbus-daemon|dnf5?|zypper|podbag)$/'"#,
                r#"rpm -qa --qf '%{NAME}\t%{VERSION}-%{RELEASE}\t%{SIZE}\n'"#,
            ),
            Self::Apk2 | Self::Apk3 => (
                r#"apk info -W /usr/share/applications/*.desktop /bin/sh /sbin/init /usr/bin/dbus-run-session /usr/sbin/sshd /sbin/apk /usr/bin/podbag 2>/dev/null || :"#,
                r#"awk '/^[PVI]:/ || !NF' /lib/apk/db/installed"#,
            ),
            Self::Pacman => (
                r#"pacman -Qo /usr/share/applications/*.desktop /bin/sh /sbin/init /usr/bin/dbus-run-session /usr/bin/sshd /usr/bin/pacman /usr/bin/podbag 2>/dev/null || :"#,
                r#"pacman -Qoq /usr/share/applications/*.desktop 2>/dev/null | sort -u | xargs -r pacman -Rddp --noconfirm --print-format '%n	%v	%s'"#,
            ),
        }
    }
    fn search(self) -> &'static str {
        match self {
            Self::Apt => {
                concat!(
                    apt_read!("apt-cache search", r#"--names-only -- "$1""#),
                    " | awk 'NR<=100 && $1 ~ /^[a-z0-9][a-z0-9+.-]*$/ {print $1}' | xargs -r ",
                    apt_read!("apt-cache show", "--no-all-versions")
                )
            }
            Self::Dnf4 => {
                r#"dnf -q -C --setopt=exit_on_lock=True repoquery --whatprovides 'application()' --latest-limit 1 --qf '%{name}	%{evr}	%{installsize}	%{summary}'"#
            }
            Self::Dnf5 => {
                r#"dnf5 -q --cacheonly repoquery --whatprovides 'application()' --latest-limit 1 --qf '%{name}	%{evr}	%{installsize}	%{summary}\n'"#
            }
            Self::Apk2 | Self::Apk3 => r#"apk --no-network search -v "*$1*""#,
            Self::Zypper => "zypper -n --no-refresh -x se -s --provides 'application()'",
            Self::Pacman => {
                r#"pacman -Ss --dbpath /var/lib/firecrab/pacman/preview -- "$1" || [ "$?" = 1 ]"#
            }
        }
    }
    fn check_updates(self) -> &'static str {
        match self {
            Self::Apt => {
                apt_read!(
                    "apt-get -s -y -o Debug::NoLocking=1",
                    "-o APT::Get::Always-Include-Phased-Updates=true dist-upgrade"
                )
            }
            Self::Dnf4 => r#"dnf -q -C --setopt=exit_on_lock=True check-update || [ "$?" = 100 ]"#,
            Self::Dnf5 => r#"dnf5 -q --cacheonly check-upgrade || [ "$?" = 100 ]"#,
            Self::Apk2 | Self::Apk3 => "apk --no-network version -l '<'",
            Self::Zypper => "zypper -n --no-refresh -x lu",
            Self::Pacman => {
                r#"CHECKUPDATES_DB=/var/lib/firecrab/pacman/preview checkupdates --nosync || [ "$?" = 2 ]"#
            }
        }
    }
}
