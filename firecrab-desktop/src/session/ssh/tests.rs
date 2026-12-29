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

#[test]
fn a_key_opens_only_its_selected_sandboxes_and_never_enables_itself() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    let mut change = Change::new(Op::Create, "");
    change.name = "Desk".into();
    assert!(session.ssh_act(change.action()));
    let key = session.ssh.data.keys.last().unwrap();
    assert!(!key.on);
    let path = key.path.clone();
    let mut scope = Change::new(Op::Scope, &path);
    scope.all = false;
    assert!(!session.ssh_act(scope.clone().action()));
    scope.sandboxes.push("1".into());
    assert!(session.ssh_act(scope.action()));
    assert!(!session.ssh.enabled());
    assert!(session.ssh_act(Act::On(path)));
    assert!(session.ssh.command("1").is_some());
    assert!(session.ssh.command("3").is_none());
}

#[test]
fn secret_inputs_never_appear_in_arguments_or_serialized_tasks() {
    let mut change = Change::new(Op::Create, "");
    change.name = "-home".into();
    change.passphrase = "sample-only".into();
    let task = change.action();
    assert!(task.args().contains(&"--passphrase-stdin".to_string()));
    assert!(!task.args().join(" ").contains("sample-only"));
    assert!(
        !serde_json::to_string(&task)
            .unwrap()
            .contains("sample-only")
    );
    assert!(!format!("{task:?}").contains("sample-only"));
}

#[test]
fn previewing_a_name_keeps_the_original_list_and_never_adds_a_key() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    let count = session.ssh.data.keys.len();
    let mut edit = Change::new(Op::Suggest, "");
    edit.file = "~/.ssh/project.pub".into();
    assert!(session.ssh_act(edit.action()));
    assert_eq!(session.ssh.data.suggested.as_deref(), Some("project"));
    assert_eq!(session.ssh.data.keys.len(), count);
    assert!(!session.ssh.enabled());
}

#[test]
fn an_oversized_public_key_is_rejected_before_writing_to_the_command() {
    let data = Data {
        version: 2,
        ..Data::default()
    };
    let mut change = Change::new(Op::Paste, "");
    change.name = "Work".into();
    change.public = "a".repeat(16385);
    assert_eq!(change.validate(&data), Err("ssh.invalid"));
}

#[test]
fn removing_a_sample_key_does_not_reuse_the_id_of_another_key() {
    let mut data = Data::default();
    let mut add = Change::new(Op::Create, "");
    for name in ["Desk", "Work"] {
        add.name = name.into();
        add.example(&mut data);
    }
    Change::new(Op::Forget, &data.keys[0].path).example(&mut data);
    add.name = "Project".into();
    add.example(&mut data);
    assert_ne!(data.keys[0].id, data.keys[1].id);
}

#[test]
fn editing_a_key_reports_the_operation_in_progress() {
    for (mode, word) in [
        (Op::Create, "sandbox.creating_short"),
        (Op::Generate, "sandbox.creating_short"),
        (Op::Rename, "edit.saving"),
        (Op::Label, "edit.saving"),
        (Op::Scope, "edit.saving"),
        (Op::Forget, "ssh.forgetting"),
        (Op::Inspect, "guest.checking"),
        (Op::Suggest, "guest.checking"),
        (Op::Import, "word.loading"),
        (Op::Paste, "word.loading"),
        (Op::Connect, "word.loading"),
    ] {
        assert_eq!(Change::new(mode, "").action().word(), word, "{mode:?}");
    }
}

#[test]
fn a_scope_error_explains_the_required_selection() {
    assert_eq!(problem("scope"), "ssh.scope_error");
    assert_eq!(
        Words::KO.t(problem("scope")),
        "샌드박스를 하나 이상 고르세요."
    );
}

#[test]
fn rejected_edits_explain_the_input_or_state_that_prevented_submission() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    let mut change = Change::new(Op::Create, "");
    change.name = "Desk".into();
    change.passphrase = "한".repeat(342);
    assert!(!session.ssh_act(change.action()));
    assert_eq!(session.ssh.issue("new"), Some("ssh.pass_limit"));
    let mut change = Change::new(Op::Paste, "");
    change.name = "Desk".into();
    change.public = "a".repeat(16385);
    assert!(!session.ssh_act(change.action()));
    assert_eq!(session.ssh.issue("new"), Some("ssh.invalid"));
    let mut change = Change::new(Op::Rename, "work");
    change.name = "x".repeat(61);
    assert!(!session.ssh_act(change.action()));
    assert_eq!(session.ssh.issue("work"), Some("ssh.name_error"));
    let mut change = Change::new(Op::Generate, "2");
    change.name = "vm".into();
    assert!(!session.ssh_act(change.action()));
    assert_eq!(session.ssh.issue("2"), Some("web.changed"));
    session.ssh.busy = Some(Act::List);
    let mut change = Change::new(Op::Create, "");
    change.name = "Work".into();
    assert!(!session.ssh_act(change.action()));
    assert_eq!(session.ssh.issue("new"), Some("web.changed"));
}

#[test]
fn importing_an_existing_key_selects_its_row_without_switching_it_off() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    session.sample = true;
    let _ = session.refresh();
    assert!(session.ssh_act(Act::On("work".into())));
    let mut import = Change::new(Op::Import, "");
    import.file = "~/.ssh/work.pub".into();
    import.name = "Other".into();
    assert!(session.ssh_act(import.action()));
    assert_eq!(session.ssh.data.keys.len(), 2);
    assert_eq!(session.ssh.data.id.as_deref(), Some("work"));
    assert!(session.ssh.enabled());
    assert_eq!(session.ssh.notice, Some("ssh.already_listed"));
}

#[test]
fn removing_an_imported_github_key_only_mentions_the_sandbox() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::KO);
    session.sample = true;
    let _ = session.refresh();
    let mut import = Change::new(Op::Connect, "1");
    import.name = "Work".into();
    import.file = "office".into();
    import.confirmed = true;
    assert!(session.ssh_act(import.action()));
    assert!(session.ssh_act(Act::Remove("1".into())));
    assert_eq!(
        session.ssh.notice_text(Words::KO).as_deref(),
        Some("샌드박스에서만 지웠습니다.")
    );
    assert!(session.ssh_act(Act::Make("1".into())));
    assert!(session.ssh_act(Act::Remove("1".into())));
    assert_ne!(session.ssh.notice, Some("ssh.sandbox_only"));
}

#[cfg(unix)]
#[test]
fn a_missing_guest_key_refreshes_the_stale_row_after_removal() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("firecrab");
    crate::program::write_program(
        &path,
        r#"#!/bin/sh
case "$*" in
  "ssh-key --json github dev --remove") echo '{"error":"no_key"}'; exit 1 ;;
  "ssh-key --json list") echo '{"keys":[],"added":false,"sandboxes":[{"id":"dev","name":"dev","state":"running","github":null}]}' ;;
  *) exit 1 ;;
esac"#,
    );
    let cli = crate::cli::Cli::at(path);
    let data = run(&cli, &Act::Remove("dev".into())).unwrap();
    assert!(data.sandboxes[0].github.is_none());
}

#[test]
fn the_new_key_preview_uses_the_portable_file_name() {
    for (name, file) in [
        ("work/github", "work-github"),
        ("Office: key", "Office--key"),
        ("known_hosts", "known_hosts-2"),
        ("CON", "CON-2"),
    ] {
        let mut data = Data::default();
        let mut add = Change::new(Op::Create, "");
        add.name = name.into();
        add.example(&mut data);
        assert_eq!(data.keys[0].file, file);
        assert_eq!(data.keys[0].name, name);
    }
}
