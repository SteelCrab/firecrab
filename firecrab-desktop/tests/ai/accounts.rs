use firecrab_desktop::{ai::*, mock::Mock, words::Words};
use std::time::{Duration, Instant};

fn state(d: &mut Desk, vm: &str, p: Provider) -> Availability {
    let View::Ready(a) = d.agents(vm) else {
        panic!("accounts are still loading")
    };
    a.into_iter().find(|a| a.provider == p).unwrap().state
}

#[test]
fn sample_accounts_and_models_are_available_in_each_sandbox() {
    for words in [Words::EN, Words::KO] {
        let mut d = Mock::chats(words);
        for (p, version, model) in [
            (Provider::Codex, versions::CODEX, "GPT-6.3-Astra"),
            (Provider::Claude, versions::CLAUDE, "Opus 5.6"),
        ] {
            assert!(matches!(state(&mut d,"1",p),Availability::Ready(v) if v==version));
            assert!(
                matches!(d.models("1",p),View::Ready(m) if m.iter().any(|m|m.name==model && m.efforts.len()>=4))
            );
        }
        assert!(matches!(
            state(&mut d, "3", Provider::Codex),
            Availability::NoLogin
        ));
        assert!(matches!(
            state(&mut d, "3", Provider::Claude),
            Availability::Missing
        ));
        d.power("2", false);
        assert!(
            matches!(d.agents("2"),View::Ready(a) if a.len()==2 && a.iter().all(|a|a.known<std::time::SystemTime::now()))
        );
    }
}

#[test]
fn only_one_sample_provider_reports_limits() {
    let mut d = Mock::chats(Words::EN);
    let now = Instant::now();
    for n in 0..12 {
        d.frame(now + Duration::from_secs(n));
    }
    for h in d.chats("1").iter().chain(d.chats("3")) {
        let usage = d.shown(&h.chat).unwrap().usage.as_ref().unwrap();
        if h.provider == Provider::Claude {
            assert_eq!(usage.limits.len(), 2);
            assert!(
                usage
                    .limits
                    .iter()
                    .all(|l| l.resets.is_some() && l.minutes.is_some())
            );
        } else {
            assert!(usage.limits.is_empty() && usage.input.is_some() && usage.output.is_some());
        }
    }
}

#[test]
fn sample_login_waits_for_the_clock_and_then_reports_the_account() {
    let mut d = Mock::chats(Words::EN);
    let now = Instant::now();
    d.frame(now);
    let mut news = d.login("3", Provider::Codex);
    d.frame(now + Duration::from_secs(1));
    news.extend(d.news());
    assert!(news.iter().any(|n|matches!(n,News::Login{url,code,..} if url=="https://example.com/device" && code.as_deref()==Some("ABCD-1234"))));
    assert!(matches!(
        state(&mut d, "3", Provider::Codex),
        Availability::NoLogin
    ));
    d.frame(now + Duration::from_secs(10));
    assert!(
        d.news()
            .iter()
            .any(|n| matches!(n,News::LoggedIn{vm,provider:Provider::Codex} if vm=="3"))
    );
    assert!(matches!(
        state(&mut d, "3", Provider::Codex),
        Availability::Ready(_)
    ));
}

#[test]
fn a_failed_probe_keeps_the_previous_account_and_its_check_time() {
    let mut desk = Mock::chats(Words::EN);
    let View::Ready(before) = desk.agents("1") else {
        panic!()
    };
    let mut rows = before.clone();
    for row in &mut rows {
        row.known = std::time::SystemTime::UNIX_EPOCH;
        row.state = Availability::Unchecked;
        row.email = None;
    }
    desk.apply(Msg::Agents {
        vm: "1".into(),
        agents: rows,
    });
    assert!(desk.agents("1") == View::Ready(before));
}

#[test]
fn sample_install_reports_all_steps_and_finishes_without_signing_in() {
    let mut d = Mock::chats(Words::KO);
    let now = Instant::now();
    d.frame(now);
    let mut news = d.prepare("3", Provider::Claude);
    for n in 1..8 {
        d.frame(now + Duration::from_secs(n));
        news.extend(d.news());
    }
    for id in ["check", "download", "install"] {
        for expected in [StepState::Running, StepState::Done] {
            assert!(news.iter().any(
                |n| matches!(n,News::Prepared{step,..} if step.id==id && step.state==expected)
            ));
        }
        let step = news
            .iter()
            .find_map(|n| match n {
                News::Prepared { step, .. } if step.id == id && step.state == StepState::Done => {
                    Some(step)
                }
                _ => None,
            })
            .unwrap();
        let expected = match id {
            "check" => "Checking disk and memory",
            "download" => "Downloading the installer",
            _ => "Installing the program",
        };
        let line = view::line(step, Words::EN);
        assert_eq!(line.label, expected);
        assert!(line.took.is_some());
        let mut active = step.clone();
        active.state = StepState::Running;
        active.took = None;
        let progress = view::line_at(&active, active.at + Duration::from_secs(3), Words::KO);
        assert_eq!(progress.took.as_deref(), Some("3초"));
    }
    assert!(matches!(
        state(&mut d, "3", Provider::Claude),
        Availability::NoLogin
    ));
}

#[test]
fn sample_logout_waits_for_the_clock_and_clears_only_one_account() {
    let mut d = Mock::chats(Words::KO);
    let now = Instant::now();
    d.frame(now);
    d.logout("1", Provider::Claude);
    assert!(matches!(
        state(&mut d, "1", Provider::Claude),
        Availability::Ready(_)
    ));
    d.frame(now + Duration::from_secs(3));
    assert!(matches!(
        state(&mut d, "1", Provider::Claude),
        Availability::NoLogin
    ));
    assert!(matches!(
        state(&mut d, "1", Provider::Codex),
        Availability::Ready(_)
    ));
}

#[test]
fn a_login_change_invalidates_only_the_affected_account_before_rediscovery() {
    let mut d = Mock::chats(Words::EN);
    d.agents("3");
    d.apply(Msg::Notice(Box::new(News::LoggedIn {
        vm: "3".into(),
        provider: Provider::Codex,
    })));
    assert!(matches!(
        state(&mut d, "3", Provider::Codex),
        Availability::Unchecked
    ));
    assert!(matches!(
        state(&mut d, "3", Provider::Claude),
        Availability::Missing
    ));
    d.agents("1");
    d.apply(Msg::Recheck("1".into(), Provider::Claude));
    assert!(matches!(
        state(&mut d, "1", Provider::Claude),
        Availability::Unchecked
    ));
    assert!(matches!(
        state(&mut d, "1", Provider::Codex),
        Availability::Ready(_)
    ));
    assert!(
        matches!(d.agents("1"),View::Ready(rows) if rows.iter().find(|a| a.provider == Provider::Claude).unwrap().email.is_none())
    );
}

#[test]
fn a_second_install_keeps_the_running_steps_and_the_original_finish_time() {
    let mut d = Mock::chats(Words::EN);
    let now = Instant::now();
    d.frame(now);
    d.prepare("3", Provider::Claude);
    d.frame(now + Duration::from_secs(3));
    assert!(d.preparing("3", Provider::Claude));
    d.prepare("3", Provider::Claude);
    d.frame(now + Duration::from_secs(6));
    assert!(!d.preparing("3", Provider::Claude));
    assert!(matches!(
        state(&mut d, "3", Provider::Claude),
        Availability::NoLogin
    ));
}

#[test]
fn the_claude_list_names_each_version_and_shows_the_standard_model_once() {
    use serde_json::json;
    let rows = claude::models(&json!({"models":[
        {"value":"default","displayName":"Default (recommended)","resolvedModel":"claude-opus-5-6"},
        {"value":"fast","displayName":"Haiku","resolvedModel":"claude-3-5-haiku-20241022"},
        {"value":"opus","displayName":"Opus","resolvedModel":"claude-opus-5-6"},
        {"value":"long","displayName":"Opus (1M context)","resolvedModel":"us.anthropic.claude-opus-5-6[1m]"},
        {"value":"small","displayName":"Haiku 4.5","resolvedModel":"claude-haiku-4-5-20251001"},
        {"value":"odd","displayName":"Custom","resolvedModel":"other-v1"}
    ]}));
    assert_eq!(
        rows.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        [
            "Haiku 3.5",
            "Opus 5.6",
            "Opus 5.6 (1M context)",
            "Haiku 4.5",
            "Custom"
        ]
    );
    let only = claude::models(
        &json!({"models":[{"value":"default","displayName":"Default","resolvedModel":"claude-fable-5"}]}),
    );
    assert_eq!(only[0].name, "Fable 5");
    assert!(only[0].standard && rows[1].standard && !rows[0].standard);
}

#[test]
fn the_default_uses_the_agents_choice_even_when_it_is_second() {
    use serde_json::json;
    let rows = codex::models(&json!({"data":[
        {"id":"first","displayName":"First","isDefault":false},
        {"id":"second","displayName":"Second","isDefault":true,"supportedReasoningEfforts":[{"reasoningEffort":"high"}]}
    ]}));
    assert_eq!(view::model_name(&rows, None, Words::EN), "Default · Second");
    assert_eq!(Model::selected(&rows, None).unwrap().efforts, ["high"]);
    assert_eq!(view::model_name(&rows, Some("first"), Words::EN), "First");
    assert_eq!(
        view::model_name(&[], Some("claude-sonnet-5-6"), Words::EN),
        "Sonnet 5.6"
    );
}
