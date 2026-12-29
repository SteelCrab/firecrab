use super::State;
use serde_json::{Value, json};

impl State {
    pub(super) fn ssh_view(&self) -> Value {
        let ssh = &self.session.ssh;
        let w = self.session.words;
        let message = |id: &str| ssh.issue(id).map(|key| w.t(key));
        let keys = ssh
            .data
            .keys
            .iter()
            .map(|k| {
                json!({
                    "id":k.path, "name":k.name,"on":k.on,"fingerprint":k.fingerprint,
                    "file":k.file,"tip":k.tooltip(w),"scope":k.scope(&ssh.data,w),"sandboxes":k.sandboxes,"public":k.public,"uid":k.id,
                    "kind":k.kind, "detail":k.detail(w),"usable":k.usable(),
                    "error":message(&k.path).map(str::to_owned).or_else(||k.problem.as_ref().map(|_| k.detail(w))),
                    "action": k.switch()
                })
            })
            .collect::<Vec<_>>();
        let vms = ssh.data.sandboxes.iter().map(|v| {
            let key = v.github.as_ref();
            let issue = key.filter(|_| v.running()).and_then(|k| k.issue());
            json!({
                "id": v.id, "name": v.name, "running": v.running(),
                "label":key.map(|k|k.label.as_deref().unwrap_or(w.t("ssh.github"))),
                "encrypted":key.is_some_and(|k|k.encrypted),
                "command": ssh.command(&v.id), "status": v.status(w),
                "account":key.filter(|k|k.connected()).and_then(|k|k.name.as_deref()),
                "public": key.map(|k| &k.public), "connected": key.is_some_and(|k| k.connected()),
                "error": message(&v.id).or_else(|| issue.map(|t| w.t(t)))
            })
        }).collect::<Vec<_>>();
        json!({"version":ssh.data.version,"revision":ssh.revision,"intro":ssh.data.intro(w),
            "suggested":ssh.data.suggested,"created":ssh.data.id,"inspected":ssh.data.inspected,"problem":ssh.error.as_ref().map(|(_,key)|w.t(key)),
            "keys":keys,"vms":vms,"config":crate::session::ssh::CONFIG_LINE,"notice":ssh.notice_text(w),
            "busy":ssh.busy.as_ref().map(|act|json!({"id":act.id(),"word":w.t(act.word())})),
            "error":message("new").or_else(||message("list"))})
    }
}

#[test]
fn only_a_key_offered_by_the_page_can_be_switched() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    use std::sync::Arc;
    let mut state = State::new(
        Arc::new(Mock::interactive()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    assert_eq!(state.view["ssh"]["keys"][0]["name"], "id_ed25519");
    state.session.ssh.data.keys[0].problem = Some("changed".into());
    assert_eq!(
        state.ssh_view()["keys"][0]["action"],
        json!({"op":"off","target":"id_ed25519"})
    );
    state.session.ssh.data.keys[0].problem = None;
    let task = |id: &str| {
        serde_json::from_value::<super::actions::Ask>(
            json!({"action":"ssh","task":{"op":"on","target":id}}),
        )
        .unwrap()
    };
    let state = std::sync::Mutex::new(state);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    assert!(task("/tmp/arbitrary.pub").run(&state, until).is_err());
    task("id_ed25519").run(&state, until).unwrap();
    assert_eq!(
        super::lock(&state).view["ssh"]["vms"][0]["command"],
        "ssh dev.firecrab"
    );
}

#[test]
fn the_page_shows_local_scopes_and_keeps_private_paths_in_tooltips() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    let mut state = State::new(
        std::sync::Arc::new(Mock::interactive()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    let key = &mut state.session.ssh.data.keys[0];
    key.on = true;
    key.identity = Some("/tmp/example/desk".into());
    key.sandboxes = Some(vec!["1".into()]);
    let view = state.ssh_view();
    assert_eq!(view["keys"][0]["scope"], "dev");
    assert!(
        view["keys"][0]["tip"]
            .as_str()
            .unwrap()
            .contains("/tmp/example/desk")
    );
    assert!(view["vms"][1]["command"].is_null());
}
