use super::*;
use crate::ai::{History, Index, Item, NewChat, Shown};
use crate::mock::Mock;
use podbag_ui::{KeyPress, testing::Harness, ui::UiView};
use std::time::{Duration, SystemTime};

type Window = Harness<UiView<Desktop>>;

fn watching(words: Words, width: f32) -> (Window, ChatId) {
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
        .prepare("1");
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
fn enter_sends_once_while_the_screen_is_in_use() {
    for words in [Words::EN, Words::KO] {
        let (mut h, chat) = watching(words, 1280.);
        let field = Id::of(("chat-input", "1", Some(&chat)));
        h.click_id(field);
        h.press_key(KeyPress::char("Check the title"));
        h.press_key(KeyPress::named(NamedKey::Enter));
        for at in 1..4 {
            frame(&mut h, at * 100);
        }
        assert_eq!(said(&h, &chat), ["Check the title"]);
        frame(&mut h, 3000);
        assert_eq!(said(&h, &chat), ["Check the title"]);
    }
}
