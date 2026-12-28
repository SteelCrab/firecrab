use super::*;
use std::io::{BufRead, BufReader};

/// The sample page whose terminals run `program` on this computer.
fn page(program: &str) -> Page {
    let page = Page::new(Mock::sample());
    page.server
        .set_terminals(firecrab_desktop::mock::terminals(program));
    page.ready();
    page
}

fn tab(page: &Page, tab: &str) -> String {
    format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers())
}

fn input(page: &Page, from: &str, body: Value) -> Answer {
    page.send("POST /api/terminal", &tab(page, from), &body.to_string())
}

fn events(page: &Page, from: &str, id: u64, events: Value) {
    let answer = input(page, from, json!({"vm":"1","id":id,"events":events}));
    assert_eq!(answer.status, 200);
}

fn open(page: &Page, from: &str) -> u64 {
    let answer = input(
        page,
        from,
        json!({"vm":"1","events":[{"type":"open","rows":24,"cols":80}]}),
    );
    answer.json()["id"].as_u64().unwrap()
}

struct Watch {
    stream: BufReader<TcpStream>,
    rows: Vec<String>,
    /// The bytes and the rows of each frame so far.
    frames: Vec<(usize, usize)>,
}

fn watch(page: &Page, from: &str, id: u64) -> Watch {
    watch_in(page, from, "1", id)
}

fn watch_in(page: &Page, from: &str, vm: &str, id: u64) -> Watch {
    let mut stream = BufReader::new(page.begin(
        &format!("GET /api/terminal?vm={vm}&id={id}"),
        &tab(page, from),
        "",
    ));
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert_ne!(stream.read_line(&mut head).unwrap(), 0);
        assert!(head.len() < 4096);
    }
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Cache-Control: no-store"));
    Watch {
        stream,
        rows: Vec::new(),
        frames: Vec::new(),
    }
}

impl Watch {
    /// The next frame; heartbeats in between are skipped.
    fn frame(&mut self) -> Value {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(5), "no frame");
            let mut head = [0; 4];
            self.stream.read_exact(&mut head).unwrap();
            let n = u32::from_le_bytes(head) as usize;
            assert!((1..=16_777_216).contains(&n));
            let mut data = vec![0; n];
            self.stream.read_exact(&mut data).unwrap();
            if data[0] != 1 {
                assert_eq!(data, [2]);
                continue;
            }
            let frame: Value = serde_json::from_slice(&data[1..]).unwrap();
            if let Some(size) = frame.get("size") {
                self.rows = vec![String::new(); size[0].as_u64().unwrap() as usize];
            }
            for row in frame["rows"].as_array().unwrap() {
                let text = row[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|span| span[2].as_str().unwrap())
                    .collect::<String>();
                self.rows[row[0].as_u64().unwrap() as usize] = text.trim_end().into();
            }
            self.frames
                .push((n, frame["rows"].as_array().unwrap().len()));
            return frame;
        }
    }

    /// Frames until a row shows `text`.
    fn until(&mut self, text: &str) {
        let start = Instant::now();
        while !self.rows.iter().any(|row| row.contains(text)) {
            assert!(start.elapsed() < Duration::from_secs(5), "{:?}", self.rows);
            self.frame();
        }
    }
}

#[test]
fn two_pages_show_one_terminal_and_a_page_gets_only_the_rows_that_changed() {
    let page = page("printf 'ready\\r\\n'; exec cat");
    let id = open(&page, "a");
    let mut first = watch(&page, "a", id);
    first.until("ready");
    events(&page, "a", id, json!([{"type":"text","text":"hello"}]));
    first.until("hello");
    let mut second = watch(&page, "b", id);
    let whole = second.frame();
    assert_eq!(whole["size"], json!([24, 80]));
    assert_eq!(whole["rows"].as_array().unwrap().len(), 24);
    second.until("hello");
    events(&page, "b", id, json!([{"type":"text","text":" there"}]));
    first.until("hello there");
    second.until("hello there");
    assert!(first.frames.last().unwrap().1 <= 2, "{:?}", first.frames);
    // The list follows the terminals a few times a second.
    let state = page.wait(|s| s["vms"][0]["terminals"]["rows"][0]["state"] == "running");
    let rows = &state["state"]["vms"][0]["terminals"]["rows"];
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], id);
}

#[test]
fn the_keys_of_a_page_arrive_in_their_order() {
    let page = page("exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    let mut list = Vec::new();
    for i in 0..60 {
        list.push(match i % 3 {
            0 => json!({"type":"key","char":"a","text":"a"}),
            1 => json!({"type":"text","text":"b"}),
            _ => json!({"type":"paste","text":"c"}),
        });
    }
    events(&page, "a", id, Value::Array(list));
    for word in ["1", "2", "3", "4"] {
        events(&page, "a", id, json!([{"type":"text","text":word}]));
    }
    watch.until("1234");
    assert!(watch.rows[0].starts_with(&"abc".repeat(20)));
}

#[test]
fn every_request_has_its_limits() {
    let page = page("exec cat");
    let id = open(&page, "a");
    let bad = [
        json!({"vm":"1","events":[{"type":"open","rows":1,"cols":80}]}),
        json!({"vm":"1","events":[{"type":"open","rows":501,"cols":80}]}),
        json!({"vm":"1","events":[{"type":"open","rows":24,"cols":9}]}),
        json!({"vm":"1","events":[{"type":"open","rows":24,"cols":1001}]}),
        json!({"vm":"1","id":id,"events":[{"type":"size","rows":24,"cols":1001}]}),
        json!({"vm":"1","id":id,"events":[{"type":"text","text":"a\u{0}"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"key","name":"Enter","char":"a"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"key","name":"F13"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"key","char":"ab"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"wheel","lines":1001,"row":0,"col":0}]}),
        json!({"vm":"1","id":id,"events":[{"type":"pointer","button":"other","down":true,"motion":false,"row":0,"col":0}]}),
        json!({"vm":"1","id":id,"events":[{"type":"select","row":0,"col":0,"right":false,"how":"pages"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"other"}]}),
        json!({"vm":"1","id":id,"events":[{"type":"close","extra":1}]}),
        json!({"vm":"1","id":id,"events":[],"extra":1}),
        json!({"vm":"1","id":id,"events":vec![json!({"type":"unselect"}); 65]}),
        json!({"vm":"1","id":id,"events":[{"type":"paste","text":"x".repeat(1024 * 1024 + 1)}]}),
    ];
    for body in bad {
        assert_eq!(input(&page, "a", body).status, 400);
    }
    let paste = "x".repeat(1024 * 1024);
    let answer = input(
        &page,
        "a",
        json!({"vm":"1","id":id,"events":[{"type":"paste","text":paste}]}),
    );
    assert_eq!(answer.status, 200);
    for (body, status) in [
        (
            json!({"vm":"1","id":id + 100,"events":[{"type":"close"}]}),
            409,
        ),
        (
            json!({"vm":"9","events":[{"type":"open","rows":24,"cols":80}]}),
            409,
        ),
        (
            json!({"vm":"2","events":[{"type":"open","rows":24,"cols":80}]}),
            409,
        ),
    ] {
        assert_eq!(input(&page, "a", body).status, status);
    }
    // Nothing to read without the tab.
    let body = json!({"vm":"1","id":id,"events":[]}).to_string();
    assert_eq!(
        page.send("POST /api/terminal", &page.headers(), &body)
            .status,
        400
    );
    for line in [
        format!("GET /api/terminal?vm=1&id={id}"),
        "GET /api/terminal?vm=1".into(),
    ] {
        assert_eq!(page.send(&line, &page.headers(), "").status, 400);
    }
    let line = format!("GET /api/terminal?vm=1&id={}", id + 100);
    assert_eq!(page.send(&line, &tab(&page, "a"), "").status, 409);
    for line in ["PUT /api/terminal", "DELETE /api/terminal"] {
        assert_eq!(page.send(line, &tab(&page, "a"), "").status, 405);
    }
    let mut stream = page.socket();
    write!(
        stream,
        "POST /api/terminal HTTP/1.1\r\n{}Content-Length: {}\r\n\r\n",
        tab(&page, "a"),
        3 * 1024 * 1024
    )
    .unwrap();
    assert_eq!(Answer::read(stream).status, 413);
}

#[test]
fn a_page_without_the_secret_neither_reads_nor_types() {
    let page = page("printf 'secret output\\r\\n'; exec cat");
    let id = open(&page, "a");
    let host = format!("Host: {}\r\nX-Firecrab-Tab: a\r\n", page.host);
    for auth in [String::new(), "X-Firecrab: wrong\r\n".into()] {
        let headers = format!("{host}{auth}Content-Type: application/json\r\n");
        let read = page.send(&format!("GET /api/terminal?vm=1&id={id}"), &headers, "");
        assert_eq!(read.status, 401);
        // A large body is refused before it arrives.
        let mut stream = page.socket();
        write!(
            stream,
            "POST /api/terminal HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n",
            2 * 1024 * 1024
        )
        .unwrap();
        assert_eq!(Answer::read(stream).status, 401);
    }
    let mut watch = watch(&page, "a", id);
    watch.until("secret output");
}

#[test]
fn the_end_of_a_page_does_not_end_its_terminal() {
    let page = page("exec cat");
    let id = open(&page, "a");
    let mut first = watch(&page, "a", id);
    events(&page, "a", id, json!([{"type":"text","text":"kept"}]));
    first.until("kept");
    drop(first);
    std::thread::sleep(Duration::from_millis(100));
    events(&page, "a", id, json!([{"type":"text","text":" on"}]));
    let mut again = watch(&page, "a", id);
    again.until("kept on");
    let rows = &page.ready()["state"]["vms"][0]["terminals"]["rows"];
    assert_eq!(rows[0]["id"], id);
    events(&page, "a", id, json!([{"type":"close"}]));
    page.wait(|s| s["vms"][0]["terminals"]["rows"] == json!([]));
    // Its page hears the end.
    let start = Instant::now();
    loop {
        let mut byte = [0];
        match again.stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => panic!("{error}"),
        }
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_flood_keeps_frames_few_and_small_and_a_slow_page_holds_nobody() {
    let page = page("exec yes");
    let id = open(&page, "a");
    // This page never reads.
    let slow = watch(&page, "b", id);
    let mut fast = watch(&page, "a", id);
    fast.until("y");
    let start = Instant::now();
    let mut count = 0;
    while start.elapsed() < Duration::from_secs(1) {
        fast.frame();
        count += 1;
    }
    // Frames keep coming while the other page reads nothing, even on a busy computer.
    assert!((2..=70).contains(&count), "{count} frames in a second");
    assert!(
        fast.frames.iter().all(|(n, _)| *n < 64 * 1024),
        "{:?}",
        fast.frames
    );
    let asked = Instant::now();
    events(
        &page,
        "a",
        id,
        json!([{"type":"size","rows":30,"cols":100}]),
    );
    assert!(asked.elapsed() < Duration::from_secs(1));
    let start = Instant::now();
    while fast.frame().get("size").is_none() {
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    assert_eq!(fast.rows.len(), 30);
    drop(slow);
}

#[test]
fn terminal_opens_in_the_app_and_the_other_window_is_one_button_away() {
    let page = page("exec cat");
    let answer = page.post(json!({"action":"terminal","vm":"1"})).json();
    let id = answer["terminal"]["id"].as_u64().unwrap();
    assert_eq!(answer["terminal"]["vm"], "1");
    // The one used last stays.
    let again = page.post(json!({"action":"terminal","vm":"1"})).json();
    assert_eq!(again["terminal"], json!({"vm":"1"}));
    let state = page.wait(|s| s["vms"][0]["terminals"]["rows"][0]["id"] == id);
    assert_eq!(state["state"]["terminalsHere"], true);
    assert!(page.mock.asked().is_empty());
    page.act(json!({"action":"terminal","vm":"1","window":true}));
    assert!(matches!(&page.mock.asked()[..], [Action::Terminal { vm, folder: None }] if vm == "1"));
    // Off, the sandbox turns on first.
    let off = page.post(json!({"action":"terminal","vm":"2"})).json();
    assert_eq!(off["terminal"], json!({"vm":"2","waiting":true}));
    assert!(page.mock.asked().contains(&Action::Start("2".into())));
    let nav = page
        .send(
            "POST /api/nav",
            &tab(&page, "a"),
            &json!({"page":"sandbox","vm":"1","tab":"terminal"}).to_string(),
        )
        .json();
    assert_eq!(nav["tab"], "terminal");
}

#[test]
fn the_size_comes_from_the_page_that_typed_last() {
    let page = page("exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    events(&page, "a", id, json!([{"type":"text","text":"a"}]));
    watch.until("a");
    events(
        &page,
        "b",
        id,
        json!([{"type":"size","rows":30,"cols":100}]),
    );
    events(&page, "a", id, json!([{"type":"text","text":"b"}]));
    watch.until("ab");
    assert_eq!(watch.rows.len(), 24);
    events(&page, "b", id, json!([{"type":"text","text":"c"}]));
    let start = Instant::now();
    while watch.rows.len() != 30 {
        assert!(start.elapsed() < Duration::from_secs(5));
        watch.frame();
    }
    events(&page, "a", id, json!([{"type":"size","rows":20,"cols":90}]));
    events(&page, "a", id, json!([{"type":"text","text":"d"}]));
    while watch.rows.len() != 20 {
        assert!(start.elapsed() < Duration::from_secs(5));
        watch.frame();
    }
}

#[test]
fn a_sign_in_shows_only_its_own_address_and_a_new_one_takes_its_place() {
    let page =
        page("printf 'Open https://claude.ai/oauth/authorize?code=1 to sign in\\r\\n'; exec cat");
    assert!(
        page.server
            .sign_in("1", firecrab_desktop::ai::Provider::Claude)
    );
    let state = page.wait(|s| {
        s["vms"][0]["terminals"]["rows"][0]["link"] == "https://claude.ai/oauth/authorize?code=1"
    });
    let row = &state["state"]["vms"][0]["terminals"]["rows"][0];
    assert_eq!(row["kind"], "signIn");
    assert_eq!(row["name"], "Claude sign-in");
    assert!(!state["state"]["messages"].to_string().contains("claude.ai"));
    // Another sign-in takes the place of the first.
    assert!(
        page.server
            .sign_in("1", firecrab_desktop::ai::Provider::Claude)
    );
    let state = page.wait(|s| s["vms"][0]["terminals"]["rows"][0]["id"] != row["id"]);
    assert_eq!(
        state["state"]["vms"][0]["terminals"]["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Off, the sandbox has no terminal to sign in with.
    assert!(
        !page
            .server
            .sign_in("2", firecrab_desktop::ai::Provider::Claude)
    );
}

impl Watch {
    /// The next frame that sets `field`.
    fn until_field(&mut self, field: &str) -> Value {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(5), "no {field}");
            let frame = self.frame();
            if frame.get(field).is_some() {
                return frame;
            }
        }
    }
}

#[test]
fn a_selection_made_by_the_page_comes_back_to_it_with_its_copy() {
    let page = page("printf 'one two three\\r\\n'; exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    watch.until("one two three");
    events(
        &page,
        "a",
        id,
        json!([{"type":"select","row":0,"col":4,"right":false,"how":"words"}]),
    );
    let frame = watch.until_field("copy");
    assert_eq!(frame["copy"], "two");
    let styles = frame["styles"].as_array().unwrap();
    assert!(
        styles.iter().any(|s| s[2].as_u64().unwrap() & 32 != 0),
        "{frame}"
    );
    events(&page, "a", id, json!([{"type":"unselect"}]));
    assert_eq!(watch.until_field("copy")["copy"], Value::Null);
}

#[test]
fn the_history_scrolled_by_the_page_comes_back_to_it() {
    let page = page("seq 1 100 | tr '\\n' '+' | sed 's/+/\\r\\n/g'; exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    watch.until("100");
    events(
        &page,
        "a",
        id,
        json!([{"type":"wheel","lines":-10,"row":0,"col":0}]),
    );
    let frame = watch.until_field("scrolled");
    assert_eq!(frame["scrolled"], 10);
    assert!(
        !watch.rows.iter().any(|row| row == "100"),
        "{:?}",
        watch.rows
    );
}

#[test]
fn a_new_size_comes_back_while_the_program_prints_nothing() {
    let page = page("exec sleep 100");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    watch.until_field("size");
    events(
        &page,
        "a",
        id,
        json!([{"type":"size","rows":30,"cols":100}]),
    );
    assert_eq!(watch.until_field("size")["size"], json!([30, 100]));
}

#[test]
fn a_sandbox_that_does_not_answer_yet_shows_waiting_and_a_lack_shows_its_reason() {
    use firecrab_desktop::guest::shell::Lack;
    let rows = |lack: Lack| {
        let page = Page::new(Mock::sample());
        page.server
            .set_terminals(firecrab_desktop::mock::terminals_lacking(lack));
        page.ready();
        open(&page, "a");
        page.wait(|s| {
            let state = &s["vms"][0]["terminals"]["rows"][0]["state"];
            state == "waiting" || state == "lost"
        })["state"]["vms"][0]["terminals"]["rows"][0]
            .clone()
    };
    let waiting = rows(Lack::Starting);
    assert_eq!(waiting["state"], "waiting");
    let lost = rows(Lack::Busy);
    assert_eq!(lost["state"], "lost");
    assert!(
        lost["problem"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
}

#[test]
fn a_container_terminal_opens_in_the_app_and_answers_its_event() {
    let page = page("exec cat");
    let tab = format!("{}X-Firecrab-Tab: first\r\n", page.headers());
    let look = json!({"page":"sandbox","vm":"1","tab":"containers"});
    assert_eq!(
        page.send("POST /api/look", &tab, &look.to_string()).status,
        200
    );
    page.wait(|s| s["inside"]["vms"]["1"]["containers"]["state"] == "known");
    let task = json!({"action":"guest","vm":"1","task":{"kind":"terminal","name":"web"}});
    let asked = page.send("POST /api/action", &tab, &task.to_string());
    assert_eq!(
        asked.status,
        200,
        "{}",
        String::from_utf8_lossy(&asked.body)
    );
    let id = asked.json()["id"].clone();
    let found = |s: &Value| {
        s["inside"]["events"]
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|e| e["id"] == id && e["type"] == "terminal")
            })
            .cloned()
    };
    let event = found(&page.wait(|s| found(s).is_some())["state"]).unwrap();
    // The page opens it with the sandbox of the event.
    assert_eq!(event["vm"], "1");
    let id = event["terminal"].as_u64().unwrap();
    let state = page.wait(|s| s["vms"][0]["terminals"]["rows"][0]["id"] == id);
    let row = &state["state"]["vms"][0]["terminals"]["rows"][0];
    assert_eq!(row["kind"], "container");
    let mut watch = watch(&page, "first", id);
    events(&page, "first", id, json!([{"type":"text","text":"hi\r"}]));
    watch.until("hi");
}

#[test]
fn a_cursor_the_program_hid_keeps_its_place_and_says_so() {
    let page = page("printf 'one\\033[?25l'; exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    let mut cursor = Value::Null;
    let start = Instant::now();
    while !watch.rows.iter().any(|row| row == "one") || cursor.is_null() {
        assert!(start.elapsed() < Duration::from_secs(5));
        let frame = watch.frame();
        if let Some(at) = frame.get("cursor") {
            cursor = at.clone();
        }
    }
    assert_eq!(cursor, json!([0, 3, false, false]));
}

#[test]
fn the_end_of_the_history_comes_back_with_the_cursor() {
    let page = page("seq 1 100 | tr '\\n' '+' | sed 's/+/\\r\\n/g'; exec cat");
    let id = open(&page, "a");
    let mut watch = watch(&page, "a", id);
    watch.until("100");
    events(
        &page,
        "a",
        id,
        json!([{"type":"wheel","lines":-10,"row":0,"col":0}]),
    );
    let frame = watch.until_field("scrolled");
    assert_eq!(frame["scrolled"], 10);
    assert_eq!(frame["cursor"], Value::Null);
    events(&page, "a", id, json!([{"type":"end"}]));
    let frame = watch.until_field("scrolled");
    assert_eq!(frame["scrolled"], 0);
    assert_eq!(frame["cursor"][3], true);
}

#[test]
fn a_key_follows_the_system_of_the_page_not_of_the_server() {
    // Alt is Meta on a Linux page, whatever the server runs on.
    let page = page("printf 'ready\\r\\n'; head -c 2 | od -An -tx1 | tr -s ' '; exec cat");
    let id = open(&page, "a");
    let mut seen = watch(&page, "a", id);
    seen.until("ready");
    events(
        &page,
        "a",
        id,
        json!([{"type":"key","char":"b","text":"b","alt":true,"mac":false}]),
    );
    seen.until("1b 62");
    // Shift+F6 leaves only on other systems: a Mac page sends it to the program.
    let page = self::page("printf 'ready\\r\\n'; head -c 7 | od -An -tx1 | tr -s ' '; exec cat");
    let id = open(&page, "a");
    let mut seen = self::watch(&page, "a", id);
    seen.until("ready");
    events(
        &page,
        "a",
        id,
        json!([{"type":"key","name":"F6","shift":true,"mac":true}]),
    );
    seen.until("1b 5b 31 37 3b 32 7e");
}

#[test]
fn the_folder_menu_opens_another_chip_in_the_right_sandbox_only() {
    let page = page("exec cat");
    let first = open(&page, "a");
    let folder = page.mock.snapshot().unwrap().folders[0].folder.clone();
    let ask = |vm| page.post(json!({"action":"terminal","vm":vm,"folder":folder}));
    assert_eq!(ask("2").status, 400);
    let answer = ask("1").json();
    assert!(page.mock.asked().is_empty());
    let id = answer["terminal"]["id"].as_u64().unwrap();
    assert_ne!(first, id);
    let view = page.wait(|s| s["vms"][0]["terminals"]["rows"][1]["id"] == id);
    assert_eq!(
        view["state"]["vms"][0]["terminals"]["rows"][1]["name"],
        "hello"
    );
}

#[test]
fn a_command_has_a_private_terminal_stream_even_without_a_sandbox_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("firecrab");
    super::program::write_program(
        &program,
        "#!/bin/sh\nstty -echo; printf 'ready'; read -r word; stty size; exit 3\n",
    );
    let mut mock = Mock::sample();
    mock.program = Some(program);
    let page = Page::new(mock);
    page.catalog();
    let body = json!({"path":"shell","values":{"[NAME]":"dev"}});
    // Opening the form starts a reader that shares the service's terminals.
    let loaded = page
        .command("form", json!({"path":"shell","load":true}))
        .json();
    assert_eq!(loaded["terminal"], true);
    let run = page.command("run", body.clone()).json();
    assert!(run["id"].is_u64());
    let again = page.begin("POST /api/run", &page.headers(), &body.to_string());
    assert_eq!(
        Answer::read_with_error(again, Words::EN.t("command.busy").as_bytes()).status,
        409
    );
    let state = page.wait(|s| s["runs"]["shell"]["running"] == true);
    let id = state["state"]["runs"]["shell"]["terminal"]["id"]
        .as_u64()
        .unwrap();
    assert_eq!(
        page.mock.outside.load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    let route = format!("GET /api/terminal?vm=@command&id={id}");
    assert_ne!(page.send(&route, "", "").status, 200);
    assert_eq!(
        page.send(
            &format!("GET /api/terminal?vm=1&id={id}"),
            &tab(&page, "a"),
            ""
        )
        .status,
        409
    );
    let mut first = watch_in(&page, "a", "@command", id);
    first.until("ready");
    let send = |events| input(&page, "a", json!({"vm":"@command","id":id,"events":events})).status;
    for event in [
        json!({"type":"open","rows":20,"cols":80}),
        json!({"type":"close"}),
        json!({"type":"again"}),
    ] {
        assert_eq!(send(json!([event])), 409);
    }
    assert_eq!(send(json!([{"type":"size","rows":30,"cols":90}])), 200);
    let mut second = watch_in(&page, "b", "@command", id);
    second.until("ready");
    assert_eq!(
        send(json!([{"type":"text","text":"not-echoed"},{"type":"key","name":"Enter"}])),
        200
    );
    first.until("30 90");
    second.until("30 90");
    assert!(!first.rows.concat().contains("not-echoed"));
    let state = page.wait(|s| s["runs"]["shell"]["running"] == false);
    assert_eq!(
        state["state"]["runs"]["shell"]["status"],
        Words::EN.fill("term.ended", &[("code", "3")])
    );
    for hidden in ["not-echoed", "30 90", "ready30"] {
        assert!(!state.to_string().contains(hidden));
    }
    assert_eq!(
        page.command("output", json!({"path":"shell","id":run["id"]}))
            .status,
        409
    );
}

#[test]
fn only_the_failed_command_can_be_opened_outside_by_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut mock = Mock::sample();
    mock.program = Some(dir.path().join("missing"));
    let page = Page::new(mock);
    page.catalog();
    let mut body = json!({"path":"shell","values":{"[NAME]":"dev"}});
    let id = page.command("run", body.clone()).json()["id"]
        .as_u64()
        .unwrap();
    page.wait(|s| s["runs"]["shell"]["failedStart"] == true);
    body["window"] = (id + 1).into();
    assert_eq!(page.command("run", body.clone()).status, 409);
    body["window"] = id.into();
    assert_eq!(
        page.mock.outside.load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    let answer = page.command("run", body).json();
    if cfg!(target_os = "linux") && answer["error"] == Words::EN.t("command.no_terminal") {
        return;
    }
    assert!(answer["opened"].is_string());
    assert_eq!(
        page.mock.outside.load(std::sync::atomic::Ordering::Relaxed),
        1
    );
}

#[test]
fn a_finished_change_keeps_the_last_terminal_screen_on_its_form() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("firecrab");
    super::program::write_program(&exe, "#!/bin/sh\nprintf 'complete'; exit 0\n");
    let mut mock = Mock::sample();
    mock.program = Some(exe);
    let page = Page::new(mock);
    page.catalog();
    let body = json!({"path":"vm start","values":{"<VM>":"2","--json":"true"}});
    assert!(page.command("run", body).json()["id"].is_u64());
    let reply = page.wait(|s| s["runs"]["vm start"]["running"] == false);
    let run = &reply["state"]["runs"]["vm start"];
    assert_eq!(run["status"], Words::EN.t("term.done"));
    assert!(run["terminal"]["id"].is_u64());
    assert_eq!(run["changed"], false);
}

#[test]
fn the_update_warning_counts_a_sandbox_and_a_command_terminal_once_each() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("firecrab");
    super::program::write_program(&exe, "#!/bin/sh\nprintf 'waiting'; exec cat\n");
    let mut mock = Mock::sample();
    mock.program = Some(exe);
    let page = Page::new(mock);
    page.server
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    page.catalog();
    let id = open(&page, "a");
    let body = json!({"path":"shell","values":{"[NAME]":"dev"}});
    let result = page.command("run", body).json();
    let reply = page.wait(|s| s["runs"]["shell"]["running"] == true);
    assert_eq!(
        reply["state"]["updateWork"],
        Words::EN.count("term.quit", 2)
    );
    let stop = json!({"path":"shell","id":result["id"]});
    assert_eq!(page.command("stop", stop).status, 200);
    let reply = page.wait(|s| s["runs"]["shell"]["running"] == false);
    assert_eq!(
        reply["state"]["updateWork"],
        Words::EN.count("term.quit", 1)
    );
    events(&page, "a", id, json!([{"type":"close"}]));
    page.wait(|s| s["updateWork"].is_null());
}
