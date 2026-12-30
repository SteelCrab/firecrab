//! The browser, seen from the other end of a local connection.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use firecrab_desktop::host::{
    Action, Host, Keep, Network, NewSandbox, SandboxImage, Snapshot, Trouble, VmState,
};
use firecrab_desktop::mock::Mock;
use firecrab_desktop::settings::{Settings, Store};
use firecrab_desktop::web::Server;
use firecrab_desktop::words::{Words, label};
use serde_json::{Value, json};

struct Page {
    server: Server,
    mock: Arc<Mock>,
    host: String,
    secret: String,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn read(stream: TcpStream) -> Self {
        Self::read_with_error(stream, b"")
    }

    fn read_with_error(mut stream: TcpStream, error: &[u8]) -> Self {
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let end = bytes
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .unwrap();
        let head = std::str::from_utf8(&bytes[..end]).unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        for header in [
            "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            "X-Content-Type-Options: nosniff",
            "Referrer-Policy: no-referrer",
            "Cache-Control: no-store",
            "Cross-Origin-Resource-Policy: same-origin",
            "Cross-Origin-Opener-Policy: same-origin",
        ] {
            assert!(head.lines().any(|line| line == header), "{header}");
        }
        for name in ["access-control-", "set-cookie:"] {
            assert!(!head.to_lowercase().contains(name));
        }
        let body = bytes[end + 4..].to_vec();
        if status >= 400 {
            assert!(body == error);
        }
        Self { status, body }
    }

    fn json(self) -> Value {
        assert_eq!(self.status, 200);
        serde_json::from_slice(&self.body).unwrap()
    }
}

fn key(address: &str) -> &str {
    let key = address.split_once('#').unwrap().1;
    assert_eq!(URL_SAFE_NO_PAD.decode(key).unwrap().len(), 32);
    key
}

impl Page {
    fn new(mock: Mock) -> Self {
        Self::start(mock, Store::sample(), false)
    }

    fn start(mock: Mock, store: Store, korean: bool) -> Self {
        let mock = Arc::new(mock);
        let server = Server::start(
            mock.clone(),
            store,
            if korean { Words::KO } else { Words::EN },
            0,
        )
        .unwrap();
        let address = server.address();
        assert!(address.starts_with("http://127.0.0.1:"));
        let host = address[7..].split_once('/').unwrap().0.to_owned();
        let mut page = Self {
            server,
            mock,
            host,
            secret: String::new(),
        };
        let secret = page.open(key(&address)).json();
        page.secret = secret["secret"].as_str().unwrap().to_owned();
        assert_eq!(URL_SAFE_NO_PAD.decode(&page.secret).unwrap().len(), 32);
        assert!(page.secret != key(&address));
        page
    }

    fn socket(&self) -> TcpStream {
        let stream = TcpStream::connect(&self.host).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        stream
    }

    fn begin(&self, line: &str, headers: &str, body: &str) -> TcpStream {
        let mut stream = self.socket();
        // In one write: a body that comes after a refusal resets the connection.
        let request = format!(
            "{line} HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        stream
    }

    fn send(&self, line: &str, headers: &str, body: &str) -> Answer {
        Answer::read(self.begin(line, headers, body))
    }

    fn headers(&self) -> String {
        format!(
            "Host: {}\r\nX-Firecrab: {}\r\nContent-Type: application/json\r\n",
            self.host, self.secret
        )
    }

    fn open(&self, key: &str) -> Answer {
        self.send(
            "POST /api/open",
            &format!("Host: {}\r\nContent-Type: application/json\r\n", self.host),
            &json!({"key":key}).to_string(),
        )
    }

    fn get(&self, path: &str) -> Answer {
        self.send(&format!("GET {path}"), &self.headers(), "")
    }

    fn post(&self, action: Value) -> Answer {
        self.send("POST /api/action", &self.headers(), &action.to_string())
    }

    fn act(&self, action: Value) {
        assert_eq!(self.post(action).status, 200);
    }

    fn wait(&self, until: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        let mut seen = 0;
        loop {
            let response = self.get(&format!("/api/state?seen={seen}")).json();
            if until(&response["state"]) {
                return response;
            }
            seen = response["version"].as_u64().unwrap();
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    fn ready(&self) -> Value {
        self.wait(|state| state["vms"].is_array())
    }
}

#[test]
fn only_the_last_eight_unused_addresses_open_the_app_once() {
    let page = Page::new(Mock::sample());
    let old = page.server.address();
    let next = (0..8).map(|_| page.server.address()).collect::<Vec<_>>();
    assert_eq!(page.open(key(&old)).status, 401);
    for address in next {
        let result = page.open(key(&address)).json();
        assert!(result["secret"] == page.secret);
        assert_eq!(page.open(key(&address)).status, 401);
    }
    let other = Page::new(Mock::sample());
    assert_eq!(other.open(key(&page.server.address())).status, 401);
    assert!(page.secret != other.secret);
}

#[test]
fn twenty_wrong_keys_block_only_wrong_keys() {
    let page = Page::new(Mock::sample());
    for _ in 0..20 {
        assert_eq!(page.open("wrong").status, 401)
    }
    assert_eq!(page.open("wrong").status, 429);
    let address = page.server.address();
    assert_eq!(page.open(key(&address)).status, 200);
    assert_eq!(page.open(key(&address)).status, 429);
    assert_eq!(page.get("/api/state").status, 200);
}

#[test]
fn every_request_checks_the_host_and_origin() {
    let page = Page::new(Mock::sample());
    let local = page.host.replace("127.0.0.1", "localhost");
    for host in [&page.host, &local] {
        let headers = format!("Host: {host}\r\nOrigin: http://{host}\r\n");
        assert_eq!(page.send("GET /", &headers, "").status, 200);
    }
    for bad in [
        String::new(),
        "Host: localhost\r\n".into(),
        "Host: 127.0.0.1:0\r\n".into(),
        format!("Host: {}.invalid\r\n", page.host),
        format!("Host: {}\r\nHost: bad\r\n", page.host),
        format!("Host: {}\r\nOrigin: http://{local}\r\n", page.host),
        format!("Host: {}\r\nOrigin: null\r\n", page.host),
        format!("Host: {}\r\nOrigin: https://{}\r\n", page.host, page.host),
        format!(
            "Host: {}\r\nOrigin: http://{}\r\nOrigin: null\r\n",
            page.host, page.host
        ),
    ] {
        for line in ["GET /app.js", "POST /api/open", "GET /api/state"] {
            assert_eq!(page.send(line, &bad, "").status, 403);
        }
    }
}

#[test]
fn only_the_page_and_its_files_are_public() {
    let page = Page::new(Mock::sample());
    let host = format!("Host: {}\r\n", page.host);
    for path in ["/", "/app.css", "/app.js", "/icon.png"] {
        let result = page.send(&format!("GET {path}"), &host, "");
        assert_eq!(result.status, 200);
        assert!(!String::from_utf8_lossy(&result.body).contains(&page.secret));
    }
    for line in [
        "GET /api/state",
        "GET /api/words",
        "GET /api/films",
        "GET /api/ping",
        "POST /api/action",
        "GET /api/other",
    ] {
        for auth in [
            String::new(),
            "X-Firecrab: wrong\r\n".into(),
            format!("X-Firecrab: {}\r\nX-Firecrab: fake\r\n", page.secret),
        ] {
            assert_eq!(page.send(line, &format!("{host}{auth}"), "").status, 401);
        }
    }
    assert_eq!(page.get("/api/ping").status, 204);
    for path in ["/api/other", "/other", "/../Cargo.toml"] {
        assert_eq!(page.get(path).status, 404);
    }
    for line in [
        "PUT /",
        "OPTIONS /api/action",
        "GET /api/action",
        "POST /api/state",
        "GET /api/open",
    ] {
        assert_eq!(page.send(line, &page.headers(), "").status, 405);
    }
}

#[test]
fn posts_need_json_and_a_known_bounded_length() {
    let page = Page::new(Mock::sample());
    let auth = format!("Host: {}\r\nX-Firecrab: {}\r\n", page.host, page.secret);
    let line = "POST /api/action";
    for kind in ["", "text/plain", "application/jsonp"] {
        let headers = format!("{auth}Content-Type: {kind}\r\n");
        for line in [line, "POST /api/open"] {
            assert_eq!(page.send(line, &headers, "{}").status, 415);
        }
    }
    for extra in ["Content-Length: 4", "Transfer-Encoding: chunked"] {
        let headers = format!("{}{extra}\r\n", page.headers());
        assert_eq!(page.send(line, &headers, "{}").status, 400);
    }
    assert_eq!(page.send(line, &page.headers(), "broken").status, 400);
    let mut good = r#"{"action":"retry"}"#.to_owned();
    good.push_str(&" ".repeat(65536 - good.len()));
    assert_eq!(page.send(line, &page.headers(), &good).status, 200);
    let mut stream = page.socket();
    write!(
        stream,
        "{line} HTTP/1.1\r\n{}Content-Length: 65537\r\n\r\n",
        page.headers()
    )
    .unwrap();
    assert_eq!(Answer::read(stream).status, 413);
}

#[test]
fn invalid_requests_are_refused_before_the_body_arrives() {
    let page = Page::new(Mock::sample());
    for (line, auth, status) in [
        ("GET /", false, 400),
        ("GET /api/state", true, 400),
        ("POST /api/action", false, 401),
        ("POST /api/unknown", true, 404),
        ("PUT /api/action", true, 405),
    ] {
        let mut stream = page.socket();
        let headers = if auth {
            page.headers()
        } else {
            format!("Host: {}\r\nContent-Type: application/json\r\n", page.host)
        };
        write!(
            stream,
            "{line} HTTP/1.1\r\n{headers}Content-Length: 100\r\n\r\n"
        )
        .unwrap();
        assert_eq!(Answer::read(stream).status, status);
    }
}

#[test]
fn two_waiting_tabs_and_unfinished_requests_leave_room_for_another() {
    let page = Page::new(Mock::sample());
    let state = page.ready();
    let line = format!("GET /api/state?seen={}", state["version"]);
    let mut slow = page.socket();
    write!(slow, "GET / HTTP/1.1\r\nHost: ").unwrap();
    let mut partial = page.socket();
    write!(
        partial,
        "POST /api/action HTTP/1.1\r\n{}Content-Length: 65000\r\n\r\n{{",
        page.headers()
    )
    .unwrap();
    let two = [(); 2].map(|_| page.begin(&line, &page.headers(), ""));
    assert_eq!(page.ready(), state);
    page.act(json!({"action":"tips","on":false}));
    for tab in two {
        let next = Answer::read(tab).json();
        assert!(next["version"].as_u64() > state["version"].as_u64());
        assert_eq!(next["state"]["tips"], false);
    }
    let port = page.host.split_once(':').unwrap().1.parse().unwrap();
    let same = Server::start(page.mock.clone(), Store::sample(), Words::EN, port);
    assert!(same.err().unwrap().contains("already in use"));
    let waiting = page.begin(
        &format!("GET /api/state?seen={}", page.ready()["version"]),
        &page.headers(),
        "",
    );
    drop(page);
    for mut stream in [waiting, slow, partial] {
        match stream.read(&mut [0]) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("the server left a request open: {other:?}"),
        }
    }
}

#[test]
fn the_first_steps_and_tips_use_the_language_of_the_server() {
    for korean in [true, false] {
        let page = Page::start(
            Mock::new(Ok(Snapshot::default())),
            Store::memory(Settings::default()),
            korean,
        );
        let w = if korean { Words::KO } else { Words::EN };
        let index = String::from_utf8(page.get("/").body).unwrap();
        assert!(index.contains(if w == Words::KO {
            "lang=\"ko\""
        } else {
            "lang=\"en\""
        }));
        let words = page.get("/api/words").json();
        assert_eq!(
            words["NEW"],
            if w == Words::KO {
                "새 샌드박스"
            } else {
                "New sandbox"
            }
        );
        let films = &words["films"];
        assert_eq!(
            films["scenes"]["network"]["steps"][0][1],
            "scene.network.step1"
        );
        assert_eq!(
            films["labels"]["scene.network.step1"],
            w.t("scene.network.step1")
        );
        for key in ["container", "app"] {
            assert_eq!(films["scenes"][key]["key"], key);
        }
        assert!(films["scenes"].get("ai/all").is_none());
        let ai = page.get("/api/films").json();
        assert!(ai["scenes"].get("container").is_none());
        for key in ["ai/all", "use/ctl", "ai/work", "use/work"] {
            assert_eq!(ai["scenes"][key]["key"], key);
        }
        assert_eq!(ai["labels"]["scene.card.pause"], w.t("scene.card.pause"));
        for key in ["ai/auto", "use/auto"] {
            assert!(ai["scenes"].get(key).is_none(), "{key}");
        }
        assert!(ai["scenes"].get("use/acct").is_none());
        assert!(index.contains("film-crab"));
        assert_eq!(words["logos"]["ubuntu"]["dark"], "#f0683a");
        assert_eq!(words["sizes"][1]["disk"], 16);
        assert_eq!(
            words["pages"][0][0],
            if w == Words::KO {
                "Firecrab에 오신 것을 환영합니다"
            } else {
                "Welcome to Firecrab"
            }
        );
        let first = page.ready();
        let first = &first["state"];
        assert!(first.get("logos").is_none());
        assert_eq!(first["guide"], true);
        assert!(first["tip"].is_null());
        assert_eq!(first["notice"]["title"], w.first().0);
        page.act(json!({"action":"guided"}));
        let read = || page.ready()["state"]["tip"].clone();
        let tip = read();
        assert!(tip.is_string());
        page.act(json!({"action":"tip", "back":false}));
        assert_ne!(read(), tip);
        page.act(json!({"action":"tip", "back":true}));
        assert_eq!(read(), tip);
        page.act(json!({"action":"showTip", "open":false}));
        assert!(read().is_null());
        page.act(json!({"action":"showTip", "open":true}));
        assert_eq!(read(), tip);
    }
}

#[test]
fn turning_off_hides_the_address_and_allows_deleting() {
    let page = Page::new(Mock::sample());
    assert!(page.ready()["state"]["vms"][0]["stopQuestion"].is_null());
    assert_eq!(
        page.ready()["state"]["vms"][0]["facts"][4][1],
        "172.31.240.10"
    );
    for ask in [
        json!({"action":"delete","vm":"1"}),
        json!({"action":"service"}),
        json!({"action":"stop","vm":"unknown"}),
        json!({"action":"stop","vm":"1","args":["--help"]}),
        json!({"action":"run","program":"firecrab"}),
    ] {
        assert_eq!(page.post(ask).status, 400);
    }
    assert!(page.mock.asked().is_empty());
    page.act(json!({"action":"stop","vm":"1"}));
    let off = page.wait(|s| s["vms"][0]["can"]["start"] == true);
    assert_eq!(off["state"]["vms"][0]["facts"][4][1], "None");
    page.act(json!({"action":"start","vm":"1"}));
    page.wait(|s| s["vms"][0]["prompt"] == true);
    page.act(json!({"action":"terminal","vm":"2","window":true}));
    let message = page.wait(|s| s["messages"][0]["text"] == "A terminal window is open.");
    page.act(json!({"action":"dismiss","id":message["state"]["messages"][0]["id"]}));
    assert_eq!(page.ready()["state"]["messages"], json!([]));
    page.wait(|s| s["vms"][1]["can"]["stop"] == true);
    page.act(json!({"action":"stop","vm":"2"}));
    page.wait(|s| s["vms"][1]["can"]["delete"] == true);
    page.act(json!({"action":"delete","vm":"2"}));
    page.wait(|s| s["vms"].as_array().is_some_and(|vms| vms.len() == 2));
    assert_eq!(page.post(json!({"action":"start","vm":"2"})).status, 400);
    assert_eq!(
        page.mock.asked(),
        [
            Action::Stop("1".into()),
            Action::Start("1".into()),
            Action::Terminal {
                vm: "2".into(),
                folder: None
            },
            Action::Stop("2".into()),
            Action::Delete("2".into()),
        ]
    );
}

#[test]
fn old_versions_require_a_stop_confirmation_and_explain_it_to_an_old_tab() {
    for korean in [false, true] {
        let mock = Mock::with_notice();
        {
            let mut state = mock.state.lock().unwrap();
            let snapshot = state.as_mut().unwrap();
            snapshot.abilities.orderly_stop = false;
            snapshot.vms[2].state = VmState::Paused;
        }
        let page = Page::start(mock, Store::sample(), korean);
        let words = if korean { Words::KO } else { Words::EN };
        let vms = &page.ready()["state"]["vms"];
        let (title, warning) = words.stop("dev");
        assert_eq!(vms[0]["stopQuestion"], json!([title, warning]));
        assert!(vms[1]["stopQuestion"].is_null());
        assert_eq!(vms[2]["stopQuestion"], json!(words.stop("web-test")));
        assert_eq!(page.post(json!({"action":"stop","vm":"1"})).status, 428);
        let refused = page.ready();
        assert_eq!(
            refused["state"]["messages"][0]["text"],
            format!("{title} {warning}")
        );
        assert!(page.mock.asked().is_empty());
        let confirm = json!({"action":"stop","vm":"1","confirmed":true});
        let hold = page.mock.failure.lock().unwrap();
        page.act(confirm.clone());
        let busy = page.wait(|s| s["vms"][0]["busy"] == true);
        assert_eq!(busy["state"]["vms"][0]["notices"], vms[0]["notices"]);
        assert_eq!(busy["state"]["vms"][0]["can"]["stop"], false);
        assert_eq!(page.post(confirm.clone()).status, 200);
        drop(hold);
        let off = page.wait(|s| s["vms"][0]["can"]["delete"] == true);
        let dev = &off["state"]["vms"][0];
        assert!(dev["stopQuestion"].is_null());
        assert_eq!(page.post(confirm.clone()).status, 200);
        let (title, text) = words.delete("dev");
        let loss = words.of(label::FOLDER_LOSS);
        assert_eq!(dev["delete"], json!([title, format!("{text} {loss}")]));
        assert_eq!(vms[1]["delete"], json!(words.delete("legacy")));
        page.act(json!({"action":"delete","vm":"1"}));
        page.wait(|s| s["vms"][0]["id"] == "2");
        assert_eq!(page.post(confirm).status, 400);
        page.act(json!({"action":"stop","vm":"3","confirmed":true}));
        page.wait(|s| s["vms"][1]["off"] == true);
        assert_eq!(
            page.mock.asked(),
            [
                Action::Stop("1".into()),
                Action::Delete("1".into()),
                Action::Stop("3".into())
            ]
        );
    }
}

#[test]
fn a_language_change_updates_the_open_browser_and_keeps_its_sandbox() {
    let page = Page::new(Mock::interactive());
    let first = page.ready();
    assert_eq!(first["state"]["sample"], "Sample");
    assert_eq!(
        page.post(json!({"action":"language", "tag":"not-a-tag"}))
            .status,
        400
    );
    for (tag, name, label) in [("ko", "한국어", "예시"), ("en", "English", "Sample")] {
        page.act(json!({"action":"language","tag":tag}));
        let answer = page.wait(|s| s["lang"] == tag && s["language"] == tag);
        assert_eq!(answer["state"]["sample"], label);
        assert_eq!(
            answer["state"]["vms"][0]["id"],
            first["state"]["vms"][0]["id"]
        );
        let words = page.get("/api/words").json();
        let films = page.get("/api/films").json();
        assert_eq!(films["lang"], tag);
        assert_eq!(
            films["labels"]["scene.card.play"],
            words["films"]["labels"]["scene.card.play"]
        );
        assert_eq!(words["languageName"], name);
        assert_eq!(words["dir"], "ltr");
        assert_eq!(words["lang"], tag);
    }
    assert!(page.mock.asked().is_empty());
}

#[test]
fn a_startup_reason_and_the_previous_stop_stay_visible_in_order() {
    for korean in [false, true] {
        let mock = Mock::with_notice();
        let detail = "cannot start <b>dev</b>";
        {
            let mut state = mock.state.lock().unwrap();
            let vm = &mut state.as_mut().unwrap().vms[0];
            vm.state = VmState::Error;
            vm.startup_error = Some(detail.into());
        }
        let page = Page::start(mock, Store::sample(), korean);
        let words = if korean { Words::KO } else { Words::EN };
        let state = page.ready();
        let vms = &state["state"]["vms"];
        assert_eq!(vms[1]["notices"], json!([]));
        let reason = if words == Words::KO {
            "켜지 못했습니다: cannot start <b>dev</b>"
        } else {
            "It could not turn on: cannot start <b>dev</b>"
        };
        let notices = &vms[0]["notices"];
        assert_eq!(notices.as_array().unwrap().len(), 2);
        assert_eq!(notices[0], format!("dev · {reason}"));
        assert!(
            notices[1]
                .as_str()
                .unwrap()
                .contains(if words == Words::KO {
                    "강제로"
                } else {
                    "by force"
                })
        );
        *page.mock.failure.lock().unwrap() = Some(detail.into());
        page.act(json!({"action":"start","vm":"1"}));
        let failed = page.wait(|s| s["messages"][0]["failed"] == true);
        assert_eq!(failed["state"]["messages"][0]["text"], detail);
        assert_eq!(failed["state"]["vms"][0]["notices"], *notices);
    }
}

fn first_sandbox(korean: bool) -> (Page, Value) {
    let page = Page::start(Mock::without_images(), Store::sample(), korean);
    page.ready();
    page.act(json!({"action":"choices"}));
    let loaded = page.wait(|s| s["choices"].is_object());
    let first = &loaded["state"]["choices"]["images"][0];
    let w = if korean { Words::KO } else { Words::EN };
    assert_eq!(first["key"], "download:ubuntu:latest");
    assert_eq!(
        first["name"],
        if w == Words::KO {
            "Ubuntu (내려받기)"
        } else {
            "Ubuntu (download)"
        }
    );
    assert_eq!(first["min"], 0);
    let form = json!({"action":"create","name":"dev","cpu":2,"memory":4,"disk":16,
                      "image":first["key"],"network":"n1"});
    (page, form)
}

#[test]
fn a_single_create_downloads_linux_then_makes_the_first_sandbox() {
    for korean in [false, true] {
        let (page, form) = first_sandbox(korean);
        let download = page.mock.download_failure.lock().unwrap();
        let create = page.mock.failure.lock().unwrap();
        page.act(form);
        let w = if korean { Words::KO } else { Words::EN };
        let state = page.wait(|s| s["creating"] == true);
        let stage = &state["state"];
        let downloading = w.downloading("dev", "Ubuntu");
        let hint = firecrab_desktop::create::sources(&[])[0].hint(w).unwrap();
        assert_eq!(stage["making"], downloading);
        assert_eq!(stage["choices"]["images"][0]["hint"], hint);
        assert_eq!(
            stage["notice"]["text"],
            w.fill(
                "sandbox.downloading_long",
                &[("name", "dev"), ("distro", "Ubuntu")]
            )
        );
        assert_eq!(stage["notice"]["busy"], true);
        assert_eq!(
            stage["notice"]["button"],
            if w == Words::KO {
                "만드는 중"
            } else {
                "Creating"
            }
        );
        drop(download);
        let state = page.wait(|s| s["making"] == w.making("dev"));
        assert_eq!(state["state"]["notice"]["text"], w.making("dev"));
        drop(create);
        let ready = page.wait(|s| s["vms"][0]["name"] == "dev" && s["creating"] == false);
        assert!(ready["state"]["making"].is_null());
        let asked = page.mock.asked();
        let [Action::Create(new)] = &asked[..] else {
            panic!("expected one creation, got {asked:?}");
        };
        assert_eq!(
            new.image,
            Some(SandboxImage::Download("Ubuntu", "ubuntu:latest"))
        );
        let loaded = page.wait(|s| s["choices"]["images"][0]["key"] == "image:ubuntu-latest");
        assert!(loaded["state"]["choices"]["images"][0]["hint"].is_null());
    }
}

#[test]
fn a_failed_download_shows_the_error_once_and_offers_creation_again() {
    for korean in [false, true] {
        let (page, form) = first_sandbox(korean);
        let error = "registry unavailable <test>";
        *page.mock.download_failure.lock().unwrap() = Some(error.into());
        page.act(form);
        let failed = page.wait(|s| s["creation"] == 1);
        let state = &failed["state"];
        assert_eq!(state["messages"].as_array().unwrap().len(), 1);
        assert_eq!(state["messages"][0]["text"], error);
        assert_eq!(state["messages"][0]["failed"], true);
        assert!(state["making"].is_null());
        assert_eq!(state["notice"]["busy"], false);
        assert_eq!(
            state["notice"]["text"],
            (if korean { Words::KO } else { Words::EN }).first().1
        );
        assert!(page.mock.choices.lock().unwrap().images.is_empty());
    }
}

#[test]
fn moving_sandboxes_wait_and_failures_keep_the_commands_own_words() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopping;
    let page = Page::new(mock);
    page.ready();
    page.act(json!({"action":"stop","vm":"1"}));
    for action in ["start", "delete", "terminal"] {
        assert_eq!(page.post(json!({"action":action,"vm":"1"})).status, 400);
    }
    *page.mock.failure.lock().unwrap() = Some("disk full <script>".into());
    page.act(json!({"action":"start","vm":"2"}));
    let answer = page.wait(|s| s["messages"][0]["failed"] == true);
    assert_eq!(answer["state"]["messages"][0]["text"], "disk full <script>");
    assert_eq!(page.mock.asked(), [Action::Start("2".into())]);
}

#[test]
fn a_new_sandbox_uses_only_a_free_name_and_a_size_from_the_lists() {
    let page = Page::new(Mock::sample());
    assert_eq!(page.ready()["state"]["name"], "dev-2");
    page.act(json!({"action":"choices"}));
    page.wait(|s| s["choices"].is_object());
    let form = json!({"action":"create","name":"dev-2","cpu":2,"memory":4,"disk":16,
        "image":"image:ubuntu-26.04"});
    for (key, bad) in [
        ("name", json!("dev")),
        ("name", json!("--option")),
        ("name", json!("a".repeat(64))),
        ("cpu", json!(33)),
        ("memory", json!(33)),
        ("disk", json!(4096)),
        ("image", json!("ubuntu")),
        ("network", json!("unknown")),
        ("image", Value::Null),
    ] {
        let mut ask = form.clone();
        ask[key] = bad;
        assert_eq!(page.post(ask).status, 400);
    }
    assert!(page.mock.asked().is_empty());
    page.act(form);
    page.wait(|s| s["vms"][3]["name"] == "dev-2");
    assert_eq!(
        page.mock.asked(),
        [Action::Create(NewSandbox {
            name: "dev-2".into(),
            cpu: 2,
            ram_mib: 4096,
            disk_gb: 16,
            image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
            network: None,
        })]
    );
}

#[test]
fn the_browser_starts_an_old_sandbox_before_opening_the_terminal() {
    let page = Page::new(Mock::basic());
    page.ready();
    page.act(json!({"action":"terminal","vm":"2","window":true}));
    page.wait(|s| s["messages"][0]["text"] == "A terminal window is open.");
    assert_eq!(
        page.mock.asked(),
        [
            Action::Start("2".into()),
            Action::Terminal {
                vm: "2".into(),
                folder: None
            }
        ]
    );
}

#[test]
fn creating_in_the_browser_keeps_a_different_network() {
    let mock = Mock::sample();
    mock.choices.lock().unwrap().networks.push(Network {
        id: "work".into(),
        name: "work".into(),
    });
    let page = Page::new(mock);
    page.ready();
    page.act(json!({"action":"choices"}));
    page.wait(|s| {
        s["choices"]["networks"]
            .as_array()
            .is_some_and(|n| n.len() == 2)
    });
    page.act(
        json!({"action":"create","name":"box","cpu":2,"memory":4,"disk":16,
                    "image":"download:fedora:latest","network":"work"}),
    );
    page.wait(|s| s["vms"][3]["name"] == "box");
    assert!(matches!(
        page.mock.asked().as_slice(),
        [Action::Create(new)] if new.network.as_deref() == Some("work")
    ));
}

#[test]
fn only_offered_images_networks_and_downloads_can_be_used() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().images[0].min_disk_gb = 32;
    let page = Page::new(mock);
    page.ready();
    let form = json!({"action":"create","name":"box","cpu":4,"ramMib":3072,"disk":32,
                      "image":"image:ubuntu-26.04","network":"n1"});
    assert_eq!(page.post(form.clone()).status, 400);
    assert_eq!(page.ready()["state"]["vms"][1]["can"]["terminal"], true);
    assert_eq!(
        page.post(json!({"action":"terminal","vm":"missing"}))
            .status,
        400
    );
    page.act(json!({"action":"choices"}));
    let loaded = page.wait(|s| s["choices"]["images"][0]["min"] == 32);
    let images = &loaded["state"]["choices"]["images"];
    assert_eq!(images[0]["key"], "image:ubuntu-26.04");
    assert_eq!(images[1]["key"], "image:debian-13");
    assert_eq!(images[2]["key"], "download:fedora:latest");
    for (key, bad) in [
        ("image", json!("ubuntu-26.04")),
        ("image", json!("image:missing")),
        ("image", json!("download:ubuntu:latest")),
        ("image", json!("download:unknown")),
        ("network", json!("missing")),
        ("disk", json!(16)),
        ("ramMib", json!(3073)),
        ("ramMib", json!(8192)),
        ("image", Value::Null),
        ("network", Value::Null),
    ] {
        let mut ask = form.clone();
        ask[key] = bad;
        assert_eq!(page.post(ask).status, 400);
    }
    assert!(page.mock.asked().is_empty());
    page.act(form);
    page.wait(|s| s["vms"][3]["name"] == "box");
    assert_eq!(
        page.mock.asked(),
        [Action::Create(NewSandbox {
            name: "box".into(),
            cpu: 4,
            ram_mib: 3072,
            disk_gb: 32,
            image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
            network: None,
        }),]
    );
}

#[test]
fn a_folder_belongs_to_one_sandbox_and_only_the_current_conflict_can_be_resolved() {
    let mock = Mock::sample();
    let folder = mock.snapshot().unwrap().folders[1].folder.clone();
    let page = Page::new(mock);
    page.ready();
    for action in ["terminal", "disconnect"] {
        for (vm, path) in [("1", PathBuf::from("elsewhere")), ("2", folder.clone())] {
            assert_eq!(
                page.post(json!({"action":action,"vm":vm,"folder":path}))
                    .status,
                400
            );
        }
    }
    let resolve = |file: &str, sandbox: bool| json!({"action":"resolve","vm":"1","folder":folder,"file":file,"sandbox":sandbox});
    assert_eq!(page.post(resolve("src/main.rs", true)).status, 400);
    assert_eq!(page.post(resolve("../other", true)).status, 400);
    assert!(page.mock.asked().is_empty());
    let tab = page
        .post(json!({"action":"terminal","vm":"1","folder":folder}))
        .json();
    assert_eq!(tab["terminal"]["folder"], json!(folder));
    assert!(page.mock.asked().is_empty());
    page.act(json!({"action":"terminal","vm":"1","folder":folder,"window":true}));
    page.wait(|s| s["messages"][0]["failed"] == false);
    page.act(resolve("config.toml", true));
    page.wait(|s| s["vms"][0]["folders"][1]["conflict"]["file"] == "src/main.rs");
    assert_eq!(page.post(resolve("config.toml", true)).status, 400);
    page.act(resolve("src/main.rs", false));
    page.wait(|s| s["vms"][0]["folders"][1]["conflict"].is_null());
    page.act(json!({"action":"disconnect","vm":"1","folder":folder}));
    page.wait(|s| {
        s["vms"][0]["folders"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
    });
    assert_eq!(
        page.mock.asked(),
        [
            Action::Terminal {
                vm: "1".into(),
                folder: Some(folder.clone())
            },
            Action::Resolve {
                vm: "1".into(),
                file: folder.join("config.toml"),
                keep: Keep::Sandbox
            },
            Action::Resolve {
                vm: "1".into(),
                file: folder.join("src/main.rs"),
                keep: Keep::Computer
            },
            Action::Disconnect {
                vm: "1".into(),
                folder
            },
        ]
    );
}

#[test]
fn only_an_existing_directory_can_be_connected() {
    let root = std::env::current_dir().unwrap();
    let page = Page::new(Mock::sample());
    page.ready();
    let inside = page.post(json!({"action":"folders","path":format!("{}{sep}",root.display(),sep=std::path::MAIN_SEPARATOR)})).json();
    assert!(
        inside["names"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| Path::new(name.as_str().unwrap()) == root.join("src"))
    );
    let connect = |path: PathBuf| json!({"action":"connect","vm":"1","path":path});
    for bad in [
        root.join("Cargo.toml"),
        root.join("src").join(".."),
        root.join("missing folder"),
        PathBuf::new(),
    ] {
        assert_eq!(page.post(connect(bad)).status, 400);
    }
    assert!(page.mock.asked().is_empty());
    page.act(connect(root.clone()));
    page.wait(|s| s["messages"][0]["failed"] == false);
    assert_eq!(
        page.mock.asked(),
        [Action::Connect {
            vm: "1".into(),
            folder: root
        }]
    );
}

#[test]
fn starting_the_service_is_offered_only_when_the_service_is_off() {
    let page = Page::new(Mock::new(Err(Trouble::ServiceOff)));
    page.wait(|s| s["notice"]["action"] == "service");
    *page.mock.state.lock().unwrap() = Ok(Snapshot::default());
    page.act(json!({"action":"service"}));
    page.ready();
    assert_eq!(page.mock.asked(), [Action::StartService]);
    *page.mock.state.lock().unwrap() = Err(Trouble::Other("no answer".into()));
    page.act(json!({"action":"retry"}));
    page.wait(|s| s["notice"]["text"] == "no answer");
    assert_eq!(page.post(json!({"action":"service"})).status, 400);
}

#[test]
fn the_command_can_take_its_time_without_holding_up_other_requests() {
    let page = Page::new(Mock::sample());
    page.ready();
    let hold = page.mock.failure.lock().unwrap();
    page.act(json!({"action":"stop","vm":"1"}));
    let busy = page.wait(|s| s["vms"][0]["busy"] == true);
    assert_eq!(busy["state"]["vms"][0]["state"], "Stopping");
    page.act(json!({"action":"stop","vm":"1"}));
    page.act(json!({"action":"tips","on":false}));
    assert_eq!(page.ready()["state"]["tips"], false);
    drop(hold);
    page.wait(|s| s["vms"][0]["off"] == true);
    assert_eq!(page.mock.asked(), [Action::Stop("1".into())]);
}

#[test]
fn a_large_request_is_rejected_without_blocking_the_next_connection() {
    let page = Page::new(Mock::sample());
    let large = " ".repeat(65537);
    assert_eq!(
        page.send("POST /api/action", &page.headers(), &large)
            .status,
        413
    );
    let headers = format!("{}Extra: {}\r\n", page.headers(), "x".repeat(17000));
    assert_eq!(page.send("GET /", &headers, "").status, 431);
    assert_eq!(page.get("/api/state").status, 200);
}

#[test]
fn folder_controls_cannot_read_the_computer_without_folder_support() {
    let page = Page::new(Mock::basic());
    page.ready();
    assert_eq!(
        page.post(json!({"action":"folders","path":"~/"})).status,
        400
    );
    assert_eq!(
        page.post(json!({"action":"connect","vm":"1","path":"~/"}))
            .status,
        400
    );
    assert!(page.mock.asked().is_empty());
}

#[test]
fn a_failed_creation_and_a_retry_in_another_tab_have_separate_results() {
    let page = Page::new(Mock::sample());
    page.ready();
    page.act(json!({"action":"choices"}));
    page.wait(|s| s["choices"].is_object());
    let form = json!({"action":"create","name":"dev-2","cpu":2,"memory":4,"disk":16,
        "image":"image:ubuntu-26.04", "network":"n1"});
    *page.mock.failure.lock().unwrap() = Some("disk full".into());
    let first = page.post(form.clone()).json();
    let failed = page.wait(|s| s["creation"] == first);
    assert!(failed["state"]["created"].is_null());
    *page.mock.failure.lock().unwrap() = None;
    let second = page.post(form).json();
    assert_ne!(first, second);
    let made = page.wait(|s| s["creation"] == second);
    assert_eq!(made["state"]["created"], "dev-2");
}

#[test]
fn closing_the_server_does_not_wait_for_the_first_snapshot() {
    let mock = Arc::new(Mock::sample());
    let reading = mock.state.lock().unwrap();
    let server = Server::start(mock.clone(), Store::sample(), Words::EN, 0).unwrap();
    let (done, closed) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        drop(server);
        let _ = done.send(());
    });
    let result = closed.recv_timeout(Duration::from_secs(2));
    drop(reading);
    thread.join().unwrap();
    result.unwrap();
}

#[test]
fn unfinished_heads_make_room_for_a_new_request() {
    let page = Page::new(Mock::sample());
    let mut idle: Vec<_> = (0..96).map(|_| page.socket()).collect();
    assert_eq!(page.get("/api/ping").status, 204);
    match idle[0].read(&mut [0]) {
        Ok(0) => {}
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("the oldest connection was not closed: {other:?}"),
    }
}

#[path = "web/ai_actions.rs"]
mod ai_actions;
#[path = "web/commands.rs"]
mod commands;
#[path = "web/screen.rs"]
mod screen;

#[path = "web/inside.rs"]
mod inside;
#[path = "web/sidebar.rs"]
mod sidebar;
// Its programs run in the shell of this computer.
#[cfg(unix)]
mod program;
#[cfg(unix)]
#[path = "web/terminal.rs"]
mod terminal;

#[test]
fn selecting_a_linux_search_result_keeps_its_exact_version() {
    let (page, mut form) = first_sandbox(false);
    form["image"] = json!("catalog:fedora:44");
    page.act(form);
    page.wait(|s| s["vms"][0]["name"] == "dev" && s["creating"] == false);
    let asked = page.mock.asked();
    let [Action::Create(new)] = &asked[..] else {
        panic!("expected one creation");
    };
    assert_eq!(
        new.image,
        Some(SandboxImage::Download("Fedora", "fedora:44"))
    );
}

#[test]
fn the_control_range_film_matches_folder_support_in_the_browser() {
    let mut last = None;
    for folder in [true, false] {
        let mock = Mock::sample();
        mock.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .abilities
            .folder = folder;
        let page = Page::new(mock);
        let state = &page.ready()["state"];
        let films = page.get("/api/films").json();
        assert_eq!(films["films_rev"], state["films_rev"]);
        let scene = &films["scenes"]["ai/ctl"];
        let step = if folder {
            "scene.ctl.step5"
        } else {
            "scene.ctl.step5_plain"
        };
        assert_eq!(scene["steps"][4][1], step);
        assert_eq!(films["labels"][step], Words::EN.t(step));
        assert_eq!(scene.to_string().contains("~/work/shop"), folder);
        assert_eq!(films["labels"].get("scene.ctl.folder").is_some(), folder);
        assert_ne!(last.as_ref(), Some(&films["films_rev"]));
        last = Some(films["films_rev"].clone());
    }
}

#[test]
fn marking_a_film_as_seen_keeps_the_language_of_the_running_page() {
    let mut store = Store::sample();
    store.use_language(Some(firecrab_desktop::lang::Choice::Lang(
        firecrab_desktop::lang::Lang::En,
    )));
    let page = Page::start(Mock::sample(), store, true);
    assert_eq!(page.ready()["state"]["lang"], "ko");
    page.act(json!({"action":"seen","key":"scene.ctl"}));
    assert_eq!(page.ready()["state"]["lang"], "ko");
}

#[test]
fn seen_guides_are_shared_and_only_known_guide_keys_are_accepted() {
    let page = Page::new(Mock::sample());
    let initial = page.ready();
    assert_eq!(initial["state"]["seen_films"], json!([]));
    assert!(initial["state"]["films_rev"].is_number());
    for unknown in ["all", "scene.unknown", "scene.ai/ctl", "scene.ctl.step1"] {
        assert_eq!(
            page.post(json!({"action":"seen","key":unknown})).status,
            400
        );
    }
    for _ in 0..2 {
        page.act(json!({"action":"seen","key":"scene.ctl"}));
    }
    let state = page.ready();
    assert_eq!(state["state"]["seen_films"], json!(["scene.ctl"]));
    assert_eq!(state["state"]["films_rev"], initial["state"]["films_rev"]);
}

#[test]
fn the_account_guide_tracks_the_number_of_available_accounts() {
    use firecrab_desktop::scene::Accounts;
    let page = Page::new(Mock::sample());
    let mut previous = page.ready()["state"]["films_rev"].clone();
    for (accounts, steps) in [
        (Accounts::One, 2),
        (Accounts::Several, 4),
        (Accounts::None, 0),
    ] {
        page.server.set_film_accounts(accounts);
        let rev = &page.ready()["state"]["films_rev"];
        assert_ne!(*rev, previous);
        let films = page.get("/api/films").json();
        assert_eq!(films["films_rev"], *rev);
        assert_eq!(
            films["scenes"]["ai/acct"]["steps"]
                .as_array()
                .map_or(0, Vec::len),
            steps
        );
        previous = rev.clone();
    }
}

#[test]
fn folding_a_guide_is_remembered_when_the_browser_starts_again() {
    let dir = std::env::temp_dir().join(format!("firecrab-web-fold-{}", std::process::id()));
    let file = dir.join("settings.json");
    for (before, folded, after) in [
        (json!([]), true, json!(["scene.network"])),
        (json!(["scene.network"]), false, json!([])),
    ] {
        let page = Page::start(Mock::sample(), Store::at(file.clone()), false);
        assert_eq!(page.ready()["state"]["folded_films"], before);
        assert_eq!(
            page.post(json!({"action":"fold","key":"scene.unknown","folded":true}))
                .status,
            400
        );
        page.act(json!({"action":"fold","key":"scene.network","folded":folded}));
        assert_eq!(page.ready()["state"]["folded_films"], after);
        assert_eq!(page.ready()["state"]["seen_films"], json!([]));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_default_network_is_announced_even_without_alternatives() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().networks.clear();
    let page = Page::new(mock);
    page.ready();
    page.act(json!({"action":"choices"}));
    let response = page.wait(|s| s["choices"]["networks"].is_array());
    let state = &response["state"];
    assert_eq!(state["choices"]["showNetwork"], true);
    assert_eq!(
        state["choices"]["networks"][0],
        json!(["", "sandbox", "made now"])
    );
}

#[test]
fn first_setup_is_only_available_while_something_is_missing() {
    let page = Page::new(Mock::new(Err(Trouble::NoCommand)));
    let state = page.wait(|s| s["notice"]["setup"].is_object());
    let setup = &state["state"]["notice"]["setup"];
    assert_eq!(setup["rows"][0]["state"], "done");
    assert_eq!(setup["rows"][1]["state"], "waiting");
    assert!(
        setup["commands"]
            .as_str()
            .unwrap()
            .contains("service install")
    );
    for action in ["setupStop", "setupFix", "service"] {
        assert_eq!(page.post(json!({"action":action})).status, 400);
    }
    assert_eq!(
        page.post(json!({"action":"setupStart","path":"custom"}))
            .status,
        400
    );
    *page.mock.state.lock().unwrap() = Ok(Snapshot::default());
    page.act(json!({"action":"retry"}));
    page.ready();
    assert_eq!(page.post(json!({"action":"setupStart"})).status, 400);
    assert!(page.mock.asked().is_empty());
}

#[test]
fn power_races_on_the_page_are_harmless() {
    for state in [VmState::Starting, VmState::Resuming, VmState::Running] {
        let mock = Mock::sample();
        mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = state;
        let page = Page::start(mock, Store::sample(), false);
        page.ready();
        page.act(json!({"action":"start","vm":"1"}));
        page.act(json!({"action":"stop","vm":"2"}));
        assert!(page.mock.asked().is_empty());
    }
}

#[test]
fn the_page_keeps_the_service_answer_in_details() {
    let page = Page::new(Mock::sample());
    page.ready();
    let raw = r#"HTTP 400: {"error":{"message":"Try a different name.\nSecond line","requestId":"hidden"}}"#;
    *page.mock.failure.lock().unwrap() = Some(raw.into());
    page.act(json!({"action":"start","vm":"2"}));
    let state = page.wait(|s| s["messages"][0]["failed"] == true);
    let msg = &state["state"]["messages"][0];
    assert_eq!(msg["text"], "Try a different name.");
    assert_eq!(msg["details"], raw);
}

#[test]
fn the_page_removes_only_a_resolved_failure() {
    let page = Page::new(Mock::sample());
    page.ready();
    *page.mock.failure.lock().unwrap() = Some("disk full".into());
    page.act(json!({"action":"start","vm":"2"}));
    let state = page.wait(|s| s["messages"][0]["failed"] == true);
    assert_eq!(
        state["state"]["messages"][0]["title"],
        "legacy · Turn on failed"
    );
    *page.mock.failure.lock().unwrap() = None;
    page.act(json!({"action":"start","vm":"2"}));
    page.wait(|s| {
        s["vms"][1]["prompt"] == true
            && s["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["text"] != "disk full")
    });
}

#[test]
fn a_start_on_the_page_has_time_and_no_invented_step() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Starting;
    let page = Page::new(mock);
    let s = page.ready();
    assert!(
        s["state"]["vms"][0]["progress"]
            .as_str()
            .is_some_and(|text| text.starts_with("Starting · ") && text.ends_with(" s"))
    );
    assert!(s["state"]["vms"][0]["step"].is_null());
}

#[test]
fn the_page_receives_the_whole_name_to_fit() {
    let name = "workspace-with-a-long-but-readable-name";
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].name = name.into();
    let page = Page::new(mock);
    assert_eq!(page.ready()["state"]["vms"][0]["shortName"], name);
}

#[test]
fn the_title_offers_the_right_power_action() {
    let page = Page::new(Mock::sample());
    let s = page.ready();
    for (index, on) in [(0, true), (1, false)] {
        assert_eq!(
            s["state"]["vms"][index]["switch"],
            json!({"on":on,"moving":false,"enabled":true})
        );
    }
}

#[test]
fn a_seen_guide_stays_open_after_an_explicit_choice() {
    let page = Page::new(Mock::sample());
    page.ready();
    page.act(json!({"action":"seen","key":"scene.service"}));
    page.act(json!({"action":"fold","key":"scene.service","folded":false}));
    let state = page.ready();
    assert_eq!(state["state"]["seen_films"], json!(["scene.service"]));
    assert_eq!(state["state"]["open_films"], json!(["scene.service"]));
}

#[test]
fn the_browser_has_a_generic_copy_confirmation() {
    let page = Page::new(Mock::sample());
    page.ready();
    assert_eq!(page.get("/api/words").json()["text"]["copy.done"], "Copied");
}

#[test]
fn stopping_and_deleting_needs_a_matching_name_and_never_deletes_after_a_failed_stop() {
    for fail in [false, true] {
        let page = Page::new(Mock::sample());
        let view = page.ready();
        assert_eq!(view["state"]["vms"][0]["can"]["stopAndDelete"], true);
        assert_eq!(page.post(json!({"action":"delete","vm":"1"})).status, 400);
        assert_eq!(
            page.post(json!({"action":"stopAndDelete","vm":"1","name":"old"}))
                .status,
            400
        );
        if fail {
            *page.mock.failure.lock().unwrap() = Some("Stop failed".into());
        }
        page.act(json!({"action":"stopAndDelete","vm":"1","name":"dev"}));
        if fail {
            page.wait(|s| s["messages"][0]["failed"] == true);
            assert_eq!(page.mock.asked(), [Action::Stop("1".into())]);
        } else {
            page.wait(|s| s["vms"].as_array().is_some_and(|rows| rows.len() == 2));
            assert_eq!(
                page.mock.asked(),
                [Action::Stop("1".into()), Action::Delete("1".into())]
            );
        }
    }
}

#[test]
fn an_untested_linux_image_explains_what_has_not_been_tried() {
    let page = Page::new(Mock::without_images());
    page.ready();
    page.act(json!({"action":"choices"}));
    let view = page.wait(|s| s["choices"]["images"].is_array());
    let images = view["state"]["choices"]["images"].as_array().unwrap();
    let row = images
        .iter()
        .find(|i| i["reference"] == "almalinux:9")
        .unwrap();
    assert_eq!(
        row["hint"],
        "Starting this Linux in a sandbox has not been tested yet."
    );
}

#[test]
fn service_details_are_separate_from_the_first_read_and_folder_notices() {
    let raw = "unreachable: offline";
    let page = Page::new(Mock::new(Err(Trouble::Other(raw.into()))));
    let state = page.wait(|s| s["notice"]["action"].is_string());
    assert_eq!(state["state"]["notice"]["issue"]["details"], raw);
    assert_eq!(
        state["state"]["notice"]["issue"]["repair"]["action"],
        "service"
    );
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().folder_error = Some(raw.into());
    let state = Page::new(mock).ready();
    assert_eq!(
        state["state"]["folderError"],
        "The Firecrab service is not responding."
    );
    assert_eq!(state["state"]["folderIssue"]["details"], raw);
}

#[test]
fn boot_details_follow_the_short_reason() {
    let mock = Mock::sample();
    let raw = "failed stage\nsecond line";
    {
        let mut state = mock.state.lock().unwrap();
        let vm = &mut state.as_mut().unwrap().vms[0];
        vm.state = VmState::Error;
        vm.startup_error = Some(raw.into());
    }
    let page = Page::start(mock, Store::sample(), false);
    let state = page.ready();
    let vm = &state["state"]["vms"][0];
    assert_eq!(vm["startupIssue"]["details"], raw);
    assert_eq!(vm["startupIssue"]["text"], vm["notices"][0]);
}

#[test]
fn an_unavailable_terminal_opens_its_tab_and_waits_for_the_window_request() {
    let page = Page::new(Mock::basic());
    assert_eq!(page.ready()["state"]["terminalsHere"], false);
    let answer = page.post(json!({"action":"terminal","vm":"2"})).json();
    assert_eq!(answer["terminal"]["vm"], "2");
    let destination = json!({"page":"sandbox","tab":"terminal","vm":"2"});
    assert_eq!(page.command("nav", destination.clone()).json(), destination);
    assert!(page.mock.asked().is_empty());
    assert!(
        page.server
            .sign_in("1", firecrab_desktop::ai::Provider::Claude)
    );
    assert!(page.mock.asked().is_empty());
}
