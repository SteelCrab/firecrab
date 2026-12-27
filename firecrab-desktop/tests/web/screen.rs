use super::*;
use std::io::{BufRead, BufReader};

fn viewer(page: &Page, tab: &str) -> BufReader<TcpStream> {
    let mut stream = BufReader::new(page.begin(
        "GET /api/screen?vm=1",
        &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
        "",
    ));
    let mut data = String::new();
    while !data.ends_with("\r\n\r\n") {
        assert_ne!(stream.read_line(&mut data).unwrap(), 0);
        assert!(data.len() < 4096);
    }
    assert!(data.starts_with("HTTP/1.1 200"));
    assert!(data.contains("Cache-Control: no-store"));
    stream
}

/// The next status. Pictures and heartbeats keep the stream busy, so the time is checked here.
fn status(stream: &mut BufReader<TcpStream>) -> Value {
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(5), "no status");
        let mut head = [0; 4];
        stream.read_exact(&mut head).unwrap();
        let n = u32::from_le_bytes(head) as usize;
        assert!((1..=16_777_216).contains(&n));
        let mut data = vec![0; n];
        stream.read_exact(&mut data).unwrap();
        if data[0] == 0 {
            return serde_json::from_slice(&data[1..]).unwrap();
        }
    }
}

/// The status once the person holds the screen.
fn held(stream: &mut BufReader<TcpStream>) -> Value {
    let start = Instant::now();
    loop {
        let status = status(stream);
        if status["holder"] == "Person" {
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{status}");
    }
}

#[test]
fn the_screen_requires_the_session_and_a_tab_even_to_watch() {
    let page = Page::new(Mock::interactive());
    page.ready();
    for method in ["GET", "POST"] {
        assert_eq!(
            page.send(
                &format!("{method} /api/screen?vm=1"),
                &format!("Host: {}\r\nX-Firecrab-Tab: one\r\n", page.host),
                ""
            )
            .status,
            401
        );
        assert_eq!(
            page.send(
                &format!("{method} /api/screen?vm=1"),
                &format!(
                    "{}Origin: https://invalid.example\r\nX-Firecrab-Tab: one\r\n",
                    page.headers()
                ),
                ""
            )
            .status,
            403
        );
    }
    assert_eq!(page.get("/api/screen?vm=1").status, 400);
}

#[test]
fn both_tabs_see_the_picture_and_only_the_one_that_took_control_can_type() {
    let page = Page::new(Mock::interactive());
    page.ready();
    let mut one = viewer(&page, "first");
    let mut two = viewer(&page, "second");
    assert!(status(&mut one)["kind"] == "on");
    assert!(status(&mut two)["kind"] == "on");
    let send = |tab: &str, events: Value| {
        page.send(
            "POST /api/screen",
            &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
            &json!({"vm":"1","events":events}).to_string(),
        )
        .status
    };
    let key = json!([{"type":"key","key":97,"down":true}]);
    assert_eq!(send("first", key.clone()), 409);
    assert_eq!(send("first", json!([{"type":"take"}])), 200);
    let mine = held(&mut one);
    let other = held(&mut two);
    assert!(mine["mine"] == true && other["mine"] == false);
    assert_eq!(send("second", key.clone()), 409);
    assert_eq!(send("second", json!([{"type":"give"}])), 409);
    assert_eq!(send("second", json!([{"type":"take"}])), 409);
    assert_eq!(send("first", key), 200);
    assert_eq!(
        send("first", Value::Array(vec![json!({"type":"release"}); 65])),
        400
    );
    assert_eq!(
        send("first", json!([{"type":"release"},{"type":"give"}])),
        200
    );
}

#[test]
fn a_stopped_sandbox_does_not_start_a_screen_or_accept_input() {
    let page = Page::new(Mock::interactive());
    page.ready();
    let headers = format!("{}X-Firecrab-Tab: first\r\n", page.headers());
    assert_eq!(
        page.send(
            "POST /api/screen",
            &headers,
            &json!({"vm":"2","events":[{"type":"remove"}]}).to_string()
        )
        .status,
        409
    );
}

#[test]
fn a_hold_in_the_chat_applies_to_the_same_tab_in_the_screen() {
    let page = Page::new(Mock::interactive());
    let view = page.ready();
    let id = &view["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|head| head["holder"]["who"] == "Agent" && head["running"] == true)
        .unwrap()["id"];
    let mut first = viewer(&page, "first");
    let mut second = viewer(&page, "second");
    assert!(status(&mut first)["kind"] == "on");
    assert!(status(&mut second)["kind"] == "on");
    let act = |tab: &str, op: &str| {
        page.send(
            "POST /api/chat",
            &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
            &json!({"op":op,"chat":id}).to_string(),
        )
        .status
    };
    assert_eq!(act("first", "take"), 200);
    let a = held(&mut first);
    let b = held(&mut second);
    assert!(a["mine"] == true && b["mine"] == false);
    assert_eq!(act("second", "give"), 409);
    assert_eq!(act("first", "give"), 200);
}

#[test]
fn browser_input_survives_composition_and_missing_key_releases() {
    let result = std::process::Command::new("node")
        .arg("tests/web/input.cjs")
        .output();
    if let Err(error) = &result
        && error.kind() == std::io::ErrorKind::NotFound
    {
        eprintln!("Skipping input tests because Node is unavailable.");
        return;
    }
    let output = result.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn only_the_controlling_tab_can_release_its_hold_to_remove_the_screen() {
    let page = Page::new(Mock::interactive());
    page.ready();
    let mut viewer = viewer(&page, "first");
    assert_eq!(status(&mut viewer)["kind"], "on");
    let send = |tab: &str, event: &str| {
        page.send(
            "POST /api/screen",
            &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
            &json!({"vm":"1","events":[{"type":event}]}).to_string(),
        )
        .json()
    };
    send("first", "take");
    held(&mut viewer);
    assert!(send("second", "remove")["problem"].is_string());
    assert!(send("first", "remove")["problem"].is_null());
}
