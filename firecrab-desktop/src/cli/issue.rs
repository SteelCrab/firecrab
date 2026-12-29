use crate::host::{Action, Vm, VmState};
use crate::session::{Run, Session};
use crate::words::{Words, label};

#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "action", content = "vm", rename_all = "camelCase")]
pub(crate) enum Repair {
    Service,
    Stop(String),
    Boot(String),
    Update,
}

impl Repair {
    pub fn label(&self, words: Words) -> &'static str {
        words.t(match self {
            Self::Service => label::START_SERVICE,
            Self::Stop(_) => label::TURN_OFF,
            Self::Boot(_) => "power.boot_log",
            Self::Update => "group.update.name",
        })
    }
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Issue {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(skip)]
    pub(crate) goal: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) repair: Option<Repair>,
}

pub(crate) fn explain(raw: &str, words: Words, vm: Option<&Vm>) -> Issue {
    explain_service(raw, words, vm, false)
}

fn explain_service(raw: &str, words: Words, vm: Option<&Vm>, named_in_title: bool) -> Issue {
    let raw = raw.trim();
    let parsed = super::service_error(raw);
    let (status, error) = parsed
        .as_ref()
        .map(|(code, v)| (*code, v))
        .unwrap_or((0, &serde_json::Value::Null));
    let code = error["code"].as_str().unwrap_or_default();
    let reason = error["message"].as_str().unwrap_or(raw);
    let sandbox = words.t("scene.all.sandbox");
    let subject;
    let name = match vm {
        Some(vm) if !named_in_title => {
            if words.lang.tag() == "ko" {
                subject = format!("{} {sandbox}", vm.name);
                &subject
            } else {
                vm.name.as_str()
            }
        }
        _ => sandbox,
    };
    let mut repair = None;
    let text = if matches!(code, "import_in_progress" | "alias_collision")
        || code == "in_use" && (reason.contains("template") || reason.contains("image"))
    {
        crate::session::imports::reason(words, raw)
    } else if crate::host::older_service(raw) {
        repair = Some(Repair::Update);
        words.t("guest.needs_update").into()
    } else if raw.contains("unreachable:")
        || raw == "ServiceOff"
        || matches!(status, 503 | 504)
        || matches!(
            code,
            "unavailable" | "request_timeout" | "micromanager_unavailable"
        )
    {
        repair = Some(Repair::Service);
        words.t("service.no_answer").into()
    } else if reason.contains("must be stopped") {
        if let Some(vm) = vm.filter(|v| matches!(v.state, VmState::Running | VmState::Paused)) {
            repair = Some(Repair::Stop(vm.id.clone()));
        }
        words.fill("service.stop_first", &[("name", name)])
    } else if code == "invalid_state" {
        let state = serde_json::from_value::<VmState>(error["fields"]["state"].clone())
            .unwrap_or(VmState::Unknown);
        if state == VmState::Starting {
            words.fill("service.start_wait", &[("name", name)])
        } else {
            words.fill(
                "service.state_now",
                &[("name", name), ("state", words.vm_state(state))],
            )
        }
    } else if code == "not_found" {
        words.t("guest.unknown").into()
    } else {
        reason
            .lines()
            .next()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && !s.contains("requestId")
                    && !s.contains("HTTP ")
                    && !s.starts_with(['{', '['])
                    && !s.contains("{\"")
            })
            .unwrap_or(words.t("cli.no_message"))
            .to_owned()
    };
    Issue {
        details: (text != raw).then(|| raw.to_owned()),
        text,
        repair,
        ..Default::default()
    }
}

impl Issue {
    /// Host actions return plain text. Keep the summary readable for direct callers.
    pub(super) fn into_error(self) -> String {
        match self.details {
            Some(raw) => format!("{}\n{raw}", self.text),
            None => self.text,
        }
    }

    pub(crate) fn refresh(&mut self, session: &Session) {
        if let Some(Action::Start(id)) = &self.goal
            && self
                .repair
                .as_ref()
                .is_none_or(|r| matches!(r, Repair::Boot(_)))
        {
            self.repair = session.boot_log(id).map(|_| Repair::Boot(id.clone()));
        }
    }
    pub(crate) fn resolved(&self, snapshot: &crate::host::Snapshot) -> bool {
        let find = |id: &str| snapshot.vms.iter().find(|v| v.id == id);
        match &self.goal {
            Some(Action::Start(id)) => find(id).is_some_and(|vm| vm.state == VmState::Running),
            Some(Action::Stop(id)) => {
                find(id).is_some_and(|vm| matches!(vm.state, VmState::Created | VmState::Stopped))
            }
            Some(Action::Delete(id)) => find(id).is_none(),
            Some(Action::StartService) => true,
            _ => false,
        }
    }
}

impl Session {
    pub(crate) fn service_needed(&self) -> bool {
        let unavailable =
            |raw: &str| matches!(explain(raw, self.words, None).repair, Some(Repair::Service));
        matches!(self.state(), Some(Err(crate::host::Trouble::Other(raw))) if unavailable(raw))
            || self
                .snapshot()
                .and_then(|s| s.folder_error.as_deref())
                .is_some_and(unavailable)
            || self.commands.runs.values().any(|run| {
                matches!(
                    self.command_issue(run).and_then(|i| i.repair),
                    Some(Repair::Service)
                )
            })
    }
    pub(crate) fn action_issue(&self, action: &Action, raw: &str) -> Issue {
        let vm = match action {
            Action::Start(id)
            | Action::Stop(id)
            | Action::Delete(id)
            | Action::Terminal { vm: id, .. }
            | Action::Connect { vm: id, .. }
            | Action::Disconnect { vm: id, .. }
            | Action::Resolve { vm: id, .. } => self.vm(id),
            Action::StartService | Action::Create(_) => None,
        };
        let name = match action {
            Action::Create(new) => &new.name,
            Action::StartService => self.words.t("group.service.name"),
            _ => vm.map_or_else(|| self.words.t("scene.all.sandbox"), |v| v.name.as_str()),
        };
        let label = self.words.t(match action {
            Action::Start(_) => label::TURN_ON,
            Action::Stop(_) => label::TURN_OFF,
            Action::Delete(_) => label::DELETE,
            Action::StartService => label::START_SERVICE,
            Action::Create(_) => label::CREATE,
            Action::Terminal { .. } => label::TERMINAL,
            Action::Connect { .. } => label::CONNECT,
            Action::Disconnect { .. } => label::DISCONNECT,
            Action::Resolve { .. } => label::RESOLVE,
        });
        let mut issue = if let Some((summary, detail)) = raw.split_once('\n')
            && matches!(
                action,
                Action::Start(_) | Action::Create(_) | Action::Terminal { .. }
            )
            && let startup =
                self.words
                    .startup_failure(name, matches!(action, Action::Create(_)), Some(detail))
            && startup.text == summary
        {
            startup
        } else {
            explain_service(raw, self.words, vm, true)
        };
        if let Some(reason) = issue
            .text
            .strip_prefix(name)
            .and_then(|text| text.strip_prefix(" · "))
        {
            issue.text = reason.to_owned();
        }
        issue.title = Some(
            self.words
                .fill("notice.failed", &[("name", name), ("action", label)]),
        );
        if matches!(
            action,
            Action::Start(_) | Action::Stop(_) | Action::Delete(_) | Action::StartService
        ) {
            issue.goal = Some(action.clone());
        }
        issue
    }

    pub(crate) fn command_issue(&self, run: &Run) -> Option<Issue> {
        let end = run.end.as_ref()?;
        if end.exit.success() || matches!(end.exit, crate::commands::Exit::Stopped) {
            return None;
        }
        let raw = match &end.exit {
            crate::commands::Exit::Failed(error) => error,
            _ => &run.output.text,
        };
        let service = raw.contains("HTTP ")
            || raw.contains("requestId")
            || raw.trim_start().starts_with('{')
            || raw.contains("unreachable:")
            || raw.contains("must be stopped")
            || crate::host::older_service(raw);
        if !service {
            return None;
        }
        let line = &run.line;
        let local = line.at == Default::default();
        let vm = line.vm.as_ref().filter(|_| local).and_then(|id| {
            let mut matches = self
                .snapshot()?
                .vms
                .iter()
                .filter(|vm| *id == vm.id || *id == vm.name);
            matches.next().filter(|_| matches.next().is_none())
        });
        let mut issue = explain(raw, self.words, vm);
        if let Some(cmd) = self
            .commands
            .catalog()
            .and_then(|cat| cat.command(&line.path))
        {
            issue.title = Some(cmd.name(self.words).to_owned());
        }
        if !local {
            issue.repair = None;
        }
        Some(issue)
    }
}

#[test]
fn an_unreadable_response_or_a_request_id_never_becomes_the_reason() {
    for raw in [
        r#"HTTP 500: {"error":"#,
        r#"{"requestId":"sample"}"#,
        "requestId: x",
    ] {
        assert_eq!(
            explain(raw, Words::EN, None).text,
            Words::EN.t("cli.no_message")
        );
    }
    let raw = r#"HTTP 404: {"error":{"code":"not_found"}}"#;
    assert_eq!(
        explain(raw, Words::EN, None).text,
        Words::EN.t("guest.unknown")
    );
    assert!(matches!(
        explain("unreachable: no host", Words::EN, None).repair,
        Some(Repair::Service)
    ));
    let vm = crate::mock::vm("1", "dev", "x", VmState::Running);
    assert!(
        matches!(explain("VM must be stopped",Words::EN,Some(&vm)).repair,Some(Repair::Stop(id)) if id=="1")
    );
}

#[test]
fn a_repair_only_offers_to_stop_the_selected_local_sandbox() {
    use crate::commands::Form;
    use crate::host::Host;
    use crate::session::Jobs;
    let catalog = crate::mock::Mock::sample().catalog().unwrap();
    for (path, field, value, remote, ambiguous, stop) in [
        ("vm create", "--name", "dev", false, false, false),
        ("vm logs", "<VM>", "1", false, false, true),
        ("vm logs", "<VM>", "1", true, false, false),
        ("vm logs", "<VM>", "1", false, true, false),
    ] {
        let host = std::sync::Arc::new(crate::mock::Mock::sample());
        if ambiguous {
            host.state.lock().unwrap().as_mut().unwrap().vms[1].name = "1".into();
        }
        *host.failure.lock().unwrap() = Some("VM must be stopped".into());
        let mut session = Session::new(host, Jobs::Inline, Words::EN);
        let _ = session.refresh();
        let mut form = Form::new(catalog.command(path).unwrap());
        form.set(field, value);
        if remote {
            form.set("--host", "elsewhere");
        }
        let _ = session.run(form.line());
        let run = session.commands.run(path).unwrap();
        let issue = session.command_issue(run).unwrap();
        assert_eq!(
            matches!(issue.repair, Some(Repair::Stop(id)) if id == "1"),
            stop,
            "{path} remote={remote} ambiguous={ambiguous}"
        );
    }
}

#[test]
fn a_failed_start_keeps_the_original_detail_in_the_action_notice() {
    use crate::{
        host::Host,
        mock::Mock,
        session::{Jobs, Msg},
    };
    let host = std::sync::Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.apply(Msg::Snapshot(host.snapshot()));
    let raw = "first line\nlast line";
    let startup = Words::EN.startup_failure("dev", false, Some(raw));
    let error = startup.clone().into_error();
    let issue = session.action_issue(&Action::Start("1".into()), &error);
    assert_eq!(issue.details.as_deref(), Some(raw));
    assert_eq!(issue.title.as_deref(), Some("dev · Turn on failed"));
    assert_eq!(issue.text, startup.text.strip_prefix("dev · ").unwrap());
}

#[test]
fn only_the_notice_title_names_the_sandbox_but_a_standalone_reason_agrees_in_korean() {
    use crate::session::Jobs;
    let mut session = Session::new(
        std::sync::Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::KO,
    );
    let _ = session.refresh();
    let vm = session.vm("1").unwrap();
    let raw = "VM must be stopped";
    let issued = session.action_issue(&Action::Stop(vm.id.clone()), raw);
    assert!(issued.title.unwrap().contains(&vm.name));
    assert_eq!(issued.text, "먼저 샌드박스를 끄세요.");
    assert_eq!(
        explain(raw, Words::KO, Some(vm)).text,
        "먼저 dev 샌드박스를 끄세요."
    );
    let raw = r#"HTTP 400: {"error":{"code":"invalid_state","fields":{"state":"starting"}}}"#;
    assert!(
        explain(raw, Words::KO, Some(vm))
            .text
            .starts_with("dev 샌드박스는")
    );
}
