use super::*;
use firecrab_desktop::ai::{self, Provider};

fn accounts(mock: Mock) -> Window {
    let (_, mut h) = in_language(mock, false);
    h.resize(1000., 1780.);
    h.click_id(Id::of(("ai", "ai.accounts")));
    h
}

fn off(provider: Provider) -> Id {
    Id::of(("accounts-off", provider))
}

fn count(h: &Window, name: &str, value: &str) -> bool {
    h.texts()
        .windows(2)
        .any(|pair| pair[0] == name && pair[1] == value)
}

#[test]
fn each_provider_remembers_whether_its_stopped_sandboxes_are_open() {
    let mut h = accounts(sample(|s| {
        s.vms[2].state = VmState::Stopped;
        s.vms.swap(0, 1);
        for i in 4..=8 {
            s.vms
                .push(vm(&i.to_string(), "inactive", "ubuntu", VmState::Stopped));
        }
    }));
    let title = Words::EN.t("manage.off");
    let codex = off(Provider::Codex);
    let claude = off(Provider::Claude);
    assert!(count(&h, title, "7"));
    assert_eq!(h.texts().iter().filter(|s| *s == title).count(), 2);
    assert!(count(&h, "Codex", "1"));
    assert!(count(&h, "Claude", "1"));
    let closed = h.hitbox(claude).unwrap().y;
    let first = h.hitbox(codex).unwrap().y;
    assert!(
        h.hitbox(Id::of(("account", "1", Provider::Codex)))
            .unwrap()
            .y
            < first
    );
    h.click_id(codex);
    assert!(h.hitbox(claude).unwrap().y > closed);
    assert!(!h.shows(Words::EN.t("guest.checking")));
    h.click_id(Id::of(("ai", "ai.scope")));
    h.click_id(Id::of(("ai", "ai.accounts")));
    assert!(h.hitbox(claude).unwrap().y > closed);
    h.click_id(claude);
    h.click_id(codex);
    assert_eq!(h.hitbox(claude).unwrap().y, closed);
    assert!(count(&h, title, "7"));
    let n = h
        .texts()
        .iter()
        .filter(|s| s.as_str() == "inactive")
        .count();
    h.click_id(claude);
    assert_eq!(
        n,
        h.texts()
            .iter()
            .filter(|s| s.as_str() == "inactive")
            .count()
            + 5
    );
}

#[test]
fn both_groups_start_open_without_a_zero_count_when_every_sandbox_is_off() {
    let mut h = accounts(sample(|s| {
        for vm in &mut s.vms {
            vm.state = VmState::Stopped;
        }
    }));
    let title = Words::EN.t("manage.off");
    assert!(count(&h, title, "3"));
    let occurrences = |h: &Window| h.texts().iter().filter(|s| s.as_str() == "legacy").count();
    let open = occurrences(&h);
    assert!(!count(&h, "Codex", "0") && !count(&h, "Claude", "0"));
    assert!(!h.shows(Words::EN.t("guest.checking")));
    h.click_id(off(Provider::Claude));
    assert_eq!(occurrences(&h) + 1, open);
    h.click_id(off(Provider::Codex));
    assert_eq!(occurrences(&h) + 2, open);
}

#[test]
fn providers_count_signed_in_sandboxes_instead_of_running_sandboxes() {
    let mut h = accounts(sample(|s| {
        for vm in &mut s.vms {
            vm.state = VmState::Running;
        }
    }));
    assert!(!h.shows(Words::EN.t("manage.off")));
    assert!(count(&h, "Claude", "2"));
    assert!(count(&h, "Codex", "2"));
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "3".into(),
        agents: vec![
            agent(Provider::Claude, ai::Availability::Ready("1".into())),
            agent(Provider::Codex, ai::Availability::NoLogin),
        ],
    }));
    assert!(count(&h, "Claude", "3"));
    assert!(count(&h, "Codex", "2"));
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
fn an_installer_shows_the_source_and_terms_before_it_runs() {
    let mut h = accounts(Mock::sample());
    let p = Provider::Claude;
    let info = ai::setup::install(p).unwrap();
    h.click_id(Id::of(("setup", "3", p)).with("ai.install"));
    assert!(h.shows(info.host));
    assert!(h.shows(info.terms));
    assert!(h.shows(info.version));
    assert!(h.shows(info.size));
    assert!(!h.shows(info.url));
    h.click_id(Id::of("agent-source"));
    assert!(h.shows(info.url));
    h.click_id(Id::of("cancel"));
    assert!(
        h.hitbox(Id::of(("setup", "3", p)).with("ai.install"))
            .is_some()
    );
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

#[test]
fn stopped_sandboxes_show_only_the_last_known_check_when_available() {
    let mut h = accounts(Mock::sample());
    let p = Provider::Claude;
    h.click_id(off(p));
    assert!(h.texts().iter().any(|s| s == Words::EN.t(ai::AGENT_OFF)));
    report(&mut h, "2", ai::Availability::Ready("older-version".into()));
    let checked = Words::EN
        .t("ai.accounts.off")
        .split("{time}")
        .next()
        .unwrap();
    assert!(h.shows(checked));
    assert!(!h.shows("older-version"));
    assert!(h.hitbox(Id::of(("agent-on", "2", p))).is_none());
    assert!(h.hitbox(Id::of(("account", "2", p))).is_none());
    assert!(count(&h, "Claude", "1"));
}

#[test]
fn an_unchecked_program_offers_a_retry_in_accounts_and_in_new_chats() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1250.);
    report(&mut h, "3", ai::Availability::Unchecked);
    h.click_id(Id::of(("ai", "ai.accounts")));
    let id = Id::of(("setup", "3", Provider::Claude));
    for i in 0..2 {
        if i == 1 {
            h.click_id(Id::of(("vm", "3")));
            h.press_key(KeyPress::shortcut('j'));
        }
        assert!(h.shows(Words::EN.t("ai.accounts.unchecked")));
        assert!(h.hitbox(id.with("ai.login")).is_none());
        assert!(h.hitbox(id.with("ai.install")).is_none());
        h.click_id(id.with(ai::AGENT_RETRY));
    }
}

#[test]
fn setup_shows_the_shared_label_and_elapsed_time_before_the_next_step() {
    let mut h = accounts(Mock::sample());
    let mut step = ai::Step::new("download", ai::What::Setup(ai::SetupPhase::Download));
    step.took = Some(std::time::Duration::from_secs(34));
    step.state = ai::StepState::Done;
    let line = ai::view::line(&step, Words::EN);
    let p = Provider::Claude;
    h.message(Msg::Ai(ai::Msg::Notice(Box::new(ai::News::Prepared {
        vm: "3".into(),
        provider: p,
        step,
    }))));
    assert!(h.shows(&line.label));
    assert!(h.shows(&line.took.unwrap()));
    assert!(h.shows(Words::EN.t("guest.installing")));
    assert!(!h.shows(Words::EN.t("ai.accounts.missing")));
    let id = Id::of(("setup", "3", p));
    assert!(h.hitbox(id.with("ai.install")).is_none());
    h.click_id(id.with("cancel"));
    assert!(h.hitbox(id.with("ai.install")).is_some());
}

#[test]
fn the_update_offer_cannot_be_accepted_after_the_sandbox_turns_off() {
    let mock = Mock::sample();
    let mut snapshot = mock.snapshot().unwrap();
    let mut h = accounts(mock);
    let menu = Id::of(("account", "1", Provider::Codex));
    choose(&mut h, menu, menu.with("update"));
    assert!(h.hitbox(Id::of("confirm")).is_some());
    snapshot.vms[0].state = VmState::Stopped;
    h.message(Msg::Snapshot(Ok(snapshot)));
    assert!(h.hitbox(Id::of("confirm")).is_none());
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
fn the_last_check_reads_just_now_during_the_first_minute() {
    let mut h = accounts(Mock::sample());
    h.click_id(off(Provider::Claude));
    let mut row = agent(Provider::Claude, ai::Availability::NoLogin);
    row.known = std::time::SystemTime::now() - std::time::Duration::from_secs(30);
    h.message(Msg::Ai(ai::Msg::Agents {
        vm: "2".into(),
        agents: vec![row],
    }));
    assert!(h.shows(Words::EN.t("ai.accounts.just_now")));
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

fn step_in_progress() -> Window {
    let mut h = accounts(Mock::sample());
    let mut step = ai::Step::new("download", ai::What::Setup(ai::SetupPhase::Download));
    step.at = std::time::SystemTime::now();
    h.message(Msg::Ai(ai::Msg::Notice(Box::new(ai::News::Prepared {
        vm: "3".into(),
        provider: Provider::Claude,
        step,
    }))));
    h
}

#[test]
fn an_installation_has_a_ring_and_uses_the_normal_text_colour() {
    let h = step_in_progress();
    let draw = |label: &str| {
        h.scene()
            .layers
            .iter()
            .flat_map(|layer| &layer.texts)
            .rfind(|t| t.layout.text() == label)
            .unwrap()
    };
    let status = draw(Words::EN.t("guest.installing"));
    assert!(status.color == draw("web-test").color);
    let y = status.y + status.layout.height * 0.5;
    let dots = h
        .scene()
        .layers
        .iter()
        .flat_map(|layer| &layer.quads)
        .filter(|q| {
            q.rect.w < 3. && (q.rect.y - y).abs() < 10. && (q.rect.x - status.x).abs() < 24.
        })
        .count();
    assert!(dots >= 8);
}

#[test]
fn flat_actions_line_up_with_the_words_above_them() {
    let mut h = step_in_progress();
    let aligned = |h: &Window, action: &str, above: &str| {
        let x = |label: &str| {
            h.scene()
                .layers
                .iter()
                .flat_map(|layer| &layer.texts)
                .rfind(|t| t.layout.text().contains(label))
                .unwrap()
                .x
        };
        (x(action) - x(above)).abs() < 1.
    };
    assert!(aligned(
        &h,
        Words::EN.t("word.cancel"),
        Words::EN.t("ai.install.download")
    ));
    h.click_id(Id::of(("setup", "3", Provider::Claude)).with("cancel"));
    h.click_id(Id::of(("setup", "3", Provider::Claude)).with("ai.install"));
    assert!(aligned(
        &h,
        Words::EN.t("word.more"),
        ai::setup::install(Provider::Claude).unwrap().terms
    ));
}
