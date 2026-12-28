//! The labels and sentences shared by all three faces.

use crate::lang::Lang;

use crate::distro::Distro;
use crate::host::{Action, Folder, Keep, Trouble, Vm, VmState, valid_name};

/// A key in a language file.
pub type Text = &'static str;

/// What can be pressed, and the headings.
pub mod label {
    use super::Text;

    pub const NEW: Text = "sandbox.new";
    pub const CREATE: Text = "sandbox.create";
    pub const CREATING: Text = "sandbox.creating_short";
    pub const NAME: Text = "field.name";
    pub const LINUX: Text = "field.linux";
    pub const DOWNLOAD_HINT: Text = "sandbox.download_hint";
    pub const NETWORK: Text = "field.network";
    pub const MEMORY: Text = "field.memory";
    pub const DISK: Text = "field.disk";
    pub const LOADING: Text = "word.loading";

    pub const TURN_ON: Text = "power.on";
    pub const TURN_OFF: Text = "power.off";
    pub const STOP_WARNING: Text = "sandbox.stop_warning";
    pub const TERMINAL: Text = "terminal.open";
    /// Where the terminal does not come up in front by itself.
    pub const TERMINAL_OPENED: Text = "terminal.opened";
    pub const ON_AND_TERMINAL: Text = "terminal.on_and_open";
    pub const DELETE_SANDBOX: Text = "sandbox.delete_menu";
    pub const STOP_DELETE_MENU: Text = "sandbox.stop_delete_menu";
    pub const STOP_DELETE: Text = "sandbox.stop_delete";
    pub const DELETE: Text = "word.delete";
    pub const MORE: Text = "word.more";

    pub const FOLDERS: Text = "folder.title";
    pub const CONNECT_FOLDER: Text = "folder.connect_one";
    pub const CHOOSE_FOLDER: Text = "folder.choose";
    pub const CONNECT: Text = "folder.connect";
    pub const DISCONNECT: Text = "folder.disconnect";
    pub const TERMINAL_HERE: Text = "terminal.here";
    pub const ON_AND_TERMINAL_HERE: Text = "terminal.on_and_here";
    pub const RESOLVE: Text = "conflict.resolve";
    pub const KEEP: Text = "conflict.keep";
    pub const KEEPING: Text = "folder.moving";
    pub const COPYING: Text = "folder.copying";
    /// Where none is connected.
    pub const ABOUT_FOLDERS: Text = "folder.about";

    pub const START_SERVICE: Text = "service.start";
    pub const STARTING_SERVICE: Text = "service.starting";
    pub const TRY_AGAIN: Text = "word.try_again";
    pub const CANCEL: Text = "word.cancel";

    pub const MENU: Text = "word.menu";
    pub const SHOW_GUIDE: Text = "guide.show";
    pub const SHOW_TIP: Text = "tip.show";
    pub const TIPS_AT_START: Text = "tip.at_start";
    pub const IN_TERMINAL: Text = "open.terminal";
    pub const IN_BROWSER: Text = "open.browser";

    pub const START_GUIDE: Text = "guide.start";
    pub const SKIP: Text = "guide.skip";
    pub const BACK: Text = "guide.back";
    pub const NEXT: Text = "guide.next";
    /// The last page of the guide: with a sandbox to make, and without.
    pub const CREATE_SANDBOX: Text = "guide.create";
    pub const BEGIN: Text = "guide.begin";
    pub const RECOMMENDED: Text = "guide.recommended";
    pub const WINDOW: Text = "guide.window";
    pub const IN_A_TERMINAL: Text = "guide.terminal";
    pub const BROWSER: Text = "guide.browser";

    pub const TIP: Text = "tip.word";
    pub const TIP_BEFORE: Text = "tip.before";
    pub const TIP_AFTER: Text = "tip.after";
    /// Next to a tip.
    pub const SHOW_AT_START: Text = "tip.keep";
    pub const ALL_COMMANDS: Text = "command.all";
    pub const COMMANDS: Text = "command.title";
    pub const FIND_COMMAND: Text = "command.find";
    pub const FOUND: Text = "command.found";
    pub const NOT_FOUND: Text = "command.not_found";
    pub const RUN: Text = "command.run";
    pub const RUN_AGAIN: Text = "command.run_again";
    pub const STOP: Text = "command.stop";
    pub const RUN_IN_TERMINAL: Text = "command.in_terminal";
    pub const COPY: Text = "word.copy";
    pub const COPY_RESULT: Text = "command.copy_result";
    pub const STOPPED: Text = "command.stopped";
    pub const OUTPUT_REMOVED: Text = "command.output_cut";
    pub const RUN_QUESTION: Text = "command.confirm";
    pub const ENTER_VALUE: Text = "command.enter_value";
    pub const ENTER_NUMBER: Text = "command.enter_number";
    pub const LOCAL_VM: Text = "command.local_sandbox";
    pub const VM_DASH: Text = "command.name_dash";
    pub const FOLDER_LOSS: Text = "command.folder_loss";
    pub const FROM_LIST: Text = "command.from_list";
    pub const ONE_OF: Text = "command.one_of";
    pub const ONE_LINE: Text = "command.one_line";
    pub const NO_NUL: Text = "command.no_nul";
    pub const CLOSE_QUOTE: Text = "command.quotes";
    pub const NO_CHOICES: Text = "command.no_choices";
    pub const NONE_YET: Text = "command.none_yet";
    pub const QUIT: Text = "word.quit";
    pub const KEEP_RUNNING: Text = "quit.keep";
    pub const CLOSE: Text = "word.close";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub lang: Lang,
}

impl crate::scene::Texts for Words {
    fn t(&self, key: Text) -> &str {
        (*self).t(key)
    }
}

fn counted<'a>(key: &str, form: &str, get: impl Fn(&str) -> Option<&'a str>) -> Option<&'a str> {
    get(&format!("{key}#{form}"))
        .or_else(|| get(&format!("{key}#other")))
        .or_else(|| get(key))
}

impl Words {
    pub(crate) fn copied(self, address: Option<&str>) -> String {
        let text = self.t("copy.done");
        address.map_or_else(|| text.to_owned(), |address| format!("{text} · {address}"))
    }

    pub const EN: Self = Self { lang: Lang::En };
    pub const KO: Self = Self { lang: Lang::Ko };

    pub fn of_system() -> Self {
        Self {
            lang: Lang::system(),
        }
    }

    pub fn t(self, key: Text) -> &'static str {
        self.lang
            .get(key)
            .or_else(|| Lang::En.get(key))
            .unwrap_or(key)
    }

    pub fn of(self, key: Text) -> &'static str {
        self.t(key)
    }

    pub fn fill(self, key: Text, values: &[(&str, &str)]) -> String {
        fill(self.t(key), values)
    }

    pub fn count(self, key: Text, n: u64) -> String {
        let value = counted(key, self.lang.plural(n), |k| self.lang.get(k))
            .or_else(|| counted(key, Lang::En.plural(n), |k| Lang::En.get(k)))
            .unwrap_or(key);
        fill(value, &[("count", &n.to_string())])
    }

    pub(crate) fn unit_pattern(self, key: Text, form: &str) -> &'static str {
        counted(key, form, |k| self.lang.get(k))
            .or_else(|| counted(key, form, |k| Lang::En.get(k)))
            .unwrap_or(key)
    }

    pub(crate) fn amount(self, key: Text, number: &str) -> String {
        if let Ok(n) = number.parse() {
            return self.count(key, n);
        }
        fill(self.unit_pattern(key, "other"), &[("count", number)])
    }

    pub fn language_title(self) -> String {
        let title = self.t("language.title");
        if self.lang == Lang::En {
            title.into()
        } else {
            format!("{title} · {}", Self::EN.t("language.title"))
        }
    }

    pub fn system_now(self) -> String {
        self.fill(
            "language.system_now",
            &[("language", Lang::system().name())],
        )
    }

    pub fn tip(self, text: Text, terminal: bool) -> String {
        let shortcut = if terminal {
            ":"
        } else if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };
        self.fill(text, &[("key", shortcut)])
    }

    /// The page instead of the sandboxes: a heading and what to do. `None`: not read yet.
    pub fn notice(self, trouble: Option<&Trouble>) -> (&'static str, String) {
        let (title, text) = match trouble {
            None => (self.of(label::LOADING), self.t("notice.reading")),
            Some(Trouble::NoCommand | Trouble::Setup(_)) => {
                (self.t("setup.title"), self.t("setup.about"))
            }
            Some(Trouble::ServiceOff) => (self.t("service.off_title"), self.t("service.off_text")),
            Some(Trouble::Other(error)) => {
                let title = self.t("notice.unread");
                return (title, crate::cli::explain(error, self, None).text);
            }
        };
        (title, text.to_owned())
    }

    /// The page while there is no sandbox.
    pub fn first(self) -> (&'static str, &'static str) {
        (self.t("sandbox.first_title"), self.t("sandbox.first_text"))
    }

    /// How `vm` is, or what is being done with it.
    pub fn state(self, vm: &Vm, doing: Option<&Action>) -> &'static str {
        match doing {
            Some(Action::Start(_)) => return self.t("state.starting"),
            Some(Action::Stop(_)) => return self.t("state.stopping"),
            Some(Action::Delete(_)) => return self.t("state.deleting"),
            _ => {}
        }
        self.vm_state(vm.state)
    }

    pub(crate) fn startup_failure(
        self,
        name: &str,
        created: bool,
        detail: Option<&str>,
    ) -> crate::cli::Issue {
        let detail = detail.map(|raw| crate::cli::explain(raw, self, None));
        let message = match (created, detail.as_ref().map(|issue| issue.text.as_str())) {
            (true, Some(reason)) => self.fill("power.made_not_on_why", &[("reason", reason)]),
            (false, Some(reason)) => self.fill("power.start_problem_why", &[("reason", reason)]),
            (true, None) => self.t("power.made_not_on").into(),
            (false, None) => self.t("power.start_problem").into(),
        };
        crate::cli::Issue {
            text: format!("{name} · {message}"),
            details: detail.and_then(|issue| issue.details),
            ..Default::default()
        }
    }

    pub(crate) fn startup_issue(self, vm: &Vm) -> Option<crate::cli::Issue> {
        if vm.state != VmState::Error {
            return None;
        }
        let detail = vm.startup_error.as_deref()?;
        Some(self.startup_failure(&vm.name, false, Some(detail)))
    }

    pub fn notices(self, vm: &Vm) -> Vec<String> {
        let mut notices = Vec::new();
        if let Some(issue) = self.startup_issue(vm) {
            notices.push(issue.text);
        }
        if vm.last_stop.as_deref() == Some("forced") {
            notices.push(self.t("power.forced").into());
        }
        if vm.previous_shutdown.as_deref() == Some("unclean") {
            notices.push(self.t("power.unclean").into());
        }
        let warning = vm.network_warning.as_deref();
        if matches!(
            warning,
            Some("addressTaken" | "addressTakenAndDnsUnreachable")
        ) {
            notices.push(self.t("edit.busy_address").into());
        }
        if matches!(
            warning,
            Some("dnsUnreachable" | "addressTakenAndDnsUnreachable")
        ) {
            notices.push(self.t("power.offline").into());
        }
        notices
    }

    pub fn vm_state(self, state: VmState) -> &'static str {
        match state {
            VmState::Running => self.t("state.running"),
            VmState::Starting => self.t("state.starting"),
            VmState::Pausing | VmState::Paused => self.t("state.paused"),
            VmState::Resuming => self.t("state.resuming"),
            VmState::Stopping => self.t("state.stopping"),
            VmState::Created | VmState::Stopped => self.t("state.off"),
            VmState::Error => self.t("state.error"),
            VmState::Unknown => self.t("state.unknown"),
        }
    }

    /// What `vm` is, in five lines: what it is called and the value.
    pub fn facts(self, vm: &Vm) -> [(&'static str, String); 5] {
        // An address of a sandbox that is off leads nowhere.
        let address = vm.ipv4.clone().filter(|_| !vm.state.can_start());
        [
            (self.of(label::LINUX), Distro::of(&vm.template).name),
            (self.t("field.cpu"), self.cpus(vm.cpu)),
            (self.of(label::MEMORY), self.memory(vm.ram)),
            (self.of(label::DISK), self.gb(vm.disk_gb)),
            (
                self.t("sandbox.address"),
                address.unwrap_or_else(|| self.t("sandbox.no_address").to_owned()),
            ),
        ]
    }

    /// Podbag reports elapsed time largest unit first.
    pub fn container_time(self, since: &str) -> String {
        let mut parts = since.split_whitespace();
        let Some(count) = parts
            .next()
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
        else {
            return since.into();
        };
        let unit = match parts.next().unwrap_or_default().trim_end_matches('s') {
            "second" => "unit.seconds",
            "minute" => "unit.minutes",
            "hour" => "unit.hours",
            "day" => "unit.days",
            "week" => "unit.weeks",
            "month" => "unit.months",
            "year" => "unit.years",
            _ => return since.into(),
        };
        self.amount(unit, count)
    }

    pub fn cpus(self, count: u32) -> String {
        self.count("unit.cpus", count.into())
    }

    pub fn gb(self, count: u32) -> String {
        self.count("unit.gb", count.into())
    }

    pub fn memory(self, mib: u32) -> String {
        if mib.is_multiple_of(1024) {
            self.gb(mib / 1024)
        } else {
            self.count("unit.mb", mib.into())
        }
    }

    /// How a connected folder is doing, and whether it needs attention.
    pub fn folder(self, row: &Folder) -> (String, bool) {
        let conflicts = row.conflicts.len() as u64 + row.more_conflicts;
        if conflicts > 0 {
            return (self.count("folder.conflicts", conflicts), true);
        }
        match row.state.as_str() {
            "upToDate" => (self.t("folder.up_to_date").into(), false),
            "copying" => (self.of(label::COPYING).into(), false),
            "connecting" => (self.t("folder.connecting").into(), false),
            // The command says why and what to do.
            _ => (row.text.clone(), true),
        }
    }

    pub(crate) fn folder_status(self, row: &Folder, note: &str) -> String {
        let count = row.conflicts.len() as u64 + row.more_conflicts;
        if count > 0 {
            self.fill("folder.conflict_count", &[("count", &count.to_string())])
        } else {
            note.into()
        }
    }

    pub fn unfinished_sandbox(self, name: &str) -> String {
        self.fill("quit.sandbox", &[("name", name)])
    }

    pub fn making(self, name: &str) -> String {
        self.fill("sandbox.creating", &[("name", name)])
    }

    pub fn downloading(self, name: &str, distro: &str) -> String {
        self.fill("sandbox.downloading", &[("name", name), ("distro", distro)])
    }

    pub fn done(self, action: &Action) -> Option<String> {
        let text = match action {
            Action::Create(new) => {
                return Some(self.fill("sandbox.created", &[("name", &new.name)]));
            }
            Action::Terminal { .. } => self.of(label::TERMINAL_OPENED),
            Action::Connect { .. } => self.t("folder.connected"),
            Action::Disconnect { .. } => self.t("folder.disconnected"),
            _ => return None,
        };
        Some(text.to_owned())
    }

    // ----- Questions -----

    /// What is wrong with the name of a new sandbox.
    pub fn name_problem(self, name: &str, taken: bool) -> Option<&'static str> {
        if taken {
            Some(self.t("sandbox.name_taken"))
        } else if !valid_name(name) {
            Some(self.t("sandbox.name_letters"))
        } else {
            None
        }
    }

    /// The chosen disk is smaller than what the image needs.
    pub fn disk_problem(self, needed_gb: u32) -> String {
        self.fill(
            "sandbox.disk_too_small",
            &[("count", &needed_gb.to_string())],
        )
    }

    pub fn console_hint(
        self,
        args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
    ) -> Option<&'static str> {
        let mut args = args.into_iter();
        if args.next()?.as_ref() != "vm" || args.next()?.as_ref() != "console" {
            return None;
        }
        Some(self.t("sandbox.console_hint"))
    }

    pub fn stop(self, name: &str) -> (String, &'static str) {
        (
            self.fill("sandbox.stop_title", &[("name", name)]),
            self.of(label::STOP_WARNING),
        )
    }

    pub fn delete(self, name: &str) -> (String, &'static str) {
        (
            self.fill("sandbox.delete_title", &[("name", name)]),
            self.t("sandbox.delete_text"),
        )
    }

    pub fn connect(self, name: &str) -> (String, [&'static str; 3]) {
        let title = self.fill("folder.connect_title", &[("name", name)]);
        let texts = [
            self.t("folder.connect_both"),
            self.t("folder.connect_secrets"),
            self.t("folder.connect_replace"),
        ];
        (title, texts)
    }

    /// A file that changed on both sides, one of `left`.
    pub fn conflict(self, left: u64) -> (&'static str, String) {
        let title = self.t("conflict.title");
        let text = format!(
            "{} {}",
            self.t("conflict.text"),
            self.count("conflict.left", left)
        );
        (title, text)
    }

    pub fn keep(self, keep: Keep) -> (&'static str, String) {
        match keep {
            Keep::Computer => (
                self.t("conflict.here"),
                self.fill(
                    "conflict.here_text",
                    &[("folder", "~/.local/share/firecrab/replaced")],
                ),
            ),
            Keep::Sandbox => (
                self.t("conflict.there"),
                self.t("conflict.there_text").into(),
            ),
        }
    }
}

// A name can itself contain braces. Insert it once, as written.
fn fill(mut text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    while let Some((before, rest)) = text.split_once('{') {
        let Some((name, after)) = rest.split_once('}') else {
            break;
        };
        out.push_str(before);
        if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
            out.push_str(value);
        } else {
            out.push('{');
            out.push_str(&rest[..name.len() + 1]);
        }
        text = after;
    }
    out.push_str(text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::vm;

    #[test]
    fn container_age_uses_the_few_form_for_three_months() {
        for (lang, noun) in [
            (Lang::Pl, "miesiące"),
            (Lang::Ru, "месяца"),
            (Lang::Ar, "أشهر"),
        ] {
            let words = Words { lang };
            let age = words.container_time("3 months 1 day");
            assert_eq!(age, format!("3\u{a0}{noun}"));
            assert_eq!(
                age,
                fill(lang.get("unit.months#few").unwrap(), &[("count", "3")])
            );
        }
    }

    #[test]
    fn a_catalogue_can_mix_month_forms_with_a_plain_time_unit() {
        let book = std::collections::HashMap::from([
            ("unit.months#one", "{count} mes"),
            ("unit.months#other", "{count} meses"),
            ("unit.days", "{count} d"),
        ]);
        for (key, n, text) in [
            ("unit.months", 1, "1 mes"),
            ("unit.months", 3, "3 meses"),
            ("unit.days", 2, "2 d"),
        ] {
            let pattern = counted(key, Lang::Es.plural(n), |k| book.get(k).copied()).unwrap();
            assert_eq!(fill(pattern, &[("count", &n.to_string())]), text);
        }
    }

    #[test]
    fn plain_units_are_still_shown_when_a_language_has_no_plural_forms() {
        assert_eq!(
            Words::KO.count("unit.months", 3),
            Words::KO.fill("unit.months", &[("count", "3")])
        );
    }

    #[test]
    fn container_time_keeps_only_the_largest_known_unit() {
        assert_eq!(Words::EN.container_time("1 day 4 hours"), "1 d");
        assert_eq!(Words::KO.container_time("22 minutes"), "22분");
        assert_eq!(Words::KO.container_time(""), "");
        assert_eq!(Words::EN.container_time("yesterday"), "yesterday");
    }

    #[test]
    fn a_sandbox_that_is_off_shows_no_address() {
        let words = Words::EN;
        let mut one = vm("1", "dev", "ubuntu-26.04", VmState::Running);
        assert_eq!(words.facts(&one)[4].1, "172.31.240.10");
        one.state = VmState::Stopped;
        assert_eq!(words.facts(&one)[4].1, "None");
        one.ram = 1536;
        assert_eq!(words.facts(&one)[2].1, "1536 MB");
    }

    #[test]
    fn what_is_being_done_comes_before_the_last_known_state() {
        let words = Words::EN;
        let one = vm("1", "dev", "ubuntu", VmState::Running);
        assert_eq!(words.state(&one, None), "On");
        let stop = Action::Stop("1".into());
        assert_eq!(words.state(&one, Some(&stop)), "Stopping");
    }
}

#[test]
fn the_sandbox_and_its_sidebar_use_the_same_short_states() {
    for (w, on, off) in [(Words::EN, "On", "Off"), (Words::KO, "켜짐", "꺼짐")] {
        assert_eq!(w.vm_state(VmState::Running), on);
        assert_eq!(w.vm_state(VmState::Stopped), off);
        assert_eq!(w.vm_state(VmState::Created), off);
    }
}
