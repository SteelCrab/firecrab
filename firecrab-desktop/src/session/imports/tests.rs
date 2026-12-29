use super::*;
use crate::host::VmState;
use crate::mock::{Mock, vm};

fn image(alias: &str, id: &str, bytes: u64) -> ImageRow {
    serde_json::from_value(serde_json::json!({
        "alias":alias,"installed":true,"rootfsSha256":id,"rootfsSizeBytes":bytes
    }))
    .unwrap()
}

#[test]
fn aliases_with_the_same_rootfs_count_once_and_stopped_sandboxes_also_block_cleanup() {
    let mut library = Library::default();
    let alias = "ubuntu-sha256-86eb1bc10597";
    let kernel = format!("{alias}-kernel-7.3.11");
    library.images = vec![
        image(&kernel, "shared", 191_000_000),
        image(alias, "shared", 191_000_000),
        image("almalinux-9", "alma", 303_000_000),
        image("rocky-9", "rocky", 285_000_000),
    ];
    let vms = [
        vm("1", "dev", alias, VmState::Running),
        vm("2", "web", &kernel, VmState::Stopped),
    ];
    let rows = library.rows(&vms, Words::EN);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].title(), "Ubuntu 26.04");
    assert_eq!(rows[0].aliases.len(), 2);
    assert!(rows[0].tip.contains("dev") && rows[0].tip.contains("web"));
    assert!(!rows[0].unused());
    assert_eq!(bytes(&rows, false), 779_000_000);
    assert_eq!(bytes(&rows, true), 588_000_000);
}

#[test]
fn versions_and_short_names_identify_real_images() {
    for (alias, expected) in [
        ("ubuntu-rootfs-26.04", "Ubuntu 26.04"),
        ("alpine-3.24", "Alpine 3.24"),
        ("rockylinux-rockylinux-9", "Rocky Linux 9"),
        ("opensuse-leap-16.0", "openSUSE Leap 16.0"),
        (
            "ghcr.io-steelcrab-firecrab-demo-web-sha256-41496c33df82",
            "firecrab-demo-web 41496c33",
        ),
        ("ubuntu-sha256-0123456789ab", "Ubuntu 01234567"),
        ("node-22-alpine", "node-22-alpine"),
    ] {
        let (name, version, _) = name(alias, false);
        assert_eq!(format!("{name} {version}").trim(), expected);
    }
}

#[test]
fn missing_imports_after_a_restart_can_be_retried_and_fast_imports_need_no_second_tick() {
    let mock = Arc::new(Mock::without_images());
    let mut session = Session::new(mock, Jobs::Inline, Words::EN);
    session.open_images();
    session.imports.observe(
        Job {
            alias: "fedora-44".into(),
            reference: "fedora:44".into(),
            status: "running".into(),
            ..Default::default()
        },
        None,
    );
    session.open_images();
    assert!(session.imports.downloads[0].failed());
    session.add_image("fedora:44");
    assert!(session.imports.downloads.is_empty());
    assert_eq!(session.image_rows()[0].title(), "Fedora 44");
}

#[test]
fn cleanup_does_not_delete_a_shared_file_twice_or_an_image_kept_by_a_pool() {
    let mut a = image("debian-13", "a", 50);
    let mut b = image("debian-12", "b", 50);
    for row in [&mut a, &mut b] {
        row.files = vec![
            File {
                id: row.alias.clone(),
                bytes: 50,
            },
            File {
                id: "kernel".into(),
                bytes: 25,
            },
        ];
    }
    let library = Library {
        images: vec![a, b],
        pools: vec![Pool {
            template: "debian-13".into(),
            name: "workers".into(),
        }],
    };
    let rows = library.rows(&[], Words::EN);
    assert_eq!(bytes(&rows, false), 125);
    assert_eq!(bytes(&rows, true), 50);
}

#[test]
fn a_finished_snapshot_never_offers_a_retry_while_the_library_is_refreshing() {
    let mut state = State::default();
    let job = Job {
        reference: "fedora:44".into(),
        alias: "fedora-44".into(),
        status: "succeeded".into(),
        step: Some("finishing".into()),
        ..Default::default()
    };
    state.observe(job, Some("fedora:44".into()));
    assert!(!state.downloads[0].failed());
}

#[test]
fn an_expired_local_failure_leaves_the_list_after_ten_minutes() {
    let mut session = Session::new(Arc::new(Mock::without_images()), Jobs::Inline, Words::EN);
    session.add_image("bad address");
    assert!(session.imports.downloads[0].failed());
    let at = session.imports.downloads[0].lost.unwrap();
    session.imports.expire(at + Duration::from_secs(599));
    assert_eq!(session.imports.downloads.len(), 1);
    session.imports.expire(at + Duration::from_secs(600));
    assert!(session.imports.downloads.is_empty());
}

#[test]
fn joining_a_pinned_import_uses_the_new_sandbox_choice_without_losing_other_downloads() {
    let mut state = State::default();
    let job = Job {
        reference: "ubuntu@sha256:123456789abc".into(),
        alias: "ubuntu-sha256-123456789abc".into(),
        status: "running".into(),
        step: Some("downloading".into()),
        started_at_ms: Some(12),
        downloaded_bytes: Some(20),
        total_bytes: Some(100),
        ..Default::default()
    };
    state.observe(job.clone(), None);
    state.observe(
        Job {
            alias: "fedora-44".into(),
            reference: "fedora:44".into(),
            ..job.clone()
        },
        None,
    );
    state.observe(job, Some("ubuntu:latest".into()));
    assert_eq!(state.downloads.len(), 2);
    let joined = state.get("ubuntu:latest").unwrap();
    assert_eq!(joined.title().0, "Ubuntu 26.04");
    assert_eq!(joined.meter(Words::EN).fraction, Some(0.2));
}

fn running(reference: &str, alias: &str) -> Job {
    Job {
        reference: reference.into(),
        alias: alias.into(),
        status: "running".into(),
        step: Some("downloading".into()),
        downloaded_bytes: Some(25),
        total_bytes: Some(100),
        started_at_ms: Some(42),
        ..Default::default()
    }
}

#[test]
fn german_transfer_numbers_leave_the_minutes_abbreviation_intact() {
    let w = Words {
        lang: crate::lang::Lang::De,
    };
    let text = transfer(
        w,
        1_500_000_000,
        Some(2_000_000_000),
        Reading {
            bytes_per_second: Some(4_500_000.),
            remaining: Some(Remaining::Minutes(2)),
        },
    );
    assert_eq!(
        text.replace('\u{a0}', " "),
        "1,5 / 2,0 GB · 4,5 MB/s · Noch 2 Min."
    );
}

#[test]
fn a_kernel_before_the_image_shows_its_own_transfer_until_unpacking() {
    let mut state = State::default();
    let mut job = running("ubuntu:latest", "ubuntu-latest");
    job.step = Some("kernel".into());
    state.observe(job.clone(), None);
    let line = state.downloads[0].meter(Words::EN);
    assert_eq!(line.fraction, Some(0.25));
    assert!(!line.working);
    assert!(line.text.contains(Words::EN.t("simages.kernel")));
    job.step = Some("downloading".into());
    job.downloaded_bytes = Some(50);
    state.observe(job.clone(), None);
    assert_eq!(state.downloads[0].meter(Words::EN).fraction, Some(0.5));
    job.step = Some("unpacking".into());
    state.observe(job.clone(), None);
    job.step = Some("kernel".into());
    job.downloaded_bytes = Some(15);
    state.observe(job, None);
    let line = state.downloads[0].meter(Words::EN);
    assert_eq!(line.fraction, Some(1.));
    assert!(line.working);
}

#[test]
fn an_import_joined_under_a_shorter_spelling_has_one_live_row() {
    let mut state = State::default();
    let mut job = running("docker.io/library/fedora:latest", "fedora-latest");
    state.observe(job.clone(), None);
    let source = Some("fedora:latest".to_owned());
    state.observe(
        Job {
            reference: "fedora:latest".into(),
            ..Default::default()
        },
        source.clone(),
    );
    job.downloaded_bytes = Some(75);
    state.observe(job.clone(), source);
    state.observe(job, None);
    assert_eq!(state.downloads.len(), 1);
    assert_eq!(
        state
            .get("fedora:latest")
            .unwrap()
            .meter(Words::EN)
            .fraction,
        Some(0.75)
    );
}

fn threaded(mock: Arc<Mock>) -> (Session, std::sync::mpsc::Receiver<Msg>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |msg| tx.send(msg).unwrap()),
        refresh: std::sync::mpsc::channel().0,
    };
    (Session::new(mock, jobs, Words::EN), rx)
}

#[test]
fn a_local_import_stays_visible_until_the_installed_image_arrives() {
    let mock = Arc::new(Mock::without_images());
    let (mut session, replies) = threaded(mock.clone());
    let source = "fedora:44";
    session
        .imports
        .observe(running(source, "fedora-44"), Some(source.into()));
    session.image_reply(Reply::End(source.into(), Ok("fedora-44".into())));
    let reply = replies.recv().unwrap();
    let download = session.imports.get(source).unwrap();
    assert_eq!(download.job.step.as_deref(), Some("finishing"));
    assert!(!download.failed());
    let Msg::Images(reply) = reply else { panic!() };
    let Reply::Library(revision, _) = *reply else {
        panic!()
    };
    session.image_reply(Reply::Library(
        revision,
        Ok(Library {
            images: vec![image("fedora-44", "fedora", 50)],
            pools: vec![],
        }),
    ));
    assert!(session.imports.downloads.is_empty());
    assert_eq!(session.image_rows()[0].title(), "Fedora 44");
}

#[test]
fn a_slow_library_read_is_not_started_again_on_the_next_snapshot() {
    let mock = Arc::new(Mock::sample());
    let (mut session, replies) = threaded(mock.clone());
    let lock = mock.choices.lock().unwrap();
    session.imports.opened = true;
    session.imports.polling = true;
    session.sync_images();
    let during_read = Arc::strong_count(&mock);
    session.sync_images();
    let after_snapshot = Arc::strong_count(&mock);
    drop(lock);
    let _ = session.apply(replies.recv().unwrap());
    assert_eq!(during_read, after_snapshot);
    assert!(session.imports.loaded);
}

#[test]
fn deleting_clears_an_old_error_and_has_its_own_label() {
    let (mut session, replies) = threaded(Arc::new(Mock::without_images()));
    let alias = "fedora-44".to_string();
    session
        .imports
        .library
        .images
        .push(image(&alias, "root", 50));
    session
        .imports
        .errors
        .insert(alias.clone(), ("delete".into(), Instant::now()));
    session.delete_images(std::slice::from_ref(&alias));
    let _ = replies.recv().unwrap();
    let row = &session.image_rows()[0];
    assert_eq!(row.blocked.as_deref(), Some("Deleting"));
    assert_eq!(row.used, "Deleting");
    assert!(row.error.is_none());
}

#[test]
fn an_in_use_error_goes_away_when_the_sandbox_is_removed() {
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    session.open_images();
    let alias = session
        .image_rows()
        .into_iter()
        .find(|row| !row.unused())
        .unwrap()
        .alias;
    session.image_reply(Reply::Deleted(vec![(
        vec![alias.clone()],
        Some("in_use".into()),
    )]));
    assert!(session.imports.errors.contains_key(&alias));
    mock.state.lock().unwrap().as_mut().unwrap().vms.clear();
    let _ = session.refresh();
    assert!(!session.imports.errors.contains_key(&alias));
}

#[test]
fn a_delete_conflict_survives_the_old_sandbox_snapshot_until_the_next_refresh() {
    let mut session = Session::new(Arc::new(Mock::without_images()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    session.open_images();
    session.add_image("fedora:44");
    session.image_reply(Reply::Deleted(vec![(
        vec!["fedora-44".into()],
        Some("in_use".into()),
    )]));
    assert!(session.image_rows()[0].error.is_some());
    let _ = session.refresh();
    assert!(session.image_rows()[0].error.is_none());
}

#[test]
fn a_busy_delete_message_cannot_outlive_a_transient_conflict() {
    let mut session = Session::new(Arc::new(Mock::without_images()), Jobs::Inline, Words::EN);
    session.open_images();
    session.add_image("fedora:44");
    session.image_reply(Reply::Deleted(vec![(
        vec!["fedora-44".into()],
        Some("import_in_progress".into()),
    )]));
    assert!(session.image_rows()[0].error.is_some());
    session
        .imports
        .expire(Instant::now() + Duration::from_secs(31));
    assert!(session.image_rows()[0].error.is_none());
}
