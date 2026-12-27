use firecrab_desktop::ai::*;
use std::time::{Duration, Instant};

fn advance(d: &mut Desk, now: Instant, n: u64) {
    for i in 0..n {
        d.frame(now + Duration::from_secs(i));
    }
}

#[test]
fn a_duplicate_loaded_reply_cannot_replace_a_running_chat() {
    let mut desk = Desk::sample(false);
    desk.start("dev", NewChat::new(Provider::Claude, "first"));
    let head = desk.chats("dev")[0].clone();
    let id = head.chat.clone();
    desk.apply(Msg::Loaded(Box::new(History {
        head,
        shown: Shown::default(),
    })));
    assert!(desk.shown(&id).unwrap().phase.running());
    advance(&mut desk, Instant::now(), 12);
    assert!(
        desk.shown(&id)
            .unwrap()
            .items
            .iter()
            .any(|i| matches!(i, Item::Agent(_)))
    );
}

#[test]
fn a_streamed_text_frame_changes_the_revision_before_the_next_step() {
    let mut desk = Desk::sample(false);
    desk.start("dev", NewChat::new(Provider::Claude, "first"));
    let id = desk.chats("dev")[0].chat.clone();
    let now = Instant::now();
    desk.frame(now);
    let turn = desk.revision(id.clone());
    desk.frame(now + Duration::from_secs(1));
    assert!(
        desk.shown(&id)
            .unwrap()
            .items
            .iter()
            .any(|item| matches!(item, Item::Agent(_)))
    );
    assert_ne!(turn, desk.revision(id));
}

#[test]
fn an_update_invalidates_only_the_chat_that_changed() {
    let mut desk = Desk::sample(false);
    desk.start("one", NewChat::new(Provider::Claude, "first"));
    desk.start("two", NewChat::new(Provider::Claude, "second"));
    let a = desk.chats("one")[0].chat.clone();
    let b = desk.chats("two")[0].chat.clone();
    let before = (desk.revision(a.clone()), desk.revision(b.clone()));
    desk.say(&a, "one more");
    assert_ne!(before.0, desk.revision(a.clone()));
    assert_eq!(before.1, desk.revision(b.clone()));
    let next = desk.revision(a.clone());
    desk.apply(Msg::Saved(a.clone(), false));
    assert_ne!(next, desk.revision(a));
    assert_eq!(before.1, desk.revision(b));
}

#[test]
fn a_question_waits_and_always_changes_only_this_sandbox() {
    let mut d = Desk::sample(true);
    d.sample_run(Run::Volume);
    let now = Instant::now();
    d.start("dev", NewChat::new(Provider::Claude, "정리"));
    let id = d.chats("dev")[0].chat.clone();
    advance(&mut d, now, 10);
    assert_eq!(d.waiting(), 1);
    let key = d.shown(&id).unwrap().asks().next().unwrap().id.clone();
    assert!(matches!(d.news().as_slice(), [News::AiAsks { .. }]));
    assert!(matches!(
        d.answer(&id, &key, Choice::Always).as_slice(),
        [News::AiRights { .. }]
    ));
    assert_eq!(d.rights("dev")[Reach::Container], Rule::Allow);
    assert_eq!(d.rights("lab"), Rights::default());
    advance(&mut d, now + Duration::from_secs(12), 10);
    assert_eq!(d.chats("dev")[0].phase, Phase::Ended(EndOf::Done));
    assert_eq!(d.waiting(), 0);
}
#[test]
fn a_stopped_sandbox_does_not_turn_itself_on() {
    let mut d = Desk::sample(false);
    d.power("dev", false);
    assert!(matches!(
        d.start("dev", NewChat::new(Provider::Codex, "first"))
            .as_slice(),
        [News::AiNeedsOn { .. }]
    ));
    assert!(d.chats("dev").is_empty());
    d.power("dev", true);
    d.start("dev", NewChat::new(Provider::Codex, "first"));
    let id = d.chats("dev")[0].chat.clone();
    assert_eq!(d.quit(), std::slice::from_ref(&id));
    d.power("dev", false);
    assert_eq!(d.shown(&id).unwrap().phase, Phase::Ended(EndOf::Lost));
    assert!(matches!(
        d.say(&id, "next").as_slice(),
        [News::AiNeedsOn { .. }]
    ));
}

#[test]
fn the_examples_report_what_actually_happened_in_both_languages() {
    for korean in [false, true] {
        for run in [Run::Page, Run::Lost, Run::Refused, Run::Long] {
            let mut d = Desk::sample(korean);
            d.sample_run(run);
            d.start("dev", NewChat::new(Provider::Claude, "start"));
            let now = Instant::now();
            advance(&mut d, now, 12);
            let s = d.shown(&d.chats("dev")[0].chat).unwrap();
            assert!(s.items.iter().any(|i| match (i, run) {
                (Item::Step(step), Run::Lost) => step.state == StepState::Unknown,
                (Item::Step(step), Run::Page) =>
                    matches!(&step.what,What::Container{name,..} if name=="web"),
                (Item::Step(step), Run::Refused) => step.state == StepState::Refused,
                (Item::Agent(s), Run::Long) => s.cut > 0,
                _ => false,
            }));
        }
    }
}

#[test]
fn taking_a_sandbox_pauses_its_other_chats_but_not_a_different_sandbox() {
    let mut desk = Desk::sample(false);
    desk.start("dev", NewChat::new(Provider::Claude, "check"));
    desk.start("dev", NewChat::new(Provider::Codex, "fix"));
    desk.start("lab", NewChat::new(Provider::Claude, "test"));
    let id = desk.chats("dev")[0].chat.clone();
    let now = Instant::now();
    advance(&mut desk, now, 4);
    desk.take(&id);
    assert!(matches!(
        desk.start("dev", NewChat::new(Provider::Claude, "wait"))
            .as_slice(),
        [News::Held]
    ));
    let draft = Draft::New("dev".into());
    assert_eq!(desk.blocked(&draft, "wait"), Some(Hold::Mine));
    assert!(desk.blocked_in("lab").is_empty());
    advance(&mut desk, now + Duration::from_secs(5), 10);
    assert_eq!(desk.chats("lab")[0].phase, Phase::Ended(EndOf::Done));
    for head in desk.chats("dev") {
        let shown = desk.shown(&head.chat).unwrap();
        assert_eq!(shown.holder, Holder::Person);
        assert_eq!(shown.phase, Phase::Held);
        assert!(!shown.items.iter().any(|item| matches!(
            item,
            Item::Step(Step {
                what: What::Container { .. },
                ..
            })
        )));
    }
    desk.give(&id);
    advance(&mut desk, now + Duration::from_secs(16), 12);
    assert!(
        desk.chats("dev")
            .iter()
            .all(|h| h.phase == Phase::Ended(EndOf::Done))
    );
}

#[test]
fn a_seventh_turn_waits_until_a_process_is_free() {
    let mut desk = Desk::sample(false);
    for n in 0..6 {
        desk.start("dev", NewChat::new(Provider::Claude, n.to_string()));
    }
    let next = NewChat::new(Provider::Claude, "seventh");
    assert!(matches!(
        desk.start("dev", next.clone()).as_slice(),
        [News::Problem("ai.busy")]
    ));
    let first = desk.chats("dev")[0].chat.clone();
    desk.stop(&first);
    desk.frame(Instant::now());
    assert!(desk.start("dev", next).is_empty());
    assert_eq!(desk.quit().len(), 6);
}
