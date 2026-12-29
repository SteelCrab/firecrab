//! The whole flow of `firecrab shell` against a fake API and a fake ssh. The
//! fake ssh answers root with fixed text: `guest/account.sh` never runs here.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use clap::Parser;
use serde_json::{Value, json};

use super::*;
use crate::api_client::ApiClient;
use crate::micromanager::{
    guest_ssh::{Link, quote},
    report_to_stderr,
};

const VM: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER_VM: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const SETUP: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const CONTROLLER: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
const CREATE: &str = "POST /api/workspace-setups?uniqueName=true";
const SETUPS: &str = "GET /api/workspace-setups";
const ACCESS: &str = "GET /api/shell-access";
const HANGS: i32 = 999;
/// Set in the process that the last test starts.
const CHILD: &str = "FIRECRAB_TEST_SHELL_CHILD";

/// No test waits this long, also not on a slow computer.
const LONG: Duration = Duration::from_secs(600);

type Routes = HashMap<String, VecDeque<(u16, Value)>>;

struct Request {
    line: String,
    body: Vec<u8>,
}

/// Each request line has a list of answers. The last one is repeated. The
/// status 0 closes the connection without an answer.
struct FakeApi {
    base: String,
    routes: Arc<Mutex<Routes>>,
    requests: Arc<Mutex<Vec<Request>>>,
    over: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
}

impl FakeApi {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes = Arc::new(Mutex::new(Routes::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let over = Arc::new(AtomicBool::new(false));
        let server = thread::spawn({
            let (routes, requests, over) = (routes.clone(), requests.clone(), over.clone());
            move || {
                while let Ok((stream, _)) = listener.accept() {
                    if over.load(SeqCst) {
                        return;
                    }
                    answer(stream, &routes, &requests);
                }
            }
        });
        Self {
            base,
            routes,
            requests,
            over,
            server: Some(server),
        }
    }
}

impl Drop for FakeApi {
    fn drop(&mut self) {
        self.over.store(true, SeqCst);
        let _ = TcpStream::connect(self.base.trim_start_matches("http://"));
        let _ = self.server.take().unwrap().join();
    }
}

fn answer(stream: TcpStream, routes: &Mutex<Routes>, requests: &Mutex<Vec<Request>>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let line = line.trim_end().trim_end_matches(" HTTP/1.1").to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let header = header.trim_end().to_ascii_lowercase();
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();

    let (status, reply) = match routes.lock().unwrap().get_mut(&line) {
        Some(answers) if answers.len() > 1 => answers.pop_front().unwrap(),
        Some(answers) => answers[0].clone(),
        None => (404, refused("not_found", "resource not found", json!({}))),
    };
    requests.lock().unwrap().push(Request { line, body });
    if status == 0 {
        return;
    }
    // A string is sent as it is: the ssh key is not JSON.
    let reply = match reply {
        Value::String(text) => text,
        reply => reply.to_string(),
    };
    write!(
        reader.get_mut(),
        "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )
    .unwrap();
}

/// How the person at the terminal answers. Without one, nothing can be asked.
#[derive(Clone, Copy, PartialEq)]
enum Person {
    Yes,
    No,
    Absent,
}

struct Scene {
    root: tempfile::TempDir,
    api: FakeApi,
    asked: Rc<RefCell<Vec<(String, bool)>>>,
    said: Rc<RefCell<Vec<String>>>,
    context: Context,
}

impl Scene {
    /// A service without a sandbox, and a guest whose account is ready.
    fn new(person: Person) -> Self {
        let root = tempfile::tempdir().unwrap();
        fake_ssh(root.path());
        let api = FakeApi::start();
        let asked = Rc::new(RefCell::new(Vec::new()));
        let said = Rc::new(RefCell::new(Vec::new()));
        let context = Context {
            api: Service {
                client: ApiClient::new(api.base.clone()),
                pause: Duration::from_millis(5),
                patience: LONG,
            },
            home: root.path().to_path_buf(),
            // No saved host: a plain command reaches the same service.
            plain_api: Some(api.base.clone()),
            controller_id: CONTROLLER.to_owned(),
            memory_mib: Some(8192),
            mac_user: Some("pista".to_owned()),
            ask: Box::new({
                let asked = asked.clone();
                move |question, default| {
                    if person == Person::Absent {
                        return Err(ask::unanswered(question));
                    }
                    asked.borrow_mut().push((question.to_owned(), default));
                    Ok(person == Person::Yes)
                }
            }),
            pick: Box::new(move |vms| match person {
                Person::Absent => Err(ask::unpicked(vms)),
                _ => Ok(1),
            }),
            say: Box::new({
                let said = said.clone();
                move |line| said.borrow_mut().push(line.to_owned())
            }),
            poll: Duration::from_millis(5),
            limit: LONG,
            notice: LONG,
            install: LONG,
            ssh: Some(root.path().join("ssh")),
        };
        let scene = Self {
            root,
            api,
            asked,
            said,
            context,
        };
        scene.on("GET /api/host", &[(200, host(100))]);
        scene.on(ACCESS, &[(200, access(&[]))]);
        scene.on(SETUPS, &[(200, json!([]))]);
        scene.on(
            &format!("GET /api/vms/{VM}/ssh-host-key"),
            &[(
                200,
                json!({"fingerprint": "SHA256:x", "publicKey": "ssh-ed25519 AAAA"}),
            )],
        );
        scene.on(
            &format!("GET /api/vms/{VM}/ssh-key"),
            &[(200, json!("-----BEGIN OPENSSH PRIVATE KEY-----\n"))],
        );
        scene.guest(&[("ready pista\n", "", 0)]);
        scene
    }

    fn on(&self, route: &str, answers: &[(u16, Value)]) {
        self.api
            .routes
            .lock()
            .unwrap()
            .insert(route.to_owned(), answers.iter().cloned().collect());
    }

    /// One VM of the user with this name. `states` are its states at each look.
    fn vm(&self, name: &str, states: &[&str]) {
        self.on(ACCESS, &[(200, access(&[(VM, name, states[0])]))]);
        self.states(name, states);
    }

    fn states(&self, name: &str, states: &[&str]) {
        let answers: Vec<_> = states.iter().map(|state| (200, vm(name, state))).collect();
        self.on(&format!("GET /api/vms/{VM}"), &answers);
    }

    /// Lets `POST /api/vms/<id>/<action>` succeed.
    fn accept(&self, action: &str) {
        self.on(&power(action), &[(200, vm("ubuntu", "starting"))]);
    }

    /// The stdout, stderr and exit code of each run of the account script. The
    /// last one is repeated. The code `HANGS` never ends.
    fn guest(&self, answers: &[(&str, &str, i32)]) {
        for (index, (stdout, stderr, code)) in answers.iter().enumerate() {
            let file = |kind| self.root.path().join(format!("{}.{kind}", index + 1));
            fs::write(file("out"), stdout).unwrap();
            fs::write(file("err"), stderr).unwrap();
            fs::write(file("code"), code.to_string()).unwrap();
        }
    }

    /// The run `number` of the account script needs this many seconds.
    fn slow(&self, number: usize, seconds: &str) {
        fs::write(self.root.path().join(format!("{number}.slow")), seconds).unwrap();
    }

    fn ready(&self, line: &[&str]) -> Result<Ready, Failure> {
        ready(&self.context, &parse(line))
    }

    /// The account and the sandbox that `line` opens.
    fn opens(&self, line: &[&str]) -> (String, String) {
        let ready = self.ready(line).unwrap();
        assert_eq!(ready.target.login("x"), "x@192.0.2.10");
        (ready.user, ready.sandbox)
    }

    fn fails(&self, line: &[&str]) -> String {
        match self.ready(line) {
            Err(Failure(message)) => message,
            Ok(ready) => panic!("opened {}", ready.sandbox),
        }
    }

    fn posts(&self) -> Vec<String> {
        let requests = self.api.requests.lock().unwrap();
        requests
            .iter()
            .map(|request| request.line.clone())
            .filter(|line| line.starts_with("POST "))
            .collect()
    }

    fn created(&self) -> Value {
        let requests = self.api.requests.lock().unwrap();
        let request = requests.iter().find(|request| request.line == CREATE);
        serde_json::from_slice(&request.unwrap().body).unwrap()
    }

    /// The remote command lines of the account script.
    fn account_calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim_start_matches("sh -s -- ").to_owned())
            .collect()
    }

    fn questions(&self) -> Vec<(String, bool)> {
        self.asked.borrow().clone()
    }

    fn said(&self, text: &str) -> usize {
        self.said
            .borrow()
            .iter()
            .filter(|line| line.contains(text))
            .count()
    }
}

/// An ssh that gives root the next prepared answer and runs the command of
/// `pista` on this computer. Any other login fails.
fn fake_ssh(folder: &Path) {
    let quoted = quote(&folder.to_string_lossy());
    fs::write(
        folder.join("ssh.txt"),
        format!(
            r#"#!/bin/sh
cd {quoted} || exit 99
for word; do login=$last; last=$word; done
case $login in
root@192.0.2.10)
  cat > /dev/null
  echo "$last" >> calls
  n=$(($(wc -l < calls)))
  while [ ! -e "$n.code" ]; do n=$((n - 1)); done
  [ ! -e "$n.slow" ] || sleep "$(cat "$n.slow")"
  cat "$n.out"; cat "$n.err" >&2; code=$(cat "$n.code")
  [ "$code" != {HANGS} ] || exec sleep 60
  exit "$code" ;;
pista@192.0.2.10)
  HOME={quoted} SHELL=/bin/sh; export HOME SHELL
  exec sh -c "$last" ;;
*) echo "unexpected login $login" >&2; exit 98 ;;
esac
"#
        ),
    )
    .unwrap();
    // `cp` holds the only writer: Linux refuses to run a program that is open
    // for writing, also in a child that another test started just now.
    let script = r#"cp ssh.txt ssh && chmod 700 ssh"#;
    let status = Command::new("/bin/sh")
        .args(["-c", script])
        .current_dir(folder)
        .status();
    assert!(status.unwrap().success());
}

fn power(action: &str) -> String {
    format!("POST /api/vms/{VM}/{action}")
}

fn parse(line: &[&str]) -> Args {
    #[derive(Parser)]
    struct Shell {
        #[command(flatten)]
        args: Args,
    }
    Shell::parse_from([&["shell"], line].concat()).args
}

fn host(free_gib: u64) -> Value {
    json!({
        "loadAverage1m": 0.0, "memoryTotalMib": 7746, "memoryAvailableMib": 7000,
        "diskTotalGib": 200, "diskAvailableGib": free_gib, "uptimeSeconds": 1,
        "platform": {
            "controllerId": CONTROLLER, "os": "macos", "name": "macOS", "version": "26",
            "architecture": "arm64", "virtualization": null, "system": "Debian", "kernel": "6"
        }
    })
}

fn access(vms: &[(&str, &str, &str)]) -> Value {
    let vms: Vec<_> = vms
        .iter()
        .map(|(id, name, state)| json!({"id": id, "name": name, "state": state, "owner": null}))
        .collect();
    json!({ "vms": vms })
}

fn vm(name: &str, state: &str) -> Value {
    json!({
        "id": VM, "name": name, "state": state, "template": "ubuntu", "templateVersion": "26.04",
        "cpu": 2, "ram": 4096, "diskGb": 16, "startupStep": null, "startupTimeline": [],
        "egressPolicy": "internet", "ipv4": "192.0.2.10", "ipv6": null, "mac": null,
        "hostname": "fc-aaaaaaaaaaaa", "microNetworkId": OTHER_VM, "storageRoot": "default",
        "cpuUsagePercent": null, "memoryUsedMib": null, "memoryTotalMib": null,
        "memoryUsedPercent": null, "usageHistory": [], "shellRefs": [], "portForwards": [], "env": {}
    })
}

fn setup(state: &str, phase: &str) -> Value {
    json!({
        "id": SETUP, "vmId": VM, "name": "ubuntu", "cpu": 2, "ram": 4096, "diskGb": 16,
        "microNetworkId": null, "storageRoot": null, "state": state, "phase": phase,
        "error": null, "log": "Resolving ubuntu\nPulling layer 1\n"
    })
}

fn refused(code: &str, message: &str, fields: Value) -> Value {
    json!({"error": {"code": code, "message": message, "fields": fields, "requestId": SETUP}})
}

fn invalid_state(state: &str) -> (u16, Value) {
    let message = "current VM state does not allow this operation";
    (
        409,
        refused("invalid_state", message, json!({"state": state})),
    )
}

fn opened() -> (String, String) {
    ("pista".to_owned(), "ubuntu".to_owned())
}

/// The preparation of a new sandbox that works, from the POST to the end.
fn creation_works(scene: &Scene) {
    scene.on(CREATE, &[(202, setup("queued", "image"))]);
    scene.on(
        &format!("{SETUPS}/{SETUP}"),
        &[
            (200, setup("running", "image")),
            (200, setup("running", "network")),
            (200, setup("running", "create")),
            (200, setup("running", "start")),
        ],
    );
    scene.states("ubuntu", &["starting"]);
}

#[test]
fn a_running_sandbox_opens_without_questions() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["running"]);
    assert_eq!(scene.opens(&[]), opened());
    assert!(scene.posts().is_empty(), "{:?}", scene.posts());
    assert!(scene.said.borrow().is_empty(), "{:?}", scene.said);
    // The internet is looked for only after a start: it costs up to 2 seconds.
    assert_eq!(scene.account_calls(), ["check pista"]);
}

#[test]
fn a_new_sandbox_is_created_prepared_and_opened() {
    let scene = Scene::new(Person::Yes);
    creation_works(&scene);
    scene.guest(&[("missing\n", "", 0), ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&[]), opened());

    assert_eq!(scene.posts(), [CREATE]);
    let body = scene.created();
    for (field, value) in [
        ("name", json!("ubuntu")),
        ("cpu", json!(2)),
        ("ram", json!(4096)),
        ("diskGb", json!(16)),
    ] {
        assert_eq!(body[field], value, "{field}");
    }
    assert!(body["id"].as_str().unwrap().parse::<Uuid>().is_ok());
    // The account of a new sandbox needs no question of its own.
    assert_eq!(
        scene.questions(),
        [(
            "No sandbox named ubuntu yet. Create it? (Ubuntu, 2 CPUs, 4 GiB memory, 16 GiB disk)"
                .to_owned(),
            true
        )]
    );
    assert_eq!(
        *scene.said.borrow(),
        [
            "Downloading the Ubuntu image…",
            "Creating the sandbox…",
            "Starting…",
            "Adding the account `pista`…"
        ]
    );
    assert_eq!(
        scene.account_calls(),
        ["check pista probe", "create pista probe"]
    );
}

#[test]
fn the_size_of_a_new_sandbox_can_be_given() {
    let scene = Scene::new(Person::Absent);
    creation_works(&scene);
    let line = "dev --distro ubuntu --cpu 1 --ram 2048 --disk-gb 32 --yes";
    let line: Vec<_> = line.split(' ').collect();
    scene.ready(&line).unwrap();
    let body = scene.created();
    assert_eq!(
        (&body["name"], &body["cpu"], &body["ram"], &body["diskGb"]),
        (&json!("dev"), &json!(1), &json!(2048), &json!(32))
    );
}

#[test]
fn saying_no_changes_nothing() {
    let scene = Scene::new(Person::No);
    let message = scene.fails(&[]);
    assert!(message.contains("Nothing was changed"), "{message}");
    assert_eq!(scene.questions().len(), 1);
    assert!(scene.posts().is_empty());
}

#[test]
fn a_script_must_say_yes_in_advance() {
    let scene = Scene::new(Person::Absent);
    let message = scene.fails(&[]);
    assert!(message.contains("--yes"), "{message}");
    assert!(scene.posts().is_empty());
}

#[test]
fn an_existing_vm_asks_once_before_adding_the_account() {
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running"]);
    scene.guest(&[("missing\n", "", 0), ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(
        scene.questions(),
        [(
            "Add the account pista with password-free sudo to dev?".to_owned(),
            true
        )]
    );
    assert_eq!(scene.account_calls(), ["check pista", "create pista"]);

    let scene = Scene::new(Person::No);
    scene.vm("dev", &["running"]);
    scene.guest(&[("missing\n", "", 0)]);
    let message = scene.fails(&["dev"]);
    assert!(message.contains("Nothing was changed"), "{message}");
    assert_eq!(scene.account_calls(), ["check pista"]);

    // This run started it, and that is a change.
    scene.states("dev", &["stopped", "starting"]);
    scene.accept("start");
    let message = scene.fails(&["dev"]);
    assert!(message.contains("`dev` keeps running"), "{message}");
}

#[test]
fn several_sandboxes_without_a_terminal_list_their_ids() {
    let vms = access(&[(VM, "dev", "running"), (OTHER_VM, "dev", "stopped")]);
    let scene = Scene::new(Person::Absent);
    scene.on(ACCESS, &[(200, vms.clone())]);
    let message = scene.fails(&["dev", "--yes"]);
    assert!(
        message.contains(VM) && message.contains(OTHER_VM),
        "{message}"
    );

    // With a terminal, the picked one is opened: here the second.
    let scene = Scene::new(Person::Yes);
    scene.on(ACCESS, &[(200, vms)]);
    scene.on(
        &format!("GET /api/vms/{OTHER_VM}"),
        &[(500, refused("internal", "picked the second", json!({})))],
    );
    assert!(scene.fails(&["dev"]).contains("picked the second"));
}

#[test]
fn a_name_taken_in_the_meantime_opens_that_sandbox() {
    let scene = Scene::new(Person::Yes);
    let taken = refused("workspace_name_taken", "already has this name", json!({}));
    scene.on(CREATE, &[(409, taken.clone())]);
    // The new list still misses it once. The person is not asked again.
    scene.on(
        ACCESS,
        &[
            (200, access(&[])),
            (200, access(&[])),
            (200, access(&[(VM, "ubuntu", "running")])),
        ],
    );
    scene.states("ubuntu", &["running"]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.posts(), [CREATE, CREATE]);
    assert_eq!(scene.questions().len(), 1);

    // It never appears in the list: the wait has an end.
    let mut scene = Scene::new(Person::Yes);
    scene.context.limit = Duration::from_millis(100);
    scene.on(CREATE, &[(409, taken)]);
    let message = scene.fails(&[]);
    assert!(message.contains("already has this name"), "{message}");
}

#[test]
fn a_preparation_by_another_terminal_is_followed_not_disturbed() {
    // The VM is not there yet, or it is there and not started, or it starts.
    for state in [None, Some("created"), Some("starting")] {
        let scene = Scene::new(Person::Absent);
        if let Some(state) = state {
            scene.on(ACCESS, &[(200, access(&[(VM, "ubuntu", state)]))]);
        }
        scene.on(SETUPS, &[(200, json!([setup("running", "create")]))]);
        scene.on(
            &format!("{SETUPS}/{SETUP}"),
            &[
                (200, setup("running", "start")),
                (200, setup("running", "start")),
                (200, setup("ready", "complete")),
            ],
        );
        scene.states("ubuntu", &["created", "created", "running"]);
        scene.guest(&[("missing\n", "", 0), ("ready pista\n", "", 0)]);
        assert_eq!(scene.opens(&["--cpu", "4"]), opened(), "{state:?}");
        assert!(scene.posts().is_empty(), "{state:?} {:?}", scene.posts());
        assert_eq!(scene.said("note:"), 1, "{state:?}");
        // This run followed it, so the VM was started now.
        assert_eq!(scene.account_calls()[0], "check pista probe");
    }
}

#[test]
fn a_finished_or_failed_preparation_is_not_followed() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["created", "starting"]);
    scene.accept("start");
    scene.on(SETUPS, &[(200, json!([setup("failed", "start")]))]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.posts(), [power("start")]);
}

#[test]
fn a_preparation_that_fails_shows_its_error_and_the_last_log_line() {
    let scene = Scene::new(Person::Yes);
    creation_works(&scene);
    let mut failed = setup("failed", "image");
    failed["error"] = json!("Ubuntu OCI preparation failed");
    failed["log"] = json!("Resolving ubuntu\nregistry: \u{1b}[31mno route to host\n\n");
    scene.on(&format!("{SETUPS}/{SETUP}"), &[(200, failed)]);
    let message = scene.fails(&[]);
    assert!(
        message.contains("Ubuntu OCI preparation failed"),
        "{message}"
    );
    assert!(message.contains("no route to host"), "{message}");
    assert!(!message.contains("Resolving ubuntu") && !message.contains('\u{1b}'));
}

#[test]
fn a_stopped_sandbox_is_started_once_even_when_another_terminal_started_it() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["stopped", "starting"]);
    scene.accept("start");
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.posts(), [power("start")]);
    assert_eq!(scene.said("Starting `ubuntu`"), 1);

    for state in ["starting", "running"] {
        let scene = Scene::new(Person::Absent);
        scene.vm("ubuntu", &["stopped", state]);
        scene.on(&power("start"), &[invalid_state(state)]);
        assert_eq!(scene.opens(&[]), opened());
        assert_eq!(scene.posts(), [power("start")]);
        assert_eq!(scene.account_calls(), ["check pista probe"]);
    }
}

#[test]
fn a_host_that_shuts_down_starts_nothing() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["stopped"]);
    let message = "the host is shutting down; no VM can start now";
    scene.on(
        &power("start"),
        &[(503, refused("host_stopping", message, json!({})))],
    );
    let shown = scene.fails(&[]);
    assert!(shown.contains(message) && !shown.contains('{'), "{shown}");
    assert_eq!(scene.posts().len(), 1);
}

#[test]
fn a_paused_sandbox_is_resumed_and_a_stopping_one_is_started_after_its_stop() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["pausing", "paused", "resuming", "running"]);
    scene.accept("resume");
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.posts(), [power("resume")]);
    assert_eq!(scene.account_calls(), ["check pista probe"]);

    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["stopping", "stopping", "stopped", "starting"]);
    scene.accept("start");
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.posts(), [power("start")]);
}

#[test]
fn a_shell_opens_before_the_vm_is_reported_running() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["starting"]);
    // Before the first start there is no host key, then sshd is not up yet.
    scene.on(
        &format!("GET /api/vms/{VM}/ssh-host-key"),
        &[
            (404, refused("not_found", "resource not found", json!({}))),
            (
                200,
                json!({"fingerprint": "x", "publicKey": "ssh-ed25519 AAAA"}),
            ),
        ],
    );
    scene.guest(&[("", "Connection refused\n", 255), ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.account_calls().len(), 2);
}

#[test]
fn a_vm_that_fails_to_start_says_where_the_boot_messages_are() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["stopped", "starting", "error"]);
    scene.accept("start");
    scene.guest(&[("", "Connection refused\n", 255)]);
    assert_eq!(scene.fails(&[]), not_started("ubuntu"));
    assert_eq!(scene.posts().len(), 1);
}

fn not_started(name: &str) -> String {
    format!("`{name}` did not start. Boot messages: firecrab vm logs {name}")
}

#[test]
fn a_sandbox_that_another_terminal_stops_or_pauses_again_is_not_powered_on_twice() {
    let stopped =
        "`dev` was stopped again. Run the same command again. Boot messages: firecrab vm logs dev";
    let paused = "`dev` was paused again. Run the same command again.";
    for (states, action, text) in [
        (["stopped", "starting", "stopped"], "start", stopped),
        (["created", "starting", "created"], "start", stopped),
        (["paused", "running", "stopped"], "resume", stopped),
        (["paused", "running", "paused"], "resume", paused),
    ] {
        let scene = Scene::new(Person::Absent);
        scene.vm("dev", &states);
        scene.accept(action);
        scene.guest(&[("", "Connection refused\n", 255)]);
        assert_eq!(scene.fails(&["dev"]), text);
        assert_eq!(scene.posts(), [power(action)]);
    }
}

#[test]
fn waiting_longer_than_the_limit_names_the_boot_log() {
    let mut scene = Scene::new(Person::Absent);
    scene.context.limit = Duration::ZERO;
    scene.context.notice = Duration::ZERO;
    scene.vm("ubuntu", &["running"]);
    scene.guest(&[("", "Connection refused\n", 255)]);
    assert_eq!(
        scene.fails(&[]),
        "`ubuntu` did not answer in time: Connection refused\nBoot messages: firecrab vm logs ubuntu"
    );
    // The last line has the same text, so it is not said twice.
    assert!(scene.said.borrow().is_empty(), "{:?}", scene.said);

    // The connection is lost while the account is added.
    let mut scene = Scene::new(Person::Yes);
    scene.context.limit = Duration::from_millis(100);
    scene.vm("ubuntu", &["running"]);
    scene.guest(&[("missing\n", "", 0), ("", "Connection reset\n", 255)]);
    let message = scene.fails(&[]);
    assert!(message.contains("firecrab vm logs ubuntu"), "{message}");
    assert!(message.contains("Connection reset"), "{message}");

    // The preparation goes on without this run.
    let mut scene = Scene::new(Person::Yes);
    scene.context.limit = Duration::from_millis(100);
    creation_works(&scene);
    scene.on(
        &format!("{SETUPS}/{SETUP}"),
        &[(200, setup("running", "image"))],
    );
    let message = scene.fails(&[]);
    assert!(message.contains("Downloading"), "{message}");
    assert!(message.contains("Pulling layer 1"), "{message}");
    assert!(
        message.ends_with("Run the same command again to keep waiting."),
        "{message}"
    );
}

#[test]
fn a_long_wait_says_once_why_it_goes_on() {
    let mut scene = Scene::new(Person::Absent);
    scene.context.notice = Duration::ZERO;
    scene.vm("ubuntu", &["running"]);
    let refused = ("", "Connection refused\n", 255);
    scene.guest(&[refused, refused, refused, ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(
        *scene.said.borrow(),
        [
            "Still waiting for ubuntu. Last answer: Connection refused\nBoot messages: firecrab vm logs ubuntu"
        ]
    );
}

const STILL_WORKING: &str = "Still working. On a slow connection this can take several minutes.";

#[test]
fn a_long_step_of_the_preparation_says_once_that_it_goes_on() {
    let mut scene = Scene::new(Person::Yes);
    scene.context.notice = Duration::from_millis(500);
    creation_works(&scene);
    // A look takes 10 ms or more, so 100 looks are a long step.
    let looks = |phase, count| vec![(200, setup("running", phase)); count];
    let answers = [
        looks("image", 100),
        // Two phases with the same words are one step.
        looks("network", 60),
        looks("create", 60),
        looks("start", 1),
    ]
    .concat();
    scene.on(&format!("{SETUPS}/{SETUP}"), &answers);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(
        *scene.said.borrow(),
        [
            "Downloading the Ubuntu image…",
            STILL_WORKING,
            "Creating the sandbox…",
            STILL_WORKING,
            "Starting…",
        ]
    );

    let mut scene = Scene::new(Person::Yes);
    scene.context.notice = Duration::from_millis(500);
    creation_works(&scene);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.said(STILL_WORKING), 0);
}

#[test]
fn a_long_installation_says_once_that_it_goes_on() {
    let (missing, ready) = (("missing\n", "", 0), ("ready pista\n", "", 0));
    let mut scene = Scene::new(Person::Yes);
    scene.context.notice = Duration::from_secs(1);
    scene.vm("dev", &["running"]);
    // The connection is lost once, and the second run is long too.
    scene.guest(&[missing, ("", "Connection reset\n", 255), missing, ready]);
    scene.slow(2, "2");
    scene.slow(4, "2");
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(
        *scene.said.borrow(),
        ["Adding the account `pista`…", STILL_WORKING]
    );

    let mut scene = Scene::new(Person::Yes);
    scene.context.notice = Duration::from_secs(1);
    scene.vm("dev", &["running"]);
    scene.guest(&[missing, ready]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(*scene.said.borrow(), ["Adding the account `pista`…"]);
}

/// ssh that refuses the login, as on a booting guest or one with a locked root.
const DENIED: (&str, &str, i32) = ("", "root@x: Permission denied (publickey).\n", 255);

#[test]
fn a_login_that_is_refused_for_a_few_tries_does_not_end_the_wait() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["starting"]);
    scene.guest(&[DENIED, DENIED, DENIED, ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&[]), opened());
}

#[test]
fn a_login_that_is_always_refused_ends_with_the_reason() {
    for reason in [
        "root@x: Permission denied (publickey).",
        "Host key verification failed.",
    ] {
        let mut scene = Scene::new(Person::Absent);
        scene.context.notice = Duration::from_millis(50);
        scene.vm("ubuntu", &["running"]);
        scene.guest(&[("", &format!("{reason}\n"), 255)]);
        let message = scene.fails(&[]);
        assert!(message.contains(reason), "{message}");
        assert!(message.contains("firecrab vm console ubuntu"), "{message}");
    }
}

#[test]
fn another_answer_starts_the_time_of_a_refused_login_again() {
    let mut scene = Scene::new(Person::Absent);
    scene.context.notice = Duration::from_secs(30);
    let denied = "Permission denied (publickey).";
    let long_ago = Instant::now().checked_sub(Duration::from_secs(31));
    let mut wait = start::Wait::new(&scene.context, "ubuntu");
    wait.refused_since = long_ago;
    wait.pause("Connection refused").unwrap();
    wait.pause(denied).unwrap();
    wait.refused_since = long_ago;
    assert!(wait.pause(denied).is_err());
}

#[test]
fn an_answer_of_the_sandbox_starts_the_time_of_a_refused_login_again() {
    let mut scene = Scene::new(Person::Yes);
    scene.context.notice = Duration::from_secs(1);
    scene.vm("dev", &["running"]);
    let missing = ("missing\n", "", 0);
    let lost = ("", "Connection reset\n", 255);
    let ready = ("ready pista\n", "", 0);
    scene.guest(&[missing, lost, DENIED, missing, DENIED, ready]);
    // More than `notice` lies between the two refused logins.
    scene.slow(5, "1.5");
    assert_eq!(scene.opens(&["dev"]).0, "pista");
}

#[test]
fn a_sandbox_that_goes_away_during_a_long_installation_is_named() {
    // The installation takes longer than one wait may.
    let (missing, lost) = (("missing\n", "", 0), ("", "Connection reset\n", 255));
    let mut scene = Scene::new(Person::Yes);
    scene.context.limit = Duration::ZERO;
    scene.vm("dev", &["running"]);
    scene.on(
        &format!("GET /api/vms/{VM}"),
        &[(200, vm("dev", "running")), gone()],
    );
    scene.guest(&[missing, lost]);
    assert_eq!(scene.fails(&["dev"]), deleted("dev"));
}

#[test]
fn a_lost_connection_while_the_account_is_added_leads_to_a_new_look() {
    // The VM still runs: the script is run again.
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running"]);
    let lost = ("", "Connection reset\n", 255);
    let (missing, ready) = (("missing\n", "", 0), ("ready pista\n", "", 0));
    scene.guest(&[missing, lost, missing, ready]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    let again = ["check pista", "create pista", "check pista", "create pista"];
    assert_eq!(scene.account_calls(), again);
    assert_eq!(scene.questions().len(), 1);
    assert_eq!(scene.said("Adding the account"), 1);

    // Another terminal stopped it: it is started.
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running", "stopped", "starting"]);
    scene.accept("start");
    scene.guest(&[missing, lost, missing, ready]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(scene.posts(), [power("start")]);
    assert_eq!(scene.questions().len(), 1);

    // Another terminal deleted it.
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running"]);
    scene.on(
        &format!("GET /api/vms/{VM}"),
        &[(200, vm("dev", "running")), gone()],
    );
    scene.guest(&[missing, lost]);
    assert_eq!(scene.fails(&["dev"]), deleted("dev"));
}

#[test]
fn an_installation_that_takes_too_long_says_so() {
    let mut scene = Scene::new(Person::Yes);
    scene.context.install = Duration::from_millis(200);
    scene.vm("dev", &["running"]);
    scene.guest(&[("missing\n", "", 0), ("", "", HANGS)]);
    let message = scene.fails(&["dev"]);
    assert_eq!(message, too_long("dev"));

    // Every connection is lost. The pauses alone take longer than the limit.
    let mut scene = Scene::new(Person::Yes);
    scene.context.install = Duration::from_millis(200);
    scene.vm("dev", &["running"]);
    let (missing, lost) = (("missing\n", "", 0), ("", "Connection reset\n", 255));
    let mut answers = [missing, lost].repeat(100);
    answers.push(("ready pista\n", "", 0));
    scene.guest(&answers);
    assert_eq!(scene.fails(&["dev"]), too_long("dev"));
}

#[test]
fn a_run_of_the_installation_gets_only_the_time_that_is_left() {
    let mut scene = Scene::new(Person::Absent);
    scene.context.install = Duration::from_secs(70);
    scene.vm("dev", &["running"]);
    scene.guest(&[("", "", HANGS)]);
    let sandbox = Sandbox {
        id: VM.parse().unwrap(),
        name: "dev".to_owned(),
    };
    let vm = scene.context.vm(sandbox.id, "dev").unwrap();
    let target = scene.context.target(&vm).unwrap().unwrap();
    let began_ago = |ago| {
        let began = Instant::now().checked_sub(ago).unwrap();
        start::add_account(&scene.context, &sandbox, &target, began, &mut false, false)
    };
    // The fake ssh ends by itself after 60 seconds, with another failure.
    let Failure(message) = began_ago(Duration::from_millis(69_800)).unwrap_err();
    assert_eq!(message, too_long("dev"));
    // Nothing is left: no ssh is started, also not for a moment.
    fs::remove_file(scene.root.path().join("ssh")).unwrap();
    let Failure(message) = began_ago(Duration::from_secs(70)).unwrap_err();
    assert_eq!(message, too_long("dev"));
}

fn too_long(name: &str) -> String {
    format!("The installation in `{name}` took too long. Run the same command again.")
}

fn gone() -> (u16, Value) {
    (404, refused("not_found", "resource not found", json!({})))
}

fn deleted(name: &str) -> String {
    format!("`{name}` was deleted. Run the same command again.")
}

#[test]
fn a_deleted_sandbox_is_named() {
    // At the first look after the list.
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running"]);
    scene.on(&format!("GET /api/vms/{VM}"), &[gone()]);
    assert_eq!(scene.fails(&["dev"]), deleted("dev"));

    // At the start, the resume and the stop.
    for (state, action) in [
        ("stopped", "start"),
        ("paused", "resume"),
        ("running", "stop"),
    ] {
        let scene = Scene::new(Person::Yes);
        scene.vm("dev", &[state]);
        scene.on(&power(action), &[gone()]);
        scene.guest(&[("outdated\n", "", 0)]);
        assert_eq!(scene.fails(&["dev"]), deleted("dev"), "{action}");
    }

    // During the preparation: first the VM, then the preparation itself.
    let scene = Scene::new(Person::Yes);
    creation_works(&scene);
    scene.on(&format!("GET /api/vms/{VM}"), &[gone()]);
    assert_eq!(scene.fails(&[]), deleted("ubuntu"));
    scene.on(&format!("{SETUPS}/{SETUP}"), &[gone()]);
    assert_eq!(scene.fails(&[]), deleted("ubuntu"));
}

#[test]
fn every_look_at_the_service_may_fail_for_a_while() {
    let (host_key, key) = (
        format!("GET /api/vms/{VM}/ssh-host-key"),
        format!("GET /api/vms/{VM}/ssh-key"),
    );
    let (vm_look, progress) = (format!("GET /api/vms/{VM}"), format!("{SETUPS}/{SETUP}"));
    for route in [
        "GET /api/host",
        ACCESS,
        SETUPS,
        &progress,
        &vm_look,
        &host_key,
        &key,
    ] {
        let scene = Scene::new(Person::Yes);
        creation_works(&scene);
        let mut routes = scene.api.routes.lock().unwrap();
        let answers = routes.get_mut(route).unwrap();
        for failure in [(503, json!("busy")), (0, json!(null)), (502, json!(null))] {
            answers.push_front(failure);
        }
        drop(routes);
        assert_eq!(scene.opens(&[]), opened(), "{route}");
        assert_eq!(scene.posts(), [CREATE], "{route}");
    }
}

#[test]
fn a_service_that_stays_away_ends_the_command_with_the_last_reason() {
    let mut scene = Scene::new(Person::Yes);
    scene.context.api.patience = Duration::from_millis(50);
    scene.vm("dev", &["running"]);
    scene.on(&format!("GET /api/vms/{VM}"), &[(504, json!(null))]);
    let message = scene.fails(&["dev"]);
    assert!(message.contains("HTTP 504"), "{message}");

    // The first try counts too: one that hangs may use up the time.
    scene.context.api.patience = Duration::ZERO;
    scene.api.requests.lock().unwrap().clear();
    let message = scene.fails(&["dev"]);
    assert!(message.contains("HTTP 504"), "{message}");
    assert_eq!(scene.api.requests.lock().unwrap().len(), 3);

    // Any other error is an answer and is not asked for again.
    scene.on(&format!("GET /api/vms/{VM}"), &[(500, json!(null))]);
    scene.api.requests.lock().unwrap().clear();
    assert!(scene.fails(&["dev"]).contains("HTTP 500"));
    assert_eq!(scene.api.requests.lock().unwrap().len(), 3);
}

#[test]
fn a_change_without_an_answer_is_looked_at_and_never_sent_again() {
    // It worked, but the answer was lost.
    let timeout = refused("request_timeout", "request timed out", json!({}));
    // This Mac's service answers so, without a request id.
    let asleep = json!({"error": {"code": "micromanager_unavailable", "message": "asleep"}});
    for lost in [
        (0, json!(null)),
        (504, json!(null)),
        (504, timeout),
        (503, asleep),
    ] {
        for (before, action, after) in [
            ("stopped", "start", &["running"][..]),
            ("stopped", "start", &["starting", "running"]),
            ("paused", "resume", &["running"]),
            ("paused", "resume", &["resuming", "resuming", "running"]),
        ] {
            let scene = Scene::new(Person::Absent);
            scene.vm("ubuntu", &[&[before], after].concat());
            scene.on(&power(action), std::slice::from_ref(&lost));
            assert_eq!(scene.opens(&[]), opened());
            assert_eq!(scene.posts(), [power(action)]);
            assert_eq!(scene.account_calls(), ["check pista probe"]);
        }
        let scene = Scene::new(Person::Yes);
        scene.vm(
            "dev",
            &["running", "running", "stopping", "stopped", "starting"],
        );
        scene.on(&power("stop"), std::slice::from_ref(&lost));
        scene.accept("start");
        scene.guest(&[
            ("outdated\n", "", 0),
            ("outdated\n", "", 0),
            ("ready pista\n", "", 0),
        ]);
        assert_eq!(scene.opens(&["dev"]).0, "pista");
        assert_eq!(scene.posts(), [power("stop"), power("start")]);

        // The boot failed while the service was away.
        let scene = Scene::new(Person::Absent);
        scene.vm("dev", &["stopped", "error"]);
        scene.on(&power("start"), &[lost]);
        assert_eq!(scene.fails(&["dev"]), not_started("dev"));
        assert_eq!(scene.posts(), [power("start")]);
    }
    // It did not work.
    for (states, action) in [
        (&["stopped"][..], "start"),
        (&["stopped", "stopping"], "start"),
        (&["error", "stopped"], "start"),
        (&["paused"], "resume"),
        (&["paused", "error"], "resume"),
        (&["paused", "stopped"], "resume"),
        (&["running"], "stop"),
        (&["running", "running", "error"], "stop"),
    ] {
        let scene = Scene::new(Person::Yes);
        scene.vm("dev", states);
        scene.on(&power(action), &[(502, json!(null))]);
        scene.guest(&[("outdated\n", "", 0)]);
        let message = scene.fails(&["dev"]);
        assert!(message.contains("HTTP 502"), "{states:?}: {message}");
        assert_eq!(scene.posts(), [power(action)], "{states:?}");
    }
}

#[test]
fn an_answer_of_the_api_to_a_change_is_shown_at_once() {
    let text = "Cannot confirm VM execution state; inspect the VM";
    for (states, action) in [
        (&["stopped", "starting"][..], "start"),
        (&["paused", "resuming"], "resume"),
        (&["running", "running", "stopping"], "stop"),
    ] {
        let scene = Scene::new(Person::Yes);
        scene.vm("dev", states);
        scene.on(
            &power(action),
            &[(503, refused("unavailable", text, json!({})))],
        );
        scene.guest(&[("outdated\n", "", 0)]);
        assert_eq!(scene.fails(&["dev"]), text, "{action}");
        assert_eq!(scene.posts(), [power(action)]);
    }
}

#[test]
fn the_proxy_of_this_mac_says_why_in_its_own_words() {
    let mut scene = Scene::new(Person::Absent);
    scene.context.api.patience = Duration::ZERO;
    // As `micromanager::sleepy` writes it: without a request id.
    let message = "Guest API unavailable; request was not sent";
    let body = json!({"error": {"code": "micromanager_unavailable", "message": message}});
    scene.on("GET /api/host", &[(503, body)]);
    assert_eq!(scene.fails(&[]), message);
}

#[test]
fn an_older_api_names_the_update_command() {
    let scene = Scene::new(Person::Yes);
    scene.api.routes.lock().unwrap().remove(ACCESS);
    assert_eq!(
        scene.fails(&[]),
        "The Firecrab service is older than this command. Run `firecrab update --apply`."
    );
}

#[test]
fn the_service_of_another_installation_is_refused() {
    let mut scene = Scene::new(Person::Yes);
    scene.context.controller_id = SETUP.to_owned();
    let message = scene.fails(&[]);
    assert!(
        message.contains("another Firecrab installation"),
        "{message}"
    );
    assert_eq!(scene.api.requests.lock().unwrap().len(), 1);
}

#[test]
fn an_older_guest_is_restarted_only_with_permission() {
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running", "running", "stopped", "starting"]);
    scene.accept("stop");
    scene.accept("start");
    scene.guest(&[
        ("outdated\n", "", 0),
        ("outdated\n", "", 0),
        ("ready pista\n", "", 0),
    ]);
    assert_eq!(scene.opens(&["dev"]).1, "dev");
    assert_eq!(scene.posts(), [power("stop"), power("start")]);
    assert_eq!(
        scene.questions(),
        [(
            "dev was started by an older Firecrab. Restart it now? Programs running in it will stop."
                .to_owned(),
            false
        )]
    );
    assert_eq!(scene.said("Restarting `dev`"), 1);
    assert_eq!(
        scene.account_calls(),
        ["check pista", "check pista", "check pista probe"]
    );

    let scene = Scene::new(Person::No);
    scene.vm("dev", &["running"]);
    scene.guest(&[("outdated\n", "", 0)]);
    let message = scene.fails(&["dev"]);
    assert!(message.contains("Nothing was changed"), "{message}");
    assert!(scene.posts().is_empty());

    // Started by this run: a restart would not help.
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["stopped", "starting"]);
    scene.accept("start");
    scene.guest(&[("outdated\n", "", 0)]);
    assert_eq!(
        scene.fails(&["dev"]),
        "Firecrab could not write its files to this disk. It may be full."
    );
    assert!(scene.questions().is_empty());
    assert_eq!(scene.posts(), [power("start")]);
}

#[test]
fn a_sandbox_that_was_restarted_during_the_question_is_not_stopped() {
    let scene = Scene::new(Person::Yes);
    scene.vm("dev", &["running"]);
    scene.guest(&[("outdated\n", "", 0), ("ready pista\n", "", 0)]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(scene.questions().len(), 1);
    assert!(scene.posts().is_empty(), "{:?}", scene.posts());
    assert_eq!(scene.said("Restarting"), 0);
}

#[test]
fn a_paused_older_guest_gets_the_restart_question() {
    // A resume writes no files: this is not a full disk.
    let scene = Scene::new(Person::Yes);
    scene.vm(
        "dev",
        &["paused", "running", "running", "stopped", "starting"],
    );
    for action in ["resume", "stop", "start"] {
        scene.accept(action);
    }
    scene.guest(&[
        ("outdated\n", "", 0),
        ("outdated\n", "", 0),
        ("ready pista\n", "", 0),
    ]);
    assert_eq!(scene.opens(&["dev"]).0, "pista");
    assert_eq!(scene.questions().len(), 1);
    assert_eq!(
        scene.posts(),
        [power("resume"), power("stop"), power("start")]
    );

    let scene = Scene::new(Person::No);
    scene.vm("dev", &["paused", "running"]);
    scene.accept("resume");
    scene.guest(&[("outdated\n", "", 0)]);
    let message = scene.fails(&["dev"]);
    assert!(message.contains("It keeps running"), "{message}");
}

#[test]
fn a_sandbox_is_restarted_only_once() {
    // Another terminal is always faster, so this run starts nothing itself.
    let scene = Scene::new(Person::Absent);
    scene.vm("dev", &["running"]);
    scene.on(&power("stop"), &[invalid_state("stopping")]);
    scene.guest(&[
        ("outdated\n", "", 0),
        ("outdated\n", "", 0),
        ("outdated\n", "", 0),
        ("ready pista\n", "", 0),
    ]);
    let message = scene.fails(&["dev", "--yes"]);
    assert!(message.contains("It may be full"), "{message}");
    assert_eq!(scene.posts(), [power("stop")]);
}

#[test]
fn an_older_guest_without_a_terminal_fails_with_the_yes_hint() {
    let scene = Scene::new(Person::Absent);
    scene.vm("dev", &["running"]);
    scene.guest(&[("outdated\n", "", 0)]);
    let message = scene.fails(&["dev"]);
    assert!(message.contains("--yes"), "{message}");
    assert!(scene.posts().is_empty());
}

#[test]
fn too_little_disk_space_fails_before_the_download() {
    for free in [3, 16] {
        let scene = Scene::new(Person::Yes);
        scene.on("GET /api/host", &[(200, host(free))]);
        let message = scene.fails(&[]);
        assert!(
            message.contains(&format!("{free} GiB is free")),
            "{message}"
        );
        assert!(message.contains("16 GiB"), "{message}");
        assert!(scene.posts().is_empty());
        assert!(scene.questions().is_empty());
    }
}

#[test]
fn a_missing_connection_is_reported_only_after_a_start() {
    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["stopped", "starting"]);
    scene.accept("start");
    scene.guest(&[("ready pista\noffline\n", "", 0)]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.said("no internet"), 1);

    let scene = Scene::new(Person::Absent);
    scene.vm("ubuntu", &["running"]);
    assert_eq!(scene.opens(&[]), opened());
    assert_eq!(scene.said("no internet"), 0);
}

#[test]
fn a_warning_that_cannot_be_read_does_not_keep_the_shell_closed() {
    for failure in [(500, json!(null)), gone()] {
        let scene = Scene::new(Person::Absent);
        scene.vm("ubuntu", &["stopped"]);
        scene.accept("start");
        scene.on(
            &format!("GET /api/vms/{VM}"),
            &[
                (200, vm("ubuntu", "stopped")),
                (200, vm("ubuntu", "starting")),
                failure,
            ],
        );
        scene.guest(&[("ready pista\noffline\n", "", 0)]);
        assert_eq!(scene.opens(&[]), opened());
        assert_eq!(scene.said("no internet"), 1);
        assert_eq!(scene.said("warning:"), 1);
    }
}

#[test]
fn an_unclean_shutdown_is_reported_only_after_a_start() {
    let unclean = |state| {
        let mut vm = vm("ubuntu", state);
        vm["previousShutdown"] = json!("unclean");
        vm["lastStop"] = json!("forced");
        (200, vm)
    };
    for (states, warnings) in [
        (vec!["stopped", "starting"], 1),
        (vec!["running"], 0),
        // A resume is not a boot: this shutdown is an old story.
        (vec!["paused", "running"], 0),
    ] {
        let scene = Scene::new(Person::Absent);
        scene.vm("ubuntu", &states);
        let answers: Vec<_> = states.iter().map(|state| unclean(*state)).collect();
        scene.on(&format!("GET /api/vms/{VM}"), &answers);
        scene.accept("start");
        scene.accept("resume");
        assert_eq!(scene.opens(&[]), opened());
        assert_eq!(scene.said("the previous shutdown was not clean"), warnings);
        assert_eq!(scene.said("warning:"), warnings);
    }
}

#[test]
fn the_size_options_say_that_an_existing_sandbox_keeps_its_size() {
    for (line, notes) in [
        (&["--cpu", "4", "--ram", "8192"][..], 1),
        (&["--disk-gb", "32"], 1),
        (&[], 0),
    ] {
        let scene = Scene::new(Person::Absent);
        scene.vm("ubuntu", &["running"]);
        assert_eq!(scene.opens(line), opened());
        assert_eq!(scene.said("note:"), notes, "{line:?}");
    }
}

/// Runs into each text that has a `firecrab vm` hint about the sandbox `dev`.
/// Each must give `command`, which gets the address of the service.
fn check_hints(plain_api: fn(&str) -> Option<String>, command: fn(&str) -> String) {
    let scene = |person, states: &[&str]| {
        let mut scene = Scene::new(person);
        scene.context.plain_api = plain_api(&scene.api.base);
        scene.vm("dev", states);
        scene.accept("start");
        scene
    };
    let expect = |scene: &Scene, text: &str, action: &str| {
        let hint = format!("{} {action} dev", command(&scene.api.base));
        assert!(text.contains(&hint), "{hint}: {text}");
    };
    let silent = ("", "Connection refused\n", 255);

    for (states, guest) in [
        (&["stopped", "starting", "error"][..], silent),
        (&["stopped", "starting", "stopped"], silent),
    ] {
        let stopped = scene(Person::Absent, states);
        stopped.guest(&[guest]);
        expect(&stopped, &stopped.fails(&["dev"]), "logs");
    }

    let mut late = scene(Person::Absent, &["running"]);
    late.context.limit = Duration::ZERO;
    late.guest(&[silent]);
    expect(&late, &late.fails(&["dev"]), "logs");

    let mut slow = scene(Person::Absent, &["running"]);
    slow.context.notice = Duration::ZERO;
    slow.guest(&[silent, ("ready pista\n", "", 0)]);
    slow.opens(&["dev"]);
    expect(&slow, &slow.said.borrow()[0], "logs");

    let mut denied = scene(Person::Absent, &["running"]);
    denied.context.notice = Duration::from_millis(50);
    denied.guest(&[DENIED]);
    expect(&denied, &denied.fails(&["dev"]), "console");

    for answer in ["unsupported\n", "no-name\n"] {
        let refused = scene(Person::Yes, &["running"]);
        refused.guest(&[("missing\n", "", 0), (answer, "", 0)]);
        expect(&refused, &refused.fails(&["dev"]), "console");
    }
}

#[test]
fn a_hint_reaches_the_service_that_has_the_sandbox() {
    let plain = |_: &str| "firecrab vm".to_owned();
    let named = |api: &str| format!("firecrab --api {api} vm");
    // No saved host, and this Mac's own address as the current host.
    check_hints(|api| Some(api.to_owned()), plain);
    check_hints(|api| Some(api.replace("127.0.0.1", "localhost")), plain);
    // Another current host, and a list of saved hosts that cannot be read.
    check_hints(|_| Some("https://build.example".to_owned()), named);
    check_hints(|_| None, named);
}

#[test]
fn an_account_that_cannot_be_made_says_why() {
    for (answer, stderr, parts) in [
        (
            "stopping",
            "",
            &["dev is stopping. Try again in a moment."][..],
        ),
        ("unsupported", "", &["setpriv", "firecrab vm console dev"]),
        (
            "unsupported",
            "Missing: useradd setpriv\n",
            &["useradd setpriv", "console dev"],
        ),
        ("no-packages", "E: no route\n", &["internet", "E: no route"]),
        ("no-packages", "", &["internet"]),
        ("no-name", "", &["`pista`", "`dev`"]),
    ] {
        let scene = Scene::new(Person::Yes);
        scene.vm("dev", &["running"]);
        scene.guest(&[("missing\n", "", 0), (&format!("{answer}\n"), stderr, 0)]);
        let message = scene.fails(&["dev"]);
        for part in parts {
            assert!(message.contains(part), "{answer}: {message}");
        }
    }
}

#[test]
fn an_api_error_shows_its_message_and_fields_and_never_json() {
    let scene = Scene::new(Person::Yes);
    let fields = json!({"diskGb": "must be between 8 and 500 GiB"});
    scene.on(
        CREATE,
        &[(400, refused("validation_error", "invalid request", fields))],
    );
    let message = scene.fails(&["--disk-gb", "4"]);
    assert!(message.contains("invalid request"), "{message}");
    assert!(
        message.contains("diskGb: must be between 8 and 500 GiB"),
        "{message}"
    );
    assert!(!message.contains('{'), "{message}");

    scene.on(CREATE, &[(502, json!({"detail": "secret"}))]);
    let message = scene.fails(&[]);
    assert!(
        message.contains("HTTP 502") && !message.contains("secret"),
        "{message}"
    );
}

/// `open` takes over the signals of its process and writes to its stdout, so it
/// runs in a process of its own.
#[test]
fn only_the_command_writes_to_stdout_and_its_exit_code_comes_back() {
    const NAME: &str =
        "sandbox_shell::flow_tests::only_the_command_writes_to_stdout_and_its_exit_code_comes_back";
    if std::env::var_os(CHILD).is_some() {
        report_to_stderr();
        let mut scene = Scene::new(Person::Yes);
        scene.context.say = Box::new(show);
        show("one\n\u{1b}[31mtwo\u{7}");
        scene.vm("ubuntu", &["stopped", "starting"]);
        scene.accept("start");
        scene.guest(&[("missing\n", "", 0), ("ready pista\noffline\n", "", 0)]);
        let args = parse(&["--", "sh", "-c", "echo \"in $FIRECRAB_SANDBOX\"; exit 7"]);
        let code = open(&scene.context, &args).unwrap();
        drop(scene);
        std::process::exit(code);
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact", "--nocapture"])
        .env(CHILD, "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(7), "{stdout}{stderr}");
    assert!(stdout.ends_with("in ubuntu\n"), "{stdout}");
    for note in [
        "one\ntwo\n",
        "Starting `ubuntu`",
        "Adding the account",
        "no internet",
    ] {
        assert!(stderr.contains(note), "{stderr}");
        assert!(!stdout.contains(note), "{stdout}");
    }
}

#[test]
fn a_255_without_a_terminal_is_told_on_stderr() {
    const NAME: &str = "sandbox_shell::flow_tests::a_255_without_a_terminal_is_told_on_stderr";
    if let Ok(session) = std::env::var(CHILD) {
        let scene = Scene::new(Person::Absent);
        scene.vm("ubuntu", &["running"]);
        let line: &[&str] = match session.as_str() {
            "shell" => &[],
            _ => &["--", "sh", "-c", "exit 255"],
        };
        let code = open(&scene.context, &parse(line)).unwrap();
        drop(scene);
        std::process::exit(code);
    }
    for (session, input, by) in [
        ("command", "", "the command itself"),
        ("shell", "exit 255\n", "the last command in the shell"),
    ] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([NAME, "--exact", "--nocapture"])
            .env(CHILD, session)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(255), "{stdout}{stderr}");
        let line =
            format!("Exit code 255: the connection to `ubuntu` was lost, or {by} returned it.\n");
        assert_eq!(stderr.matches(&line).count(), 1, "{session}: {stderr}");
        assert!(!stdout.contains("Exit code"), "{stdout}");
    }
}

/// A managed home where a target can be made on this computer.
fn managed_home() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    // The control socket check refuses a home under a symlink.
    let home = root.path().canonicalize().unwrap();
    fs::create_dir_all(home.join("runtime")).unwrap();
    (root, home)
}

#[test]
fn a_target_has_the_address_and_the_keys_that_the_api_gives() {
    let scene = Scene::new(Person::Absent);
    let running = |address: Value| -> VmResponse {
        let mut vm = vm("ubuntu", "running");
        vm["ipv4"] = address;
        serde_json::from_value(vm).unwrap()
    };
    let (_root, home) = managed_home();
    fs::write(home.join("runtime/manager-ready"), "ip=192.0.2.1\n").unwrap();
    let target = |vm: &VmResponse| reach::target(&scene.context.api, &home, vm);

    assert!(target(&running(json!(null))).unwrap().is_none());
    let opened = target(&running(json!("192.0.2.10"))).unwrap().unwrap();
    // On macOS a target makes a folder for control sockets outside the home.
    for argument in opened.ssh(Link::Job).get_args() {
        let argument = argument.to_string_lossy();
        if let Some(start) = argument.find("/private/tmp/fc-ssh-") {
            let folder: String = argument[start..].chars().take(36).collect();
            fs::remove_dir(folder).unwrap();
        }
    }
    assert_eq!(opened.login("root"), "root@192.0.2.10");
    let read = |name| fs::read_to_string(opened.directory.join(name)).unwrap();
    assert!(opened.directory.starts_with(&home));
    assert_eq!(
        read("operator-key"),
        "-----BEGIN OPENSSH PRIVATE KEY-----\n"
    );
    assert!(read("known_hosts").ends_with(" ssh-ed25519 AAAA\n"));

    // A sandbox that never started has no host key.
    scene.on(&format!("GET /api/vms/{VM}/ssh-host-key"), &[gone()]);
    assert!(target(&running(json!("192.0.2.10"))).unwrap().is_none());
}

#[test]
fn a_target_that_cannot_be_made_names_the_next_step() {
    let scene = Scene::new(Person::Absent);
    let (_root, home) = managed_home();
    fs::write(home.join("runtime/manager-ready"), "ip=192.0.2.1\n").unwrap();
    scene.on(
        &format!("GET /api/vms/{VM}/ssh-key"),
        &[(200, json!("no key"))],
    );
    let vm = serde_json::from_value(vm("ubuntu", "running")).unwrap();
    let fails = |scene: &Scene| match reach::target(&scene.context.api, &home, &vm) {
        Err(Failure(message)) => message,
        Ok(_) => panic!("a target was made"),
    };
    let message = fails(&scene);
    assert!(message.contains("`ubuntu`"), "{message}");
    assert!(message.contains("`firecrab service status`"), "{message}");

    // Only macOS goes through the management VM.
    #[cfg(target_os = "macos")]
    {
        let scene = Scene::new(Person::Absent);
        fs::remove_file(home.join("runtime/manager-ready")).unwrap();
        assert_eq!(fails(&scene), message);
    }
}
