use super::*;
use crate::mock::Mock;
use crate::session::Session;

pub(super) fn sample() -> Pages {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    session.inside
}

#[test]
fn the_active_section_reads_only_while_visible() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[]);
    assert!(matches!(pages.containers("1"), View::Reading));
    pages.frame(
        Instant::now(),
        &[Look {
            vm: "1",
            what: What::Podbag(Tab::Containers),
        }],
    );
    assert_eq!(pages.containers("1").known().unwrap().len(), 3);
    assert!(matches!(pages.containers("2"), View::Lack(Lack::Off)));
    assert!(matches!(pages.containers("3"), View::Reading));
}

fn look(what: What) -> Look<'static> {
    Look { vm: "1", what }
}

#[test]
fn the_program_shelf_finds_names_categories_and_familiar_words_in_both_languages() {
    let mut pages = sample();
    pages.frame(
        Instant::now(),
        &[Look {
            vm: "3",
            what: What::Apps(Shelf::Add),
        }],
    );
    for (query, package) in [
        ("계 산기", "calculator"),
        ("사진 편집", "gimp"),
        ("포토샵", "gimp"),
        ("spreadSHEET", "calc"),
        ("엑셀", "calc"),
        ("워드", "writer"),
        ("한글", "writer"),
        ("브라우저", "epiphany"),
        ("비교", "meld"),
        ("터미널", "foot"),
        ("calculator", "calculator"),
    ] {
        pages.find("3", query).unwrap();
        let events = pages.news();
        let Some(News::Found { rows, .. }) = events.last() else {
            panic!("missing search result for {query}")
        };
        assert_eq!(
            rows.iter()
                .filter(|r| r.package.name.contains(package))
                .count(),
            1,
            "{query}"
        );
    }
}

#[test]
fn the_sample_has_containers_images_programs_and_updates() {
    let mut pages = sample();
    let looks = [
        look(What::Podbag(Tab::Containers)),
        look(What::Apps(Shelf::Updates)),
    ];
    pages.frame(Instant::now(), &looks);
    assert_eq!(pages.images("1").known().unwrap().len(), 4);
    assert_eq!(
        pages.all_apps(Shelf::Installed)[0].1.known().unwrap().len(),
        5
    );
    assert_eq!(pages.updates("1").known().unwrap().len(), 1);
    pages.choose("1", Some("web"));
    assert_eq!(pages.log().count(), 3);
    pages.read_processes("1", "web");
    assert!(!pages.processes("1", "web").known().unwrap().is_empty());
    pages.frame(Instant::now(), &[]);
    assert_eq!(pages.log().count(), 0);
}

#[test]
fn allowing_data_to_go_replaces_the_question_and_counts_only_containers() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let first = pages
        .plan(
            "1",
            podbag::Act::Remove {
                name: "db".into(),
                data: false,
            },
        )
        .unwrap();
    assert_eq!(pages.question(&first).unwrap().data, Some(false));
    let key = pages.data(&first, true).unwrap();
    assert!(!pages.go(&first));
    let news = pages.news();
    let [News::Plan { plan, .. }] = news.as_slice() else {
        panic!()
    };
    let question = pages.question(&key).unwrap();
    assert_eq!(question.heading(Words::EN), "Delete the db container?");
    assert_eq!(question.heading(Words::KO), "db 컨테이너를 삭제할까요?");
    assert_eq!(question.button(Words::EN, plan), "Delete");
    assert_eq!(question.button(Words::KO, plan), "삭제");
    assert!(question.message(Words::EN).is_none());
    assert!(pages.go(&key));
    assert!(!pages.go(&key));
    assert_eq!(pages.containers("1").known().unwrap().len(), 2);
}

#[test]
fn a_new_database_has_a_free_port_and_offers_its_secret_once() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    assert!(draft.suggestions().len() <= 8);
    assert!(draft.choose(0));
    assert_eq!(draft.fields().name, "db-2");
    assert_eq!(draft.fields().ports[0].outside, 5433);
    let summary = draft.summed();
    let act = draft.finish().unwrap();
    let (var, generated) = act.secret().unwrap();
    assert_eq!(var, "POSTGRES_PASSWORD");
    let length = generated.expose().len();
    pages.act("1", act);
    let news = pages.news();
    let [
        News::Secret {
            container, value, ..
        },
        News::Done { .. },
    ] = news.as_slice()
    else {
        panic!()
    };
    assert_eq!(container, "db-2");
    assert_eq!(format!("{value:?}"), "Secret(…)");
    assert!(!summary.contains(value.expose()));
    assert_eq!(value.expose().len(), length);
    assert_eq!(length, 20);
    assert_eq!(pages.pending("1").count(), 0);
    assert!(pages.news().is_empty());
}

use crate::guest::podbag::{self as p, Podbag};
use crate::guest::shell::{End, Step, Stop};
use crate::mock::vm;
use std::sync::{
    Mutex,
    mpsc::{Receiver, channel},
};

#[derive(Default)]
struct StandIn {
    openings: Mutex<Vec<p::Page>>,
    blocked: Mutex<Option<Receiver<()>>>,
    calls: Mutex<Vec<p::Page>>,
    answers: Mutex<VecDeque<Result<p::Snapshot, Lack>>>,
    busy: Mutex<bool>,
    following: Mutex<Option<Stop>>,
}

impl Podbag for StandIn {
    fn requirements(&self, _: &Place) -> Result<(), Lack> {
        Ok(())
    }

    fn open(&self, vm: &Place, page: p::Page) -> Result<p::Snapshot, Lack> {
        self.openings.lock().unwrap().push(page);
        self.read(vm, page)
    }
    fn read(&self, _: &Place, page: p::Page) -> Result<p::Snapshot, Lack> {
        self.calls.lock().unwrap().push(page);
        if let Some(rx) = self.blocked.lock().unwrap().take() {
            let _ = rx.recv();
        }
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(p::Snapshot::default()))
    }
    fn plan(&self, _: &Place, _: &p::Act) -> Result<p::Plan, p::Error> {
        if std::mem::take(&mut *self.busy.lock().unwrap()) {
            return Err(Lack::Busy.into());
        }
        Ok(p::Plan::default())
    }
    fn apply(
        &self,
        _: &Place,
        _: &p::Act,
        _: &p::Plan,
        _: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<p::Done, p::Error> {
        tell(Step::Starting);
        Ok(p::Done::default())
    }
    fn logs(&self, _: &Place, _: &str, stop: &Stop, _: &mut dyn FnMut(String)) -> End {
        *self.following.lock().unwrap() = Some(stop.clone());
        End::Code(0)
    }
    fn processes(&self, _: &Place, _: &str) -> Result<Vec<String>, p::Error> {
        Err(p::Error::NotFound)
    }
    fn terminal(&self, _: &Place, _: &str) -> Result<std::process::Command, p::Error> {
        Err(p::Error::NotFound)
    }
}

fn threaded(pages: &mut Pages) -> Receiver<Msg> {
    let (tx, rx) = channel();
    pages.send = Some(Arc::new(move |msg| {
        let _ = tx.send(msg);
    }));
    rx
}

fn receive(pages: &mut Pages, rx: &Receiver<Msg>) {
    let Msg::Inside(reply) = rx.recv().unwrap() else {
        panic!()
    };
    pages.apply(*reply);
}

#[test]
fn one_unresponsive_sandbox_leaves_the_other_nineteen_in_sidebar_order() {
    let mut pages = sample();
    let vms: Vec<_> = (0..20)
        .map(|i| {
            vm(
                &i.to_string(),
                &format!("{}-{i}", "م".repeat(60)),
                "debian",
                if (1..4).contains(&i) {
                    VmState::Stopped
                } else {
                    VmState::Running
                },
            )
        })
        .collect();
    pages.sync(&vms);
    let slow = Arc::new(StandIn::default());
    let (release, blocked) = channel();
    *slow.blocked.lock().unwrap() = Some(blocked);
    for (i, row) in pages.rows.iter_mut().enumerate() {
        row.link = row.link.stand_in(if i == 0 {
            slow.clone()
        } else {
            Arc::new(StandIn::default())
        });
    }
    let rx = threaded(&mut pages);
    let looks: Vec<_> = vms
        .iter()
        .map(|vm| Look {
            vm: &vm.id,
            what: What::Podbag(Tab::Containers),
        })
        .collect();
    let now = Instant::now();
    pages.frame(now, &looks);
    assert_eq!(pages.active.len(), 4);
    for _ in 0..16 {
        receive(&mut pages, &rx);
        assert!(pages.active.len() <= 4);
    }
    for (i, (vm, view)) in pages.all(Tab::Containers).into_iter().enumerate() {
        assert_eq!(vm, &vms[i]);
        match i {
            0 => assert!(matches!(view, View::Reading)),
            1..=3 => assert!(matches!(view, View::Lack(Lack::Off))),
            _ => assert!(view.known().unwrap().containers.is_empty()),
        }
    }
    pages.sync(&vms[1..]);
    release.send(()).unwrap();
    receive(&mut pages, &rx);
    assert_eq!(pages.all(Tab::Containers).len(), 19);
    assert!(pages.active.is_empty());
}

#[test]
fn a_reply_from_an_earlier_boot_cannot_fill_the_new_page() {
    let mut pages = sample();
    let rx = threaded(&mut pages);
    let now = Instant::now();
    pages.frame(now, &[look(What::Podbag(Tab::Containers))]);
    pages.sync(&[vm("1", "dev", "ubuntu", VmState::Stopped)]);
    pages.sync(&[vm("1", "dev", "ubuntu", VmState::Running)]);
    receive(&mut pages, &rx);
    assert!(matches!(pages.containers("1"), View::Reading));
    pages.frame(now, &[look(What::Podbag(Tab::Containers))]);
    receive(&mut pages, &rx);
    assert!(pages.containers("1").known().is_some());
}

#[test]
fn a_sleeping_engine_keeps_partial_rows_across_a_dialog_and_a_page_change() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    let now = Instant::now();
    let page = [look(What::Podbag(Tab::Containers))];
    guest.answers.lock().unwrap().extend([
        Ok(p::Snapshot {
            skipped: 1,
            ..Default::default()
        }),
        Err(Lack::Asleep),
        Err(Lack::Asleep),
        Err(Lack::Asleep),
    ]);
    pages.frame(now, &page);
    pages.frame(now + Duration::from_secs(3), &page);
    let rows = pages.snapshot("1", Tab::Containers).known().unwrap();
    assert!(rows.asleep && rows.skipped == 1);
    pages.pause(now + Duration::from_secs(4));
    pages.frame(now + Duration::from_secs(5), &page);
    pages.frame(now + Duration::from_secs(6), &[]);
    pages.frame(now + Duration::from_secs(7), &page);
    assert_eq!(guest.openings.lock().unwrap().len(), 1);
    pages.refresh("1");
    assert_eq!(guest.openings.lock().unwrap().len(), 2);
}

#[cfg(feature = "window")]
#[test]
fn showing_an_earlier_container_step_does_not_wake_the_engine() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    guest.answers.lock().unwrap().push_back(Err(Lack::Asleep));
    let now = Instant::now();
    let page = [look(What::Podbag(Tab::Containers))];
    pages.observe(now, &page);
    assert!(guest.openings.lock().unwrap().is_empty());
    pages.frame(now, &page);
    assert_eq!(guest.openings.lock().unwrap().len(), 1);
}

#[test]
fn only_opening_and_retrying_can_wake_a_sleeping_engine() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    let now = Instant::now();
    let visible = [look(What::Podbag(Tab::Containers))];
    let asleep = p::Snapshot {
        asleep: true,
        ..Default::default()
    };
    guest.answers.lock().unwrap().extend([
        Ok(p::Snapshot::default()),
        Ok(asleep.clone()),
        Ok(asleep),
    ]);
    pages.frame(now, &visible);
    pages.frame(now, &visible);
    pages.frame(now + Duration::from_secs(3), &visible);
    pages.frame(now + Duration::from_secs(6), &visible);
    assert!(pages.containers("1").known().is_some());
    assert_eq!(guest.openings.lock().unwrap().len(), 1);
    pages.refresh("1");
    assert_eq!(guest.openings.lock().unwrap().len(), 2);
    pages.frame(now + Duration::from_secs(7), &[]);
    pages.frame(now + Duration::from_secs(8), &visible);
    assert_eq!(guest.openings.lock().unwrap().len(), 2);
}

#[test]
fn a_refresh_keeps_the_old_rows_and_only_requested_volumes_are_measured() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    let rx = threaded(&mut pages);
    let mut now = Instant::now();
    for (tab, seconds) in [(Tab::Containers, 3), (Tab::Images, 10)] {
        let visible = [look(What::Podbag(tab))];
        pages.frame(now, &visible);
        receive(&mut pages, &rx);
        now += Duration::from_secs(seconds - 1);
        pages.frame(now, &visible);
        assert!(pages.active.is_empty());
        now += Duration::from_secs(1);
        pages.frame(now, &visible);
        assert!(matches!(
            pages.snapshot("1", tab),
            View::Known { again: true, .. }
        ));
        receive(&mut pages, &rx);
    }
    let volumes = [look(What::Podbag(Tab::Volumes))];
    pages.frame(now, &volumes);
    receive(&mut pages, &rx);
    now += Duration::from_secs(600);
    pages.frame(now, &volumes);
    assert!(pages.active.is_empty());
    pages.refresh("1");
    receive(&mut pages, &rx);
    let key = pages
        .act("1", p::Act::CreateVolume("cache".into()))
        .unwrap();
    while pages.busy("1", &key.name).is_some() || !pages.active.is_empty() {
        receive(&mut pages, &rx);
    }
    use p::Page::*;
    assert_eq!(
        *guest.calls.lock().unwrap(),
        [
            Containers, Containers, Images, Images, Measure, Measure, Volumes
        ]
    );
}

#[test]
fn a_missing_section_fails_alone_and_original_diagnostics_survive() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    let partial = p::Snapshot {
        missing: vec![p::Page::Images],
        ..Default::default()
    };
    guest.answers.lock().unwrap().extend([
        Ok(partial),
        Err(Lack::NoAnswer("one\ntwo".into())),
        Err(Lack::Starting),
        Ok(p::Snapshot::default()),
    ]);
    let now = Instant::now();
    let visible = [look(What::Podbag(Tab::Engine))];
    pages.frame(now, &visible);
    assert!(matches!(pages.images("1"), View::Failed(_, [])));
    assert!(matches!(pages.engine("1"), View::Known { .. }));
    pages.refresh("1");
    assert!(matches!(
        pages.engine("1"),
        View::Failed("The task did not finish.", [one, two]) if one == "one" && two == "two"
    ));
    pages.refresh("1");
    assert!(matches!(pages.engine("1"), View::Lack(Lack::Starting)));
    pages.frame(now + Duration::from_secs(1), &visible);
    assert!(pages.engine("1").known().is_some());
    for lack in [
        Lack::Kernel(vec![]),
        Lack::NoScreen,
        Lack::Asleep,
        Lack::Podbag {
            found: Some("0.3".into()),
        },
        Lack::Podbag { found: None },
    ] {
        guest.answers.lock().unwrap().push_back(Err(lack.clone()));
        pages.refresh("1");
        assert!(matches!(pages.engine("1"),View::Lack(l) if *l==lack));
    }
}

#[test]
fn a_busy_handle_retries_and_short_and_long_queues_progress_independently() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    *guest.busy.lock().unwrap() = true;
    pages.rows[0].link = pages.rows[0].link.stand_in(guest);
    let rx = threaded(&mut pages);
    let first = pages.act("1", p::Act::Start("a".into())).unwrap();
    assert!(pages.act("1", p::Act::Stop("a".into())).is_none());
    let second = pages.act("1", p::Act::Start("b".into())).unwrap();
    let pull = pages.act("1", p::Act::Pull("nginx".into())).unwrap();
    let queued = pages.act("1", p::Act::Pull("redis".into())).unwrap();
    assert!(!pages.waiting(&first));
    assert!(pages.waiting(&second));
    assert!(!pages.waiting(&pull));
    assert!(pages.waiting(&queued));
    pages.stop(&queued);
    while ["a", "b", "nginx"]
        .iter()
        .any(|name| pages.busy("1", name).is_some())
    {
        receive(&mut pages, &rx);
    }
    let news = pages.news();
    assert_eq!(news.len(), 3);
    assert!(news.iter().all(|n| matches!(n, News::Done { .. })));
}

#[test]
fn choosing_another_row_and_quitting_end_the_previous_follow() {
    let mut pages = sample();
    let guest = Arc::new(StandIn::default());
    pages.rows[0].link = pages.rows[0].link.stand_in(guest.clone());
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    pages.choose("1", Some("a"));
    let first = guest.following.lock().unwrap().take().unwrap();
    pages.choose("1", Some("b"));
    assert!(first.asked());
    let second = guest.following.lock().unwrap().take().unwrap();
    assert!(!second.asked());
    drop(pages);
    assert!(second.asked());
}

#[test]
fn a_failed_creation_stays_on_its_row_until_dismissed() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    pages
        .guests
        .sample_podbag()
        .unwrap()
        .set(&pages.rows[0].link.vm, p::Switch::Kernel);
    let rx = threaded(&mut pages);
    let new = p::NewContainer {
        name: "fresh".into(),
        image: "nginx:1.29".into(),
        ..Default::default()
    };
    let key = pages.act("1", p::Act::Create(new)).unwrap();
    assert_eq!(pages.pending("1").next().unwrap().key, key);
    while pages.busy("1", "fresh").is_some() {
        receive(&mut pages, &rx);
    }
    assert!(pages.pending("1").next().unwrap().error.is_some());
    assert!(matches!(
        &pages.news()[..],
        [News::Failed {
            lack: Some(Lack::Kernel(_)),
            ..
        }]
    ));
    pages.dismiss(&key);
    assert_eq!(pages.pending("1").count(), 0);
}

#[test]
fn a_changed_plan_requires_a_new_press_with_a_new_key() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let old = pages
        .plan(
            "1",
            p::Act::Remove {
                name: "web".into(),
                data: false,
            },
        )
        .unwrap();
    pages
        .guests
        .sample_podbag()
        .unwrap()
        .set(&pages.rows[0].link.vm, p::Switch::Changed);
    assert!(pages.go(&old));
    assert!(!pages.go(&old));
    let news = pages.news();
    let [News::Plan { key, .. }] = news.as_slice() else {
        panic!()
    };
    assert!(pages.question(key).unwrap().changed);
    assert_eq!(pages.containers("1").known().unwrap().len(), 3);
    assert!(pages.go(key));
    assert_eq!(pages.containers("1").known().unwrap().len(), 2);
}

#[test]
fn repeated_log_readers_share_a_tail_and_the_fifth_replaces_the_oldest() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let names = [
        ("1", "web"),
        ("1", "web"),
        ("1", "db"),
        ("1", "cache"),
        ("1", "four"),
        ("1", "five"),
    ];
    pages.logs(&names[..3]);
    assert_eq!(pages.logs.len(), 2);
    let serial = pages.serial;
    pages.logs(&names[..3]);
    assert_eq!(pages.serial, serial);
    pages.logs(&names);
    assert_eq!(pages.logs.len(), 4);
    assert!(pages.log_for("1", "web").is_none());
    let serial = pages.serial;
    pages.logs(&names);
    assert_eq!(pages.serial, serial);
    pages.logs(&names[..3]);
    assert_eq!(pages.log_for("1", "web").unwrap().lines.len(), 3);
    pages.logs(&[]);
    assert!(pages.logs.is_empty());
}

#[test]
fn a_failed_process_read_explains_the_problem_in_its_own_row() {
    let mut pages = sample();
    let row = &mut pages.rows[0];
    row.link = row.link.stand_in(Arc::new(StandIn::default()));
    pages.read_processes("1", "gone");
    assert!(matches!(pages.processes("1", "gone"), View::Failed(..)));
    assert!(matches!(pages.processes("1", "web"), View::Reading));
}

#[test]
fn both_languages_explain_a_newer_installation_without_offering_preparation() {
    for words in [Words::EN, Words::KO] {
        let text = Lack::Newer("0.92.1".into()).message(words);
        assert!(text.contains("0.92.1"));
        assert!(!Lack::Cgroup.message(words).is_empty());
    }
}

#[test]
fn a_second_creation_reserves_a_different_name_and_port_while_the_first_downloads() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let rx = threaded(&mut pages);
    let mut first = pages.draft("1");
    first.typed("postgres");
    let port = first.fields().ports[0].outside;
    let key = pages.act("1", first.finish().unwrap()).unwrap();
    let mut second = pages.draft("1");
    second.typed("postgres");
    assert_ne!(second.fields().name, key.name);
    assert_ne!(second.fields().ports[0].outside, port);
    while pages.busy("1", &key.name).is_some() {
        receive(&mut pages, &rx);
    }
}

#[test]
fn two_faces_cannot_remove_the_same_container_twice() {
    let host = Arc::new(Mock::sample());
    let mut one = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let mut two = Session::new(host, Jobs::Inline, Words::KO);
    let ask = |session: &mut Session| {
        let _ = session.refresh();
        session
            .inside
            .frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
        session
            .inside
            .plan(
                "1",
                p::Act::Remove {
                    name: "web".into(),
                    data: false,
                },
            )
            .unwrap()
    };
    let first = ask(&mut one);
    let second = ask(&mut two);
    assert!(one.inside.go(&first));
    assert!(two.inside.go(&second));
    assert!(matches!(
        two.inside.news().as_slice(),
        [News::Failed { .. } | News::Plan { .. }]
    ));
    two.inside.refresh("1");
    assert_eq!(two.inside.containers("1").known().unwrap().len(), 2);
}

#[test]
fn app_updates_wait_for_the_plan_and_refresh_the_installed_rows() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Apps(Shelf::Updates))]);
    let key = pages.act("1", apps::Act::Update(None)).unwrap();
    assert_eq!(pages.updates("1").known().unwrap().len(), 1);
    assert!(matches!(
        pages.news().as_slice(),
        [News::Plan {
            plan: Plan::Apps(_),
            ..
        }]
    ));
    assert!(pages.go(&key));
    assert!(!pages.go(&key));
    assert!(pages.updates("1").known().unwrap().is_empty());
    assert!(
        pages
            .apps("1")
            .known()
            .unwrap()
            .iter()
            .all(|app| app.update.is_none())
    );
}

#[test]
fn the_creation_summary_uses_the_current_language_and_never_the_typed_value() {
    for (words, expected, automatic) in [
        (Words::EN, "Name db-2 · Port 5433", "Generate password"),
        (Words::KO, "이름 db-2 · 포트 5433", "비밀번호 자동으로 만듦"),
    ] {
        let mut pages = sample();
        pages.set_words(words);
        pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
        let mut draft = pages.draft("1");
        draft.typed("postgres");
        assert!(draft.summed().starts_with(expected));
        assert!(draft.summed().contains(automatic));
        let value = crate::images::secret([71; 20]);
        draft
            .fields_mut()
            .environment
            .push(("POSTGRES_PASSWORD".into(), value.clone()));
        assert!(!draft.summed().contains(&value));
        assert!(!draft.summed().contains(automatic));
        assert!(draft.finish().unwrap().secret().is_none());
    }
}

#[test]
fn an_empty_list_clears_the_page_log_and_pending_question() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    pages.choose("1", Some("web"));
    let question = pages
        .plan(
            "1",
            p::Act::Remove {
                name: "db".into(),
                data: false,
            },
        )
        .unwrap();
    pages.sync(&[]);
    assert!(pages.all(Tab::Containers).is_empty());
    assert!(pages.all_apps(Shelf::Installed).is_empty());
    assert!(pages.log().next().is_none());
    assert!(!pages.go(&question));
    assert!(pages.news().is_empty());
}

pub(super) fn package_job() -> apps::Job {
    use crate::guest::shell::{Limit, Line, Output, Shell};
    struct Lists;
    impl Shell for Lists {
        fn run(&self, _: &Place, script: &str, _: &[&str], _: Limit) -> Result<Output, Lack> {
            let word = script
                .split_once("printf '")
                .unwrap()
                .1
                .split_whitespace()
                .next()
                .unwrap();
            let (name, value) = if script.contains("BEGIN family") {
                ("family", "apt")
            } else {
                ("current", "job-1")
            };
            Ok(Output {
                code: 0,
                out: format!("{word} BEGIN {name}\n{value}\n{word} END {name} 0\n").into_bytes(),
                err: vec![],
            })
        }

        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            End::Code(0)
        }
    }
    let vm = Place {
        on: true,
        ..Default::default()
    };
    apps::Apps::connect(&Lists, vm)
        .unwrap()
        .current()
        .unwrap()
        .unwrap()
}

#[test]
fn while_packages_load_the_old_rows_stay_until_the_next_two_second_check() {
    let mut pages = sample();
    let now = Instant::now();
    let target = What::Apps(Shelf::Updates);
    let visible = [look(target)];
    pages.frame(now, &visible);
    let rx = threaded(&mut pages);
    pages.refresh("1");
    let id = pages.rows[0].reading.unwrap().0;
    let activity = Activity::from_problem(apps::Problem::Loading(package_job())).unwrap();
    pages.read(Report {
        id,
        target,
        answer: Ok(Answer::Waiting(activity)),
    });
    receive(&mut pages, &rx);
    assert_eq!(pages.activity("1"), Some("apps_loading"));
    assert_eq!(pages.updates("1").known().unwrap().len(), 1);
    pages.frame(now + Duration::from_millis(1999), &visible);
    assert!(pages.active.is_empty());
    pages.frame(now + Duration::from_secs(2), &visible);
    assert_eq!(pages.active.len(), 1);
    receive(&mut pages, &rx);
    assert!(pages.activity("1").is_none());
    assert!(pages.news().is_empty());
}

#[test]
fn a_protected_dependency_is_named_and_repair_does_not_assume_apt() {
    let protected = Failure::apps(apps::Problem::Protected("example-core".into()), Words::EN);
    assert!(protected.message(Words::EN).contains("example-core"));
    let repair = Failure::apps(apps::Problem::RepairNeeded, Words::KO);
    assert!(!repair.message(Words::KO).contains("dpkg"));
}

#[test]
fn the_add_tab_loads_the_shelf_without_erasing_installed_programs() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Apps(Shelf::Installed))]);
    assert!(matches!(pages.shelf("1"), View::Reading));
    pages.frame(Instant::now(), &[look(What::Apps(Shelf::Add))]);
    assert!(!pages.shelf("1").known().unwrap().is_empty());
    assert_eq!(pages.apps("1").known().unwrap().len(), 5);
}

#[test]
fn a_recipe_passes_each_server_argument_after_the_image() {
    let mut draft = sample().draft("1");
    draft.typed("minio");
    let act = draft.finish().unwrap();
    assert!(act.secret().is_some());
    let Act::Create(creation) = act else { panic!() };
    assert_eq!(
        creation.new.args,
        ["server", "/data", "--console-address", ":9001"]
    );
}

#[test]
fn the_engine_check_reports_missing_parts_without_starting_a_download() {
    let mut pages = sample();
    pages
        .guests
        .sample_podbag()
        .unwrap()
        .set(&pages.rows[0].link.vm, p::Switch::Kernel);
    pages.act("1", p::Act::Check);
    assert!(
        matches!(pages.news().as_slice(), [News::Failed { lack: Some(Lack::Kernel(parts)), .. }] if !parts.is_empty())
    );
}

#[test]
fn a_revised_container_name_needs_confirmation_and_keeps_the_one_time_secret() {
    let mut pages = sample();
    pages.frame(Instant::now(), &[look(What::Podbag(Tab::Containers))]);
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    let Act::Create(mut creation) = draft.finish().unwrap() else {
        panic!()
    };
    creation.pull = false;
    pages
        .guests
        .sample_podbag()
        .unwrap()
        .set(&pages.rows[0].link.vm, p::Switch::Changed);
    let old = pages.act("1", Act::Create(creation)).unwrap();
    let news = pages.news();
    let [
        News::Plan {
            key,
            plan: Plan::Podbag(plan),
        },
    ] = news.as_slice()
    else {
        panic!()
    };
    assert_eq!(plan.comes.len(), 1);
    assert!(!pages.go(&old));
    assert!(pages.go(key));
    assert!(matches!(
        pages.news().as_slice(),
        [News::Secret { .. }, News::Done { .. }]
    ));
    assert_eq!(pages.pending("1").count(), 0);
}

#[test]
fn a_finished_log_follows_again_on_selection_and_restart_without_losing_lines() {
    let mut pages = sample();
    pages.frame(pages.now, &[look(What::Podbag(Tab::Containers))]);
    pages.choose("1", Some("web"));
    let count = pages.log().count();
    assert!(count > 0);
    pages.choose("1", Some("web"));
    assert_eq!(pages.log().count(), count);
    pages.act("1", podbag::Act::Restart("web".into())).unwrap();
    assert_eq!(pages.log().count(), count);
}

#[test]
fn temporary_busy_and_starting_keep_known_apps_and_containers() {
    let mut pages = sample();
    let targets = [What::Podbag(Tab::Containers), What::Apps(Shelf::Installed)];
    pages.frame(pages.now, &targets.map(look));
    for target in targets {
        for lack in [Lack::Busy, Lack::Starting] {
            let id = pages.number();
            pages.rows[0].reading = Some((id, target));
            pages.read(Report {
                id,
                target,
                answer: Err(lack.into()),
            });
            assert!(pages.apps("1").known().is_some());
            assert!(pages.containers("1").known().is_some());
            assert_eq!(
                pages.rows[0].watches[&target].next,
                Some(pages.now + Duration::from_secs(1))
            );
        }
    }
}

#[test]
fn setup_explains_the_download_and_the_next_boot() {
    let mut pages = sample();
    let key = pages.plan("1", p::Act::Prepare).unwrap();
    let q = pages.question(&key).unwrap();
    assert_eq!(q.heading(Words::EN), "Set up podbag in dev?");
    assert_eq!(Words::EN.t(q.confirm), "Set up");
    assert_eq!(Words::KO.t(q.confirm), "준비");
    let message = q.message(Words::EN).unwrap();
    assert!(message.contains("MB from GitHub (podbag 0.6.1)."));
    assert!(message.contains("Containers in this sandbox start again when the sandbox starts."));
    assert_eq!(q.heading(Words::KO), "dev에 podbag을 준비할까요?");
}

#[test]
fn installing_clears_a_stale_failure_and_keeps_the_program_until_leaving_add() {
    let mut pages = sample();
    let add = look(What::Apps(Shelf::Add));
    pages.frame(Instant::now(), &[add]);
    let bad = pages
        .plan("1", apps::Act::Install("not-in-sample".into()))
        .unwrap();
    assert!(pages.error("1", &bad.name).is_some());
    let act = pages
        .shelf("1")
        .known()
        .unwrap()
        .iter()
        .find(|c| c.key == "inkscape")
        .unwrap()
        .install("en");
    let key = pages.plan("1", act).unwrap();
    let q = pages.question(&key).unwrap();
    assert!(q.install.as_ref().unwrap().title.contains("Inkscape"));
    assert!(pages.go(&key));
    assert!(pages.error("1", &bad.name).is_none());
    pages.frame(Instant::now(), &[add]);
    assert_eq!(pages.added("1"), ["inkscape"]);
    assert!(
        pages
            .apps("1")
            .known()
            .unwrap()
            .iter()
            .any(|app| app.package.as_deref() == Some("inkscape"))
    );
    pages.frame(Instant::now(), &[]);
    assert!(pages.added("1").is_empty());
}

#[test]
fn a_search_skips_installed_programs_except_the_one_just_added() {
    let mut pages = sample();
    let add = [look(What::Apps(Shelf::Add))];
    pages.frame(Instant::now(), &add);
    assert!(pages.shelf_hits("1", "계산기").is_empty());
    let act = pages
        .shelf("1")
        .known()
        .unwrap()
        .iter()
        .find(|c| c.key == "inkscape")
        .unwrap()
        .install("en");
    let key = pages.plan("1", act).unwrap();
    assert!(pages.go(&key));
    pages.frame(Instant::now(), &add);
    assert_eq!(pages.shelf_hits("1", "Inkscape").len(), 1);
    pages.frame(Instant::now(), &[]);
    pages.frame(Instant::now(), &add);
    assert!(pages.shelf_hits("1", "Inkscape").is_empty());
    pages.find("1", "inkscape").unwrap();
    assert!(
        pages
            .news()
            .iter()
            .any(|event| matches!(event, News::Found { rows,.. } if rows.is_empty()))
    );
}

#[cfg(feature = "window")]
impl Pages {
    #[cfg(feature = "window")]
    pub(crate) fn add_library_update(&mut self, vm: &str, name: &str) {
        let row = self.rows.iter_mut().find(|row| row.id() == vm).unwrap();
        let data = row.programs.as_mut().unwrap().answer.as_mut().ok().unwrap();
        data.updates.as_mut().unwrap().push(apps::Package {
            name: name.into(),
            version: "1.2.3".into(),
            bytes: None,
        });
    }

    pub(crate) fn hold_replies(&mut self) -> Receiver<Msg> {
        threaded(self)
    }
}

#[test]
fn a_container_rejects_a_relative_data_folder_before_run() {
    let pages = sample();
    let mut draft = pages.draft("1");
    draft.typed("nginx");
    draft.fields_mut().data_at = Some("relative".into());
    assert_eq!(draft.problems(), [Words::EN.t("guest.invalid")]);
    assert!(draft.finish().is_err());
}

#[test]
fn container_memory_is_optional_and_is_sent_in_bytes() {
    let pages = sample();
    for (text, mib) in [
        ("", None),
        ("1", Some(1)),
        ("0256", Some(256)),
        ("4294967295", Some(u32::MAX)),
    ] {
        let mut draft = pages.draft("1");
        draft.typed("nginx");
        draft.fields_mut().memory_mib = text.into();
        let Act::Create(creation) = draft.finish().unwrap() else {
            panic!();
        };
        assert_eq!(creation.new.memory, mib.map(|n| u64::from(n) << 20));
    }
}
