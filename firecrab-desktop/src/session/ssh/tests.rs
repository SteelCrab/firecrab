use super::*;
use crate::mock::Mock;
use crate::session::Jobs;
use std::sync::Arc;

#[test]
fn the_page_offers_only_listed_keys_and_running_sandboxes() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    assert!(!session.ssh.enabled());
    assert!(!session.ssh_act(Act::On("/unlisted.pub".into())));
    assert!(!session.ssh_act(Act::Make("2".into())));
    assert!(session.ssh_act(Act::On("id_ed25519".into())));
    assert!(session.ssh.enabled());
    assert_eq!(session.ssh.command("1").unwrap(), "ssh dev.firecrab");
    assert!(session.ssh_act(Act::Make("1".into())));
    assert!(session.ssh_act(Act::Check("1".into())));
    assert!(session.ssh.github("1").unwrap().connected());
    assert!(session.ssh_act(Act::Remove("1".into())));
    assert!(session.ssh.github("1").is_none());
    assert!(session.ssh_act(Act::Off("id_ed25519".into())));
    assert!(!session.ssh.enabled());
}

#[test]
fn search_finds_the_page_in_either_language() {
    let catalog = crate::commands::Catalog::default();
    for query in ["ssh", "key", "키", "GitHub", "git"] {
        assert!(
            catalog
                .results(Words::EN, query, &[])
                .iter()
                .any(|h| h.target == crate::commands::search::Target::Page("ssh"))
        );
    }
}

#[test]
fn a_new_sandbox_refreshes_the_local_list_once_without_trusting_a_remote_snapshot() {
    use crate::host::Host;
    let mock = Mock::sample();
    let snapshot = mock.snapshot().unwrap();
    let mut ssh = State::default();
    assert!(ssh.refresh_needed(&snapshot.vms));
    assert!(!ssh.refresh_needed(&snapshot.vms));
    let mut changed = snapshot.vms;
    changed[0].id = "another".into();
    assert!(ssh.refresh_needed(&changed));
    assert!(!ssh.refresh_needed(&changed));
    assert!(ssh.data.sandboxes.is_empty());
}

#[test]
fn a_changed_key_can_be_forgotten_without_accepting_the_new_file() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    session.ssh.data.keys[0].problem = Some("changed".into());
    assert!(!session.ssh_act(Act::On("id_ed25519".into())));
    assert!(session.ssh_act(Act::Off("id_ed25519".into())));
    assert!(!session.ssh.data.keys.iter().any(|k| k.name == "id_ed25519"));
}

#[cfg(unix)]
#[test]
fn making_an_existing_key_reads_the_public_record_before_refreshing_the_list() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("firecrab");
    crate::program::write_program(
        &path,
        r#"#!/bin/sh
case "$*" in
  "ssh-key --json github dev --new") echo '{"error":"exists"}'; exit 1 ;;
  "ssh-key --json github dev") touch "$0.read"; echo '{"github":{"public":"test"}}' ;;
  "ssh-key --json list") test -f "$0.read" && echo '{"keys":[],"added":false,"sandboxes":[{"id":"dev","name":"dev","state":"running","github":{"public":"test"}}]}' ;;
  *) exit 1 ;;
esac"#,
    );
    let cli = crate::cli::Cli::at(path);
    let data = run(&cli, &Act::Make("dev".into())).unwrap();
    assert_eq!(data.sandboxes[0].github.as_ref().unwrap().public, "test");
}

#[test]
fn progress_words_distinguish_loading_switching_off_and_deleting_a_key() {
    let ko = Words::KO;
    assert_eq!(ko.t(Act::Off("a".into()).word()), "끄는 중");
    assert_eq!(ko.t(Act::Remove("1".into()).word()), "지우는 중");
}

#[test]
fn guest_and_github_failures_explain_what_needs_attention() {
    for code in [
        "no_key",
        "github",
        "account",
        "retry",
        "ambiguous",
        "revoke",
        "remote",
        "off",
        "missing",
        "connect",
        "name",
        "disabled",
    ] {
        assert!(
            !matches!(problem(code), "ssh.failed" | "ssh.service"),
            "{code}"
        );
    }
    for code in ["hostkey", "auth"] {
        let key = Github {
            result: Some(code.into()),
            ..Github::default()
        };
        let message = key.issue().unwrap();
        assert_ne!(message, "ssh.network");
        assert_ne!(message, "ssh.denied");
    }
}

#[test]
fn switching_off_names_only_the_sandboxes_that_still_have_the_key() {
    let mut state = State {
        busy: Some(Act::Off("work".into())),
        ..Default::default()
    };
    state.finish(Reply(Ok(Data {
        pending: vec!["dev".into(), "web".into()],
        ..Default::default()
    })));
    let notice = state.notice_text(Words::EN).unwrap();
    assert!(notice.contains("dev, web"));
    assert!(notice.contains(Words::EN.t("ssh.off")));
    state.busy = Some(Act::Off("work".into()));
    state.finish(Reply(Ok(Data::default())));
    assert_eq!(
        state.notice_text(Words::EN).unwrap(),
        Words::EN.t("ssh.off")
    );
}
