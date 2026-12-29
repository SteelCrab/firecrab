use axum::{Router, http::StatusCode};
use tokio::{net::TcpListener, process::Command};

async fn serve(router: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, server)
}

#[tokio::test]
async fn only_the_refused_log_needs_a_newer_service_on_an_unknown_route() {
    let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    for status in [StatusCode::NOT_FOUND, StatusCode::METHOD_NOT_ALLOWED] {
        let (base, server) = serve(Router::new().fallback(async move || status)).await;
        for refused in [true, false] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_firecrab"));
            command.args(["--api", &base, "vm", "logs", id]);
            if refused {
                command.arg("--refused-kernel");
            }
            let result = command.output().await.unwrap();
            assert_eq!(result.status.code(), Some(1));
            let error = String::from_utf8(result.stderr).unwrap();
            assert_eq!(
                error.contains("This needs a newer Firecrab service"),
                refused,
                "{error}"
            );
        }
        server.abort();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_first_interrupt_finishes_this_restart_and_the_second_leaves_the_service_running() {
    use axum::{
        Json,
        routing::{get, post, put},
    };
    use serde_json::{Value, json};
    use std::{process::Stdio, sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        sync::Notify,
        time::timeout,
    };

    fn vm(state: &str) -> Value {
        json!({
            "id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "name":"dev", "state":state,
            "template":"alpine","templateVersion":"1", "cpu":1,"ram":512,"diskGb":2,
            "startupTimeline":[],"egressPolicy":"internet","hostname":"fc-aaaaaaaaaaaa",
            "microNetworkId":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","storageRoot":"default","usageHistory":[],"shellRefs":[],"portForwards":[],"env":{},
            "kernelVersion":"7.3.11","kernelUpdatable":true
        })
    }

    for force in [false, true] {
        let resume = Arc::new(Notify::new());
        let gate = resume.clone();
        let api = Router::new()
            .route(
                "/api/kernels/settings",
                get(async || Json(json!({"autoUpdate":true}))),
            )
            .route(
                "/api/kernels",
                get(async || {
                    Json(json!([{
                        "version":"7.4","newest":true,"installed":true,"inUse":false,
                        "architecture":"aarch64","image":"Image","imageSha256":"","packageSha256":""
                    }]))
                }),
            )
            .route(
                "/api/vms",
                get(async || {
                    let mut other = vm("running");
                    other["id"] = json!("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
                    other["name"] = json!("other");
                    Json(json!([vm("running"), other]))
                }),
            )
            .route("/api/vms/{id}/kernel", put(async || Json(vm("running"))))
            .route("/api/vms/{id}/stop", post(async || Json(vm("stopped"))))
            .route("/api/vms/{id}/start", post(async || Json(vm("starting"))))
            .route(
                "/api/vms/{id}",
                get(async move || {
                    gate.notified().await;
                    let mut ready = vm("running");
                    ready["kernelVersion"] = json!("7.4");
                    Json(ready)
                }),
            );
        let (base, server) = serve(api).await;
        let mut child = Command::new(env!("CARGO_BIN_EXE_firecrab"))
            .args([
                "--api",
                &base,
                "kernel",
                "update",
                "--all",
                "--restart",
                "--json",
            ])
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut err = BufReader::new(child.stderr.take().unwrap()).lines();
        let interrupt = async || {
            let pid = child.id().unwrap().to_string();
            assert!(
                Command::new("kill")
                    .args(["-INT", &pid])
                    .status()
                    .await
                    .unwrap()
                    .success()
            );
        };
        timeout(Duration::from_secs(10), async {
            for step in ["restart", "check"] {
                let line = out.next_line().await.unwrap().unwrap();
                let event: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(event["step"], step);
                assert_eq!(event["id"], vm("running")["id"]);
                assert_eq!(event["sandbox"], "dev");
            }
            interrupt().await;
            let notice = err.next_line().await.unwrap().unwrap();
            assert!(
                notice.contains("dev") && notice.contains("Skipping"),
                "{notice}"
            );
            if force {
                interrupt().await;
                let leaving = err.next_line().await.unwrap().unwrap();
                assert!(
                    leaving.contains("service") && leaving.contains("dev"),
                    "{leaving}"
                );
            } else {
                resume.notify_one();
                let line = out.next_line().await.unwrap().unwrap();
                let event: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(event["step"], "done");
                assert_eq!(event["id"], vm("running")["id"]);
                assert_eq!(event["sandbox"], "dev");
            }
            assert!(out.next_line().await.unwrap().is_none());
        })
        .await
        .unwrap();
        let status = child.wait().await.unwrap();
        assert_eq!(status.code(), Some(if force { 130 } else { 1 }));
        server.abort();
    }
}

#[tokio::test]
async fn only_a_confirmed_catalog_marks_the_newest_release_in_the_table() {
    use axum::{Json, routing::get};
    use serde_json::json;
    for online in [None, Some(false), Some(true)] {
        let api=Router::new()
            .route("/api/kernels/settings", get(async || Json(json!({"autoUpdate":true}))))
            .route("/api/vms", get(async || Json(json!([]))))
            .route("/api/kernels", get(async move || Json(json!([{
                "version":"7.4","newest":true,"catalogOnline":online,"installed":true,"inUse":false,
                "architecture":"aarch64","image":"Image","imageSha256":"","packageSha256":""
            }]))));
        let (base, server) = serve(api).await;
        let result = Command::new(env!("CARGO_BIN_EXE_firecrab"))
            .args(["--api", &base, "kernel", "list"])
            .output()
            .await
            .unwrap();
        server.abort();
        assert!(result.status.success());
        let table = String::from_utf8(result.stdout).unwrap();
        assert!(table.contains("7.4"));
        assert_eq!(table.contains("newest"), online == Some(true));
    }
}

#[tokio::test]
async fn a_vanished_sandbox_is_identified_in_the_failure_event() {
    use axum::{Json, routing::get};
    use serde_json::{Value, json};
    let api = Router::new()
        .route(
            "/api/kernels/settings",
            get(async || Json(json!({"autoUpdate":true}))),
        )
        .route("/api/vms", get(async || Json(json!([]))));
    let (base, server) = serve(api).await;
    let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let result = Command::new(env!("CARGO_BIN_EXE_firecrab"))
        .args(["--api", &base, "kernel", "update", "--json", id])
        .output()
        .await
        .unwrap();
    server.abort();
    assert_eq!(result.status.code(), Some(1));
    let event: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(event["step"], "failed");
    assert_eq!(event["id"], id);
}
