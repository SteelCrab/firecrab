//! The final command output must keep both service warnings across later replies.
use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const VM: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const NET: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn sandbox(state: &str) -> Value {
    json!({
        "id":VM,"name":"web","state":state,"template":"alpine","templateVersion":"1",
        "cpu":1,"ram":512,"diskGb":2,"startupTimeline":[],"egressPolicy":"internet",
        "ipv4":"172.31.0.10","mac":"02:fc:00:00:00:01","hostname":"fc-aaaaaaaaaaaa",
        "microNetworkId":NET,"storageRoot":"default","usageHistory":[],"shellRefs":[],
        "portForwards":[],"env":{},"maxNetworks":4,
        "networks":[{"networkId":NET,"ipv4":"172.31.0.10","mac":"02:fc:00:00:00:01","internet":true}]
    })
}

fn warned(text: &str) -> Json<Value> {
    let mut vm = sandbox("stopped");
    vm["warnings"] = json!([text]);
    Json(vm)
}

#[tokio::test]
async fn warnings_from_both_writes_survive_publication_and_a_restart() {
    use axum::routing::{post, put};
    let api = Router::new()
        .route("/api/vms", get(async || Json(json!([]))))
        .route(
            "/api/micro-networks",
            get(async || {
                Json(json!([{
                    "id":NET,"name":"lab","subnetCidr":"172.31.0.0/24",
                    "gateway":"172.31.0.1","internetEnabled":true
                }]))
            }),
        )
        .route(
            "/api/vms/{id}",
            get(async || Json(sandbox("running")))
                .put(async || warned("Rule 2 still refers to the old address")),
        )
        .route(
            "/api/vms/{id}/networks",
            put(async || warned("Rule 1 still refers to the old address")),
        )
        .route(
            "/api/vms/{id}/port-forwards",
            put(async || Json(sandbox("stopped"))),
        )
        .route(
            "/api/vms/{id}/stop",
            post(async || Json(sandbox("stopped"))),
        )
        .route(
            "/api/vms/{id}/start",
            post(async || Json(sandbox("starting"))),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    for json in [true, false] {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_firecrab"));
        cmd.args([
            "--api",
            &base,
            "vm",
            "update",
            VM,
            "--network",
            "lab,internet=off",
            "--cpu",
            "2",
            "-p",
            "55333:53/udp",
            "--restart",
        ]);
        if json {
            cmd.arg("--json");
        }
        let out = cmd.output().await.unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        if json {
            let vm: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(vm["state"], "running");
            assert_eq!(
                vm["warnings"],
                json!([
                    "Rule 1 still refers to the old address",
                    "Rule 2 still refers to the old address"
                ])
            );
            assert!(out.stderr.is_empty());
        } else {
            assert_eq!(
                String::from_utf8(out.stderr)
                    .unwrap()
                    .lines()
                    .collect::<Vec<_>>(),
                [
                    "warning: web: Rule 1 still refers to the old address",
                    "warning: web: Rule 2 still refers to the old address"
                ]
            );
        }
    }
    server.abort();
}

#[tokio::test]
async fn a_stack_refusal_shows_the_service_message_on_one_line() {
    let mut vm = sandbox("running");
    vm["networkLock"] = json!({"kind":"stack","name":"demo"});
    let refusal = json!({"error":{
        "code":"stack_managed",
        "message":"This sandbox belongs to stack demo.\nChange its stack file.",
        "fields":{"stack":"demo"},"requestId":VM
    }});
    let api = Router::new()
        .route("/api/vms", get(async || Json(json!([]))))
        .route(
            "/api/vms/{id}",
            get(async move || Json(vm))
                .put(async move || (axum::http::StatusCode::CONFLICT, Json(refusal))),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_firecrab"))
        .args(["--api", &base, "vm", "update", VM, "--name", "new"])
        .output()
        .await
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(error.lines().count(), 1);
    assert!(
        error.contains("This sandbox belongs to stack demo. Change its stack file."),
        "{error}"
    );
    assert!(!error.contains('{'));
    server.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn renaming_a_local_sandbox_moves_its_ssh_alias_and_reports_repair_errors() {
    use std::fs;
    let api = Router::new()
        .route("/api/vms", get(async || Json(json!([sandbox("running")]))))
        .route(
            "/api/vms/{id}",
            get(async || Json(sandbox("running"))).put(async |Json(request): Json<Value>| {
                let mut vm = sandbox("running");
                vm["name"] = request["name"].clone();
                Json(vm)
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let home = tempfile::tempdir().unwrap();
    let ssh = home.path().join(".firecrab/ssh");
    fs::create_dir_all(&ssh).unwrap();
    let state = json!({
        "keys": {"missing.pub":"fixture"}, "created_config":false,
        "accounts":{(VM):"dev"}, "names":{(VM):"web"}
    });
    let settings = ssh.join("keys.json");
    fs::write(&settings, state.to_string()).unwrap();
    let config = ssh.join("config");
    fs::write(&config, "Host web.firecrab\n  User dev\n").unwrap();
    for broken in [false, true] {
        if broken {
            fs::write(&settings, "{").unwrap();
        }
        let result = tokio::process::Command::new(env!("CARGO_BIN_EXE_firecrab"))
            .env("HOME", home.path())
            .args([
                "--api", &base, "vm", "update", VM, "--name", "new", "--json",
            ])
            .output()
            .await
            .unwrap();
        assert!(result.status.success());
        let vm: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(vm["name"], "new");
        if broken {
            let warnings = vm["warnings"].as_array().unwrap();
            assert_eq!(warnings.len(), 1);
            let reason = warnings[0].as_str().unwrap();
            assert!(reason.contains("SSH"));
            assert_eq!(reason.lines().count(), 1);
        } else {
            assert!(vm.get("warnings").is_none());
            let aliases = fs::read_to_string(&config).unwrap();
            assert!(aliases.contains("Host new.firecrab\n  User dev\n"));
            assert!(!aliases.contains("web.firecrab"));
            assert!(aliases.contains(&format!("Host {VM}.firecrab")));
        }
    }
    server.abort();
}
