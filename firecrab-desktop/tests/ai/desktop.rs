use firecrab_desktop::ai::{self, AskState, Choice, Desk, EndOf, Item, NewChat, Preset, Provider};
use firecrab_desktop::mock::Mock;
use firecrab_desktop::session::inside::Guests;
use firecrab_desktop::session::{Jobs, Msg, News, Session};
use firecrab_desktop::settings::Store;
use firecrab_desktop::words::Words;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn a_session_keeps_a_deleted_sandbox_readable_and_closes_its_question() {
    for words in [Words::EN, Words::KO] {
        let host = Arc::new(Mock::sample());
        let mut session = Session::new(host.clone(), Jobs::Inline, words);
        let _ = session.refresh();
        session.attach_ai(Mock::chats(words));
        let now = Instant::now();
        let mut asks = 0;
        for n in 0..10 {
            let (_, news) = session.ai_frame(now + Duration::from_secs(n));
            asks += news
                .iter()
                .filter(|n| matches!(n, News::Ai(ai::News::AiAsks { .. })))
                .count();
        }
        assert_eq!(asks, 1);
        let desk = session.ai.as_mut().unwrap();
        assert_eq!(desk.chats("1").len(), 3);
        assert_eq!(desk.chats("3").len(), 2);
        assert_eq!(
            desk.chats("1")[0].title,
            words
                .t("ai.sample.page_prompt")
                .chars()
                .take(40)
                .collect::<String>()
        );
        assert!(matches!(
            desk.start("2", NewChat::new(Provider::Codex, "go"))
                .as_slice(),
            [ai::News::AiNeedsOn { .. }]
        ));
        let id = desk
            .chats("1")
            .iter()
            .find(|h| h.asks == 1)
            .unwrap()
            .chat
            .clone();
        let key = desk.shown(&id).unwrap().asks().next().unwrap().id.clone();
        host.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .vms
            .retain(|vm| vm.id != "1");
        let news = session.refresh();
        assert!(news.iter().any(|n| matches!(n, News::Ai(ai::News::AiEnded { chat, how: EndOf::Lost, .. }) if *chat == id)));
        let desk = session.ai.as_mut().unwrap();
        assert_eq!(desk.deleted().count(), 3);
        assert_eq!(desk.waiting(), 0);
        assert!(desk.answer(&id, &key, Choice::Always).is_empty());
        assert!(
            desk.shown(&id)
                .unwrap()
                .items
                .iter()
                .any(|item| matches!(item, Item::Ask(a) if a.state == AskState::Unanswered))
        );
        assert!(host.asked.lock().unwrap().is_empty());
    }
}

#[test]
fn the_session_forwards_chat_notices_once() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    assert!(!session.ai_frame(Instant::now()).0);
    session.attach_ai(Desk::sample(false));
    let news = session.apply(Msg::Ai(ai::Msg::Notice(Box::new(ai::News::AiNeedsOn {
        vm: "2".into(),
    }))));
    assert!(matches!(news.as_slice(), [News::Ai(ai::News::AiNeedsOn { vm })] if vm == "2"));
    assert!(session.ai_frame(Instant::now()).1.is_empty());
}

#[test]
fn sandbox_rules_share_the_settings_file_and_survive_changes_in_another_face() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("settings.json");
    let mut first = Store::at(file.clone());
    let mut second = Store::at(file.clone());
    first.set_ai_rights("1", Preset::LookOnly.rights());
    second.change(|settings| settings.guided = true);
    second.set_ai_rights("2", Preset::Approve.rights());
    let saved = Store::at(file.clone());
    assert!(saved.get().guided);
    assert_eq!(saved.ai().rights["1"], Preset::LookOnly.rights());
    assert_eq!(saved.ai().rights["2"], Preset::Approve.rights());
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(data["ai"]["rights"]["1"].is_array());
    assert!(Desk::desktop(Store::sample(), "window", Guests::sample()).is_err());
}

#[test]
fn a_running_desk_receives_the_other_faces_table_without_reopening_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("custom.json");
    let mut desk = Desk::desktop(Store::at(file.clone()), "one", Guests::sample()).unwrap();
    let mut other = Store::at(file);
    other.set_ai_rights("dev", Preset::LookOnly.rights());
    let start = Instant::now();
    while !desk
        .news()
        .iter()
        .any(|n| matches!(n,ai::News::AiRights{vm,..} if vm=="dev"))
    {
        desk.frame(Instant::now());
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(desk.rights("dev"), Preset::LookOnly.rights());
}

#[test]
fn holding_a_sandbox_uses_the_same_words_in_korean() {
    assert_eq!(Words::KO.t("ai.hold.return"), "에이전트가 다시 조작합니다.");
    assert_eq!(
        Words::KO.t("ai.hold.blocked"),
        "이 샌드박스를 직접 조작하고 있어서 에이전트가 시작할 수 없습니다."
    );
    for words in [Words::KO, Words::EN] {
        assert!(
            words
                .t("ai.login.terminal")
                .contains(ai::versions::CODEX_LOGIN)
        );
        assert!(ai::Note::Exited(Some(7)).words(words).contains('7'));
        assert_ne!(ai::Note::Lost.words(words), ai::Note::Off.words(words));
        assert!(ai::Note::Older(14).words(words).contains("14"));
    }
}
