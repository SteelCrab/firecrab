use super::*;
use crate::commands::Table;
use crate::guest::shell::Shell;
use crate::host::VmState;
use crate::mock::vm;
use std::net::TcpListener;

#[test]
fn remote_sandbox_ids_never_reach_the_local_service() {
    let temp = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let guests = Guests::at(temp.path().to_path_buf(), &url);
    let local = guests.access().unwrap();
    let table = Table::read(
        "host list",
        "NAME\tURL\tCURRENT\noffice\thttps://example.com\t*",
        "",
    )
    .unwrap();
    let place = Place::from(&vm("other", "remote", "ubuntu", VmState::Running));
    guests.destination(None, Some(&table));
    assert!(guests.access().is_none());
    assert!(matches!(
        guests.connect(place.clone(), false).reader(),
        Err(Lack::Elsewhere)
    ));
    assert!(matches!(
        local.command(&place, &[], false),
        Err(Lack::Elsewhere)
    ));
    assert!(listener.accept().is_err());
    guests.destination(None, None);
    assert!(guests.access().is_none());
    guests.destination(Some(&url), Some(&table));
    assert!(guests.access().is_some());
    let table = Table::read(
        "host list",
        &format!("NAME\tURL\tCURRENT\nhere\t{url}\t*"),
        "",
    )
    .unwrap();
    guests.destination(None, Some(&table));
    assert!(guests.access().is_some());
}

#[test]
fn an_app_worker_answers_the_next_request_after_a_panic() {
    let temp = tempfile::tempdir().unwrap();
    let guests = Guests::at(temp.path().to_path_buf(), "http://127.0.0.1:5523");
    let place = Place::from(&vm("invalid/id", "offline", "ubuntu", VmState::Running));
    let worker = guests
        .connect(place, false)
        .worker(guests.access().unwrap());
    let (tx, rx) = mpsc::channel::<bool>();
    worker
        .send(Request {
            create_menu: false,
            reply: Box::new(move |_| {
                drop(tx);
                panic!("test request")
            }),
        })
        .unwrap();
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    let (tx, rx) = mpsc::channel::<bool>();
    worker
        .send(Request {
            create_menu: false,
            reply: Box::new(move |reply| {
                let _ = tx.send(reply.is_err());
            }),
        })
        .unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true));
}
