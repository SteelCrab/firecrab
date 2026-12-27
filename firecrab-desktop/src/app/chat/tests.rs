use super::*;
use crate::ai::{History, Index, Item, NewChat, Shown};
use crate::mock::Mock;
use podbag_ui::{KeyPress, testing::Harness, ui::UiView};

type Window = Harness<UiView<Desktop>>;

/// A finished chat in sandbox `1`, open in the column, while the person holds its screen.
fn held(words: Words, width: f32) -> (Window, ChatId) {
    let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, words);
    let mut h = Harness::new(UiView::new(app), width, 760.);
    let chat = ChatId::try_from("SampleChatWindow".to_owned()).unwrap();
    let new = NewChat::new(Provider::Claude, "Screen");
    let head = Head::new("1", chat.clone(), &new, SystemTime::UNIX_EPOCH);
    let shown = Shown::default();
    let mut index = Index::default();
    index.add(History {
        head: head.clone(),
        shown: shown.clone(),
    });
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(History { head, shown }))));
    h.click_id(Id::of(("conversation", &chat)));
    h.view_mut()
        .app
        .session
        .ai
        .as_mut()
        .unwrap()
        .screens
        .take("1");
    frame(&mut h, 0);
    (h, chat)
}

fn frame(h: &mut Window, at: u64) {
    h.view_mut()
        .app
        .advance_chats(Instant::now() + Duration::from_millis(at));
    h.repaint();
}

fn said(h: &Window, chat: &ChatId) -> Vec<String> {
    let desk = h.view().app.session.ai.as_ref().unwrap();
    let items = &desk.shown(chat).unwrap().items;
    items
        .iter()
        .filter_map(|i| match i {
            Item::Person(said) => Some(said.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_task_refused_by_a_held_screen_waits_at_its_field_and_goes_once_it_is_given_back() {
    for words in [Words::EN, Words::KO] {
        let (mut h, chat) = held(words, 1280.);
        let field = Id::of(("chat-input", "1", Some(&chat)));
        h.click_id(field);
        h.press_key(KeyPress::char("Check the title"));
        h.press_key(KeyPress::named(NamedKey::Enter));
        let line = words.t("ai.hold.blocked");
        assert_eq!(h.texts().iter().filter(|t| t.contains(line)).count(), 1);
        assert!(h.shows("Check the title"));
        assert!(said(&h, &chat).is_empty());
        h.click_id(field.with("give-back"));
        for at in 1..4 {
            frame(&mut h, at * 100);
        }
        assert_eq!(said(&h, &chat), ["Check the title"]);
        assert!(!h.shows(line));
        frame(&mut h, 3000);
        assert_eq!(said(&h, &chat), ["Check the title"]);
    }
}
