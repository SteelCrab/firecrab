use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

async fn output(api: Router, args: &[&str]) -> std::process::Output {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_firecrab"))
        .args(["--api", &base, "vm", "stats"])
        .args(args)
        .output()
        .await
        .unwrap();
    server.abort();
    out
}

async fn command(api: Router, args: &[&str]) -> String {
    let out = output(api, args).await;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn host() -> Value {
    json!({"loadAverage1m":0.1,"memoryTotalMib":2048,"memoryAvailableMib":768,"memoryFreeMib":512,
        "diskTotalGib":40,"diskAvailableGib":15,"uptimeSeconds":100,"cpuUsagePercent":13.5,
        "cpuCount":4,"diskTotalMib":40960,"diskUsedMib":24000})
}

#[tokio::test]
async fn one_request_includes_the_host_and_only_the_requested_sandboxes() {
    let api = Router::new().route("/api/usage", get(async || Json(json!({
        "host":host(),"vms":[
            {"id":ID,"name":"old","state":"stopped","cpu":1,"ram":512,"diskGb":2,"diskHeldMib":128},
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"build","state":"running","cpu":1,"ram":512,"diskGb":2}
        ]
    }))));
    let text = command(api.clone(), &[ID, "--once"]).await;
    assert_eq!(text.lines().count(), 3);
    assert!(text.contains("128 / 2048"));
    assert!(text.lines().last().unwrap().contains("1536 / 2048"));
    assert!(!text.contains("build"));
    let out = command(api, &["old", "build", "--json"]).await;
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["vms"].as_array().unwrap().len(), 2);
    assert_eq!(value["host"]["cpuUsagePercent"], 13.5);
}

#[tokio::test]
async fn a_pipe_prints_one_table_with_unknown_values_on_an_older_service() {
    let api = Router::new().route("/api/vms", get(async || Json(json!([{
        "id":ID,"name":"legacy","state":"running","template":"alpine","templateVersion":"1",
        "cpu":1,"ram":512,"diskGb":2,"startupTimeline":[],"egressPolicy":"internet",
        "hostname":"fc-aaaaaaaaaaaa","microNetworkId":ID,"storageRoot":"default",
        "usageHistory":[],"env":{"EXAMPLE":""}
    }])))).route("/api/host", get(async || Json(host())));
    let text = command(api.clone(), &[]).await;
    assert_eq!(text.lines().count(), 3);
    assert!(text.contains("- / 512"));
    assert!(!text.contains('\x1b'));
    let json = command(api, &["--json"]).await;
    assert!(!json.contains("env"));
    assert!(!json.contains("EXAMPLE"));
}

#[tokio::test]
async fn an_ambiguous_name_suggests_the_matching_ids() {
    let other = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let api = Router::new().route(
        "/api/usage",
        get(async move || {
            Json(json!({
                "host":host(),"vms":[
                    {"id":ID,"name":"dup","state":"stopped","cpu":1,"ram":512,"diskGb":2},
                    {"id":other,"name":"dup","state":"running","cpu":1,"ram":512,"diskGb":2}
                ]
            }))
        }),
    );
    let out = output(api, &["dup"]).await;
    let message = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success());
    assert!(message.contains(ID) && message.contains(other));
    assert!(!message.contains("interactively"));
}

#[tokio::test]
async fn a_failed_snapshot_never_retries_in_a_pipe_or_in_single_result_modes() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let api = Router::new().route(
        "/api/usage",
        get(move || {
            count.fetch_add(1, Ordering::Relaxed);
            async { axum::http::StatusCode::SERVICE_UNAVAILABLE }
        }),
    );
    for args in [&[][..], &["--once"], &["--json"]] {
        let out = output(api.clone(), args).await;
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
    assert_eq!(requests.load(Ordering::Relaxed), 3);
}
