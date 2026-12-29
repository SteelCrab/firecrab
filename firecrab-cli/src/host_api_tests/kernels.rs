use super::*;

fn release(installed: bool) -> Value {
    json!({"version":"7.4", "architecture":"aarch64", "image":"Image", "imageSha256":"",
        "packageSha256":"", "installed":installed, "inUse":false, "newest":true, "sandboxes":[]})
}

fn vm(state: &str) -> Value {
    let mut vm = vm_response();
    vm["kernelVersion"] = json!("7.3.11");
    vm["kernelUpdatable"] = json!(true);
    vm["state"] = json!(state);
    vm
}

fn ok(value: Value) -> (&'static str, String) {
    ("200 OK", value.to_string())
}

fn settings() -> (&'static str, String) {
    ok(json!({"autoUpdate":true}))
}

#[test]
fn auto_reads_newer_settings_and_writes_only_the_switch() {
    let (code, requests) = run_sequence(
        &["kernel", "auto", "off"],
        &[
            ok(json!({"autoUpdate":true,"channel":"stable"})),
            ok(json!({"autoUpdate":false,"channel":"stable"})),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(sent(&requests[1]), ("PUT", "/api/kernels/settings"));
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[1].body).unwrap(),
        json!({"autoUpdate":false})
    );
}

#[test]
fn update_downloads_once_and_only_marks_a_stopped_sandbox() {
    let mut marked = vm("stopped");
    marked["kernelNext"] = json!("7.4");
    let (code, requests) = run_sequence(
        &["kernel", "update", "web-1", "--json", "--restart"],
        &[
            settings(),
            ok(json!([vm("stopped")])),
            ok(json!([release(false)])),
            ok(
                json!({"version":"7.4","status":"running","log":"","downloadedBytes":5,"totalBytes":10}),
            ),
            ok(json!({"version":"7.4","status":"succeeded","log":""})),
            ok(marked),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(requests.len(), 6);
    assert_eq!(sent(&requests[3]), ("POST", "/api/kernels/7.4/install"));
    assert_eq!(requests[5].method, "PUT");
    assert_eq!(requests[5].path, format!("/api/vms/{VM_ID}/kernel"));
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[5].body).unwrap(),
        json!({"version":"7.4"})
    );
}

#[test]
fn a_restart_checks_the_actual_kernel_and_reports_a_rollback_as_failure() {
    for back in [true, false] {
        let mut final_vm = vm("running");
        if back {
            final_vm["kernelRefused"] = json!({"version":"7.4","reason":"guest_ended","atMs":42});
        } else {
            final_vm["kernelVersion"] = json!("7.4");
        }
        let (code, requests) = run_sequence(
            &["kernel", "update", "--all", "--restart", "--json"],
            &[
                settings(),
                ok(json!([vm("running")])),
                ok(json!([release(true)])),
                ok(vm("running")),
                ok(vm("stopped")),
                ok(vm("starting")),
                ok(final_vm),
            ],
        );
        assert_eq!(code, i32::from(back));
        assert_eq!(requests.len(), 7);
        assert_eq!(requests[4].path, format!("/api/vms/{VM_ID}/stop"));
        assert_eq!(requests[5].path, format!("/api/vms/{VM_ID}/start"));
        assert_eq!(requests[6].method, "GET");
    }
}

#[test]
fn older_services_and_uninstalled_downgrades_never_receive_mutations() {
    let (code, request) = run_once(&["kernel", "auto", "off"], "404 Not Found", "{}");
    assert_eq!(code, 1);
    assert_eq!(sent(&request), ("GET", "/api/kernels/settings"));
    let (code, requests) = run_sequence(
        &["kernel", "update", "web-1", "--version", "7.3.7"],
        &[
            settings(),
            ok(json!([vm("running")])),
            ok(json!([release(true)])),
        ],
    );
    assert_eq!(code, 1);
    assert!(requests.iter().all(|r| r.method == "GET"));
}

#[test]
fn a_failed_start_names_the_kernel_the_host_could_not_restore() {
    let mut failed = vm("error");
    failed["startupTimeline"] = json!([{
        "step":"preparingDisk", "outcome":"failed", "startedAtMs":1, "endedAtMs":2,
        "detail":"Kernel 7.3.11 is missing or damaged and could not be downloaded"
    }]);
    let client = crate::api_client::ApiClient::new("http://127.0.0.1:1".into());
    let err = crate::vm::wait_until_running(
        &client,
        serde_json::from_value(failed).unwrap(),
        std::time::Duration::ZERO,
    )
    .unwrap_err();
    assert!(err.to_string().contains("7.3.11"));
}

#[test]
fn cleanup_deletes_only_verified_unused_files() {
    let mut used = release(true);
    used["inUse"] = json!(true);
    used["version"] = json!("7.3.10");
    let (code, requests) = run_sequence(
        &["kernel", "delete", "--unused"],
        &[
            settings(),
            ok(json!([used, release(true)])),
            ("204 No Content", String::new()),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(sent(&requests[2]), ("DELETE", "/api/kernels/7.4"));
}

#[test]
fn the_parser_rejects_mixed_targets_and_bad_release_paths() {
    for args in [
        vec!["update"],
        vec!["delete"],
        vec!["delete", "--unused", "7.4"],
        vec!["update", "web-1", "--all"],
        vec!["delete", "../vms"],
        vec!["update", "--all", "--version", "7.4.1.2"],
    ] {
        assert!(Cli::try_parse_from(["firecrab", "kernel"].into_iter().chain(args)).is_err());
    }
}
