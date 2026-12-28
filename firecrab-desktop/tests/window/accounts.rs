use super::*;
use firecrab_desktop::ai::{self, Provider};

fn accounts(mock: Mock) -> Window {
    let (_, mut h) = in_language(mock, false);
    h.resize(1000., 1780.);
    h.click_id(Id::of(("ai", "ai.accounts")));
    h
}

fn agent(provider: Provider, state: ai::Availability) -> ai::Agent {
    ai::Agent {
        provider,
        known: std::time::UNIX_EPOCH,
        state,
        email: None,
        path: None,
    }
}

fn report(h: &mut Window, vm: &str, state: ai::Availability) {
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: vm.into(),
        agents: [Provider::Codex, Provider::Claude]
            .into_iter()
            .map(|provider| agent(provider, state.clone()))
            .collect(),
    }));
}

fn pick(h: &mut Window, index: usize) {
    let id = Id::of("provider-sandbox");
    h.click_id(id);
    h.click_id(id.with(("item", index)));
}
fn open(h: &mut Window, vm: &str, p: Provider) -> Id {
    h.click_id(Id::of(("account", vm, p)));
    Id::of(("setup", vm, p))
}

#[test]
fn the_ten_main_providers_use_one_grid_and_the_remaining_eight_expand_together() {
    let mut h = accounts(Mock::sample());
    let row = |h: &Window, p| h.hitbox(Id::of(("account", "1", p)));
    let first = row(&h, Provider::Codex).unwrap();
    for (i, p) in Provider::ALL.into_iter().enumerate() {
        if i < 10 {
            let at = row(&h, p).unwrap();
            assert_eq!(at.x, first.x);
            assert_eq!(at.h, 52.);
            assert_eq!(at.y - first.y, 52. * (i + usize::from(i > 0)) as f32);
        } else {
            assert!(row(&h, p).is_none());
        }
    }
    h.click_id(Id::of("more-providers"));
    for p in Provider::ALL {
        assert!(row(&h, p).is_some())
    }
    h.click_id(Id::of("more-providers"));
    assert!(row(&h, Provider::Kimi).is_none());
}

#[test]
fn a_search_finds_an_extra_provider_without_expanding_the_catalog() {
    let mut h = accounts(Mock::sample());
    h.click_id(Id::of("provider-search"));
    h.press_key(KeyPress::char("router"));
    assert!(h.shows("OpenRouter"));
    assert!(!h.shows("GitHub Copilot"));
    assert!(h.hitbox(Id::of("more-providers")).is_none());
}

#[test]
fn only_the_selected_sandbox_shows_its_accounts_and_sign_in_methods() {
    let mut h = accounts(Mock::sample());
    assert!(h.shows("me@example.com"));
    pick(&mut h, 1);
    assert!(!h.shows("me@example.com"));
    let row = open(&mut h, "3", Provider::Codex);
    assert!(h.hitbox(row.with("ai.login_browser")).is_some());
    assert!(h.hitbox(row.with("ai.install")).is_none());
    let row = open(&mut h, "3", Provider::Claude);
    assert!(h.hitbox(row.with("ai.install")).is_some());
    assert!(h.hitbox(row.with("ai.login")).is_none());
}

#[test]
fn new_accounts_show_above_the_uninstalled_programs_and_stay_separate() {
    let mut h = accounts(Mock::sample());
    let p = Provider::DeepSeek;
    let q = p.numbered(2).unwrap();
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "1".into(),
        agents: vec![
            agent(p, ai::Availability::Ready("1".into())),
            agent(q, ai::Availability::Ready("1".into())),
        ],
    }));
    let row = |p| h.hitbox(Id::of(("account", "1", p))).unwrap();
    assert!(row(p).y < row(q).y && row(q).y < row(Provider::Codex).y);
    assert!(h.shows("#1") && h.shows("#2"));
    let add = h.hitbox(Id::of(("setup", "1", p)).with("another")).unwrap();
    for provider in [p, q] {
        let more = Id::of(("account", "1", provider)).with("more");
        let menu = h.hitbox(more).unwrap();
        assert_eq!(menu.x, add.x);
        assert_eq!(row(provider).x, row(Provider::Codex).x);
    }
    let second = Id::of(("account", "1", q));
    h.click_id(second.with("more"));
    h.click_id(second.with("details"));
    assert!(h.hitbox(Id::of(("setup", "1", q)).with("logout")).is_some());
    assert!(h.hitbox(Id::of(("setup", "1", p)).with("logout")).is_none());
}

#[test]
fn a_stopped_sandbox_never_offers_installation_or_sign_in() {
    let mut h = accounts(Mock::sample());
    pick(&mut h, 2);
    for p in [Provider::Claude, Provider::Codex] {
        let id = Id::of(("setup", "2", p));
        assert!(h.hitbox(id.with("ai.install")).is_none());
        assert!(h.hitbox(id.with("ai.login_browser")).is_none());
    }
    assert!(!h.shows("me@example.com"));
}

#[test]
fn the_last_known_check_belongs_to_the_account_in_the_selected_sandbox() {
    let mut h = accounts(Mock::sample());
    let mut row = agent(Provider::Claude, ai::Availability::NoLogin);
    row.known = std::time::SystemTime::now() - std::time::Duration::from_secs(30);
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "2".into(),
        agents: vec![row],
    }));
    assert!(!h.shows(Words::EN.t("ai.accounts.just_now")));
    pick(&mut h, 2);
    assert!(h.shows(Words::EN.t("ai.accounts.just_now")));
}

#[test]
fn an_unchecked_program_offers_sign_in_and_retry_in_accounts_and_new_chats() {
    let mut h = accounts(Mock::sample());
    report(&mut h, "3", ai::Availability::Unchecked);
    pick(&mut h, 1);
    for (p, login) in [
        (Provider::Codex, "ai.login_browser"),
        (Provider::Claude, "ai.login"),
    ] {
        let id = open(&mut h, "3", p);
        assert!(h.hitbox(id.with(login)).is_some());
        assert!(h.hitbox(id.with("ai.install")).is_none());
        assert!(h.hitbox(id.with(ai::AGENT_RETRY)).is_some());
    }
    h.click_id(Id::of(("vm", "3")));
    h.press_key(KeyPress::shortcut('j'));
    let id = Id::of(("setup", "3", Provider::Claude));
    assert!(h.hitbox(id.with("ai.login")).is_some());
    assert!(h.hitbox(id.with(ai::AGENT_RETRY)).is_some());
}

#[test]
fn installation_progress_can_be_cancelled_from_the_expanded_row() {
    let mut h = accounts(Mock::sample());
    pick(&mut h, 1);
    let id = open(&mut h, "3", Provider::Claude);
    let step = ai::Step::new("download", ai::What::Setup(ai::SetupPhase::Download));
    h.message(Msg::Ai(ai::Msg::Notice(Box::new(ai::News::Prepared {
        vm: "3".into(),
        provider: Provider::Claude,
        step,
    }))));
    assert!(h.hitbox(id.with("ai.install")).is_none());
    h.click_id(id.with("cancel"));
    assert!(h.hitbox(id.with("ai.install")).is_some());
}

#[test]
fn installation_is_unavailable_as_soon_as_the_sandbox_stops() {
    let mock = Mock::sample();
    let mut snapshot = mock.snapshot().unwrap();
    let mut h = accounts(mock);
    let id = open(&mut h, "1", Provider::Grok);
    assert!(h.hitbox(id.with("ai.install")).is_some());
    snapshot.vms[0].state = VmState::Stopped;
    h.message(Msg::Snapshot(Ok(snapshot)));
    assert!(h.hitbox(id.with("ai.install")).is_none());
}

#[test]
fn the_key_field_never_draws_the_entered_text() {
    let mut h = accounts(Mock::sample());
    report(&mut h, "1", ai::Availability::NoLogin);
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "1".into(),
        agents: vec![agent(Provider::MiniMax, ai::Availability::NoLogin)],
    }));
    open(&mut h, "1", Provider::MiniMax);
    let id = Id::of(("credential", "1", Provider::MiniMax));
    assert!(h.shows("Global") && h.shows("China") && h.shows("Plan"));
    h.click_id(id);
    h.press_key(KeyPress::char("example"));
    assert!(!h.shows("example"));
    assert!(h.hitbox(id.with("send")).is_some());
}

#[test]
fn the_permission_picker_puts_running_sandboxes_first_and_chooses_the_right_one() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("ai", "ai.scope")));
    let pick = Id::of("scope-sandbox");
    for (i, name) in [(1usize, "web-test"), (2, "legacy"), (0, "dev")] {
        h.click_id(pick);
        h.click_id(pick.with(("item", i)));
        assert!(h.shows(&Words::EN.fill("ai.change_scope", &[("vm", name)])));
    }
}

#[test]
fn a_new_chat_waits_for_confirmation_before_installing_in_its_sandbox() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1000.);
    h.click_id(Id::of(("vm", "3")));
    h.press_key(KeyPress::shortcut('j'));
    let p = Provider::Claude;
    let info = ai::setup::install(p).unwrap();
    let id = Id::of(("setup", "3", p));
    assert!(h.shows(info.host));
    assert!(!h.shows(info.url));
    h.click_id(id.with("ai.install"));
    assert!(h.shows(info.terms));
    assert!(h.shows("web-test"));
    h.click_id(Id::of("confirm"));
    assert!(h.hitbox(id.with("cancel")).is_some());
    let now = std::time::Instant::now();
    for i in 0..=7 {
        h.view_mut()
            .app
            .advance_chats(now + std::time::Duration::from_secs(i));
    }
    h.repaint();
    assert!(h.hitbox(id.with("ai.login")).is_some());
    assert!(h.hitbox(id.with("ai.install")).is_none());
}

#[test]
fn the_narrow_sample_marker_sits_on_the_tab_baseline() {
    for korean in [false, true] {
        let (_, mut h) = in_language(Mock::sample(), korean);
        h.resize(735., 760.);
        let baseline = |name: &str| {
            let t = h
                .scene()
                .layers
                .iter()
                .flat_map(|l| &l.texts)
                .find(|t| t.y < 44. && t.layout.text() == name)
                .unwrap();
            t.y + t.layout.baseline
        };
        assert!((baseline(if korean { "예시" } else { "Sample" }) - baseline("dev")).abs() < 0.5);
    }
}

#[test]
fn a_failed_model_list_offers_retry_in_the_signed_in_row() {
    let mut h = accounts(Mock::sample());
    let p = Provider::Codex;
    h.message(Msg::Ai(ai::Msg::Fault {
        vm: "1".into(),
        provider: Some(p),
        message: String::new(),
    }));
    let row = open(&mut h, "1", p);
    assert!(h.shows("Models could not be read"));
    assert!(h.hitbox(row.with("models-retry")).is_some());
    h.click_id(row.with("models-retry"));
    assert!(!h.shows("Models could not be read"));
}

#[test]
fn a_pasted_code_hides_the_field_until_the_same_program_asks_again() {
    let mut h = accounts(Mock::sample());
    let p = Provider::Antigravity;
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "1".into(),
        agents: vec![agent(p, ai::Availability::NoLogin)],
    }));
    let row = open(&mut h, "1", p);
    let prompt = || {
        Msg::Ai(ai::Msg::Notice(Box::new(ai::News::Login {
            vm: "1".into(),
            provider: p,
            url: "https://example.invalid/".into(),
            code: None,
        })))
    };
    let input = Id::of(("credential", "1", p));
    for (attempt, text) in ["first", "second"].into_iter().enumerate() {
        h.message(prompt());
        h.repaint();
        assert_eq!(h.shows("The code does not fit."), attempt > 0);
        assert!(h.shows("OK"));
        h.click_id(input);
        h.press_key(KeyPress::char(text));
        h.click_id(input.with("send"));
        h.repaint();
        assert!(h.hitbox(input).is_none());
        assert!(h.hitbox(row.with("cancel")).is_some());
    }
}
