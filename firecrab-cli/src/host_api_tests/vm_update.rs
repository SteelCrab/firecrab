use super::*;

fn update(args: &[&str], replies: &[(&str, String)]) -> (i32, Vec<CapturedRequest>) {
    let mut command = vec!["vm", "update", VM_ID];
    command.extend(args);
    run_sequence(&command, replies)
}

fn ok(value: Value) -> (&'static str, String) {
    ("200 OK", value.to_string())
}

fn methods(requests: &[CapturedRequest]) -> Vec<String> {
    requests
        .iter()
        .map(|r| format!("{} {}", r.method, r.path.replace(VM_ID, "id")))
        .collect()
}

#[test]
fn update_needs_a_change_and_only_accepts_valid_port_numbers() {
    for flags in [
        &[][..],
        &["--restart", "--json"],
        &["--unpublish", "0"],
        &["--unpublish", "65536"],
        &["--unpublish", "80/invalid"],
        &["-p", "80:0"],
    ] {
        let mut args = vec!["firecrab", "vm", "update", "web"];
        args.extend(flags);
        assert!(Cli::try_parse_from(args).is_err());
    }
}

#[test]
fn a_mixed_update_checks_first_keeps_egress_and_waits_for_the_new_boot() {
    for state in ["running", "paused"] {
        let mut old = attached(false);
        old["state"] = json!(state);
        old["egressPolicy"] = json!("isolated");
        let mut changed = old.clone();
        changed["state"] = json!("stopped");
        changed["name"] = json!("next");
        changed["ram"] = json!(2048);
        changed["ipv4"] = json!("172.31.0.99");
        let (code, requests) = update(
            &[
                "--name",
                "next",
                "--ram",
                "2048",
                "--address",
                "172.31.0.99",
                "--restart",
                "-p",
                "55333:53/udp",
                "--json",
            ],
            &[
                ok(old.clone()),
                ok(json!([old])),
                ok(json!([network_response()])),
                ("200 OK", vm_in_state("stopped")),
                ok(changed.clone()),
                ok(changed),
                ("200 OK", vm_in_state("starting")),
                ("200 OK", vm_in_state("running")),
            ],
        );
        assert_eq!(code, 0);
        assert_eq!(
            methods(&requests),
            [
                "GET /api/vms/id",
                "GET /api/vms",
                "GET /api/micro-networks",
                "POST /api/vms/id/stop",
                "PUT /api/vms/id",
                "PUT /api/vms/id/port-forwards",
                "POST /api/vms/id/start",
                "GET /api/vms/id",
            ]
        );
        let body: Value = serde_json::from_slice(&requests[4].body).unwrap();
        assert_eq!(
            body,
            json!({"cpu":1,"ram":2048,"diskGb":2,"name":"next","ipv4":"172.31.0.99","egressPolicy":"isolated"})
        );
    }
}

#[test]
fn bad_changes_and_a_missing_restart_flag_never_stop_the_vm() {
    let mut other = vm_response();
    other["id"] = json!(NETWORK_ID);
    other["name"] = json!("other");
    other["ipv4"] = json!("172.31.0.12");
    other["portForwards"] = json!([{"hostPort":55122,"guestPort":80}]);
    let mut running = attached(false);
    running["state"] = json!("running");
    for args in [
        &["--name", "new", "--cpu", "2"][..],
        &["--disk-gb", "1", "--restart"],
        &["--name", "other", "--restart"],
        &["--address", "172.31.0.12", "--restart"],
        &["--address", "172.31.0.1", "--restart"],
        &["--address", "172.31.0.255", "--restart"],
        &["--address", "10.0.0.2", "--restart"],
        &["--cpu", "0", "--restart"],
        &["--ram", "768", "--restart"],
        &["--disk-gb", "501", "--restart"],
        &["--cpu", "4", "--restart", "-p", "55122:80"],
        &["--name", "bad name", "--restart"],
    ] {
        let (code, req) = update(
            args,
            &[
                ok(running.clone()),
                ok(json!([other])),
                ok(json!([network_response()])),
            ],
        );
        assert_ne!(code, 0);
        assert!(req.iter().all(|r| r.method == "GET"), "{args:?}");
    }
}

#[test]
fn stopping_saving_publishing_and_starting_can_each_fail_independently() {
    for at in 0..=5 {
        let mut replies = vec![
            ("200 OK", vm_in_state("running")),
            ok(json!([])),
            ("200 OK", vm_in_state("stopped")),
            ok(vm_response()),
            ok(vm_response()),
            ("200 OK", vm_in_state("running")),
        ];
        replies[at] = (
            "500 Error",
            json!({"error":{"code":"internal_error"}}).to_string(),
        );
        if at == 3 {
            replies.remove(4);
        }
        let (code, req) = update(&["--cpu", "4", "--restart", "-p", "55333:53/udp"], &replies);
        assert_ne!(code, 0);
        let writes: Vec<_> = methods(&req)
            .into_iter()
            .filter(|s| !s.starts_with("GET"))
            .collect();
        match at {
            0 | 1 => assert!(writes.is_empty()),
            2 => assert_eq!(writes, ["POST /api/vms/id/stop"]),
            3 => assert_eq!(
                writes,
                [
                    "POST /api/vms/id/stop",
                    "PUT /api/vms/id",
                    "POST /api/vms/id/start"
                ]
            ),
            _ => assert_eq!(
                writes,
                [
                    "POST /api/vms/id/stop",
                    "PUT /api/vms/id",
                    "PUT /api/vms/id/port-forwards",
                    "POST /api/vms/id/start"
                ]
            ),
        }
    }
}

#[test]
fn live_changes_never_stop_and_port_replacements_preserve_other_protocols() {
    let mut vm = attached(false);
    vm["state"] = json!("running");
    vm["portForwards"] = json!([
        {"hostPort":8100,"guestPort":80},{"hostPort":8100,"guestPort":81,"protocol":"udp"},{"hostPort":8200,"guestPort":82}
    ]);
    let (code, req) = update(
        &[
            "--name",
            "new",
            "--cpu",
            "1",
            "--restart",
            "-p",
            "8100:3000",
            "--unpublish",
            "8200",
        ],
        &[
            ok(vm.clone()),
            ok(json!([])),
            ok(vm.clone()),
            ok(vm.clone()),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(
        methods(&req),
        [
            "GET /api/vms/id",
            "GET /api/vms",
            "PUT /api/vms/id",
            "PUT /api/vms/id/port-forwards"
        ]
    );
    let body: Value = serde_json::from_slice(&req[3].body).unwrap();
    assert_eq!(
        body,
        json!({"portForwards":[{"hostPort":8100,"guestPort":3000,"protocol":"tcp"},{"hostPort":8100,"guestPort":81,"protocol":"udp"}]})
    );
    let (code, req) = update(&["--unpublish", "8100/udp"], &[ok(vm.clone()), ok(vm)]);
    assert_eq!(code, 0);
    assert_eq!(
        methods(&req),
        ["GET /api/vms/id", "PUT /api/vms/id/port-forwards"]
    );
}

#[test]
fn a_busy_tcp_port_prevents_even_a_requested_restart() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (code, req) = update(
        &["--restart", "--cpu", "2", "-p", &format!("{port}:1234")],
        &[("200 OK", vm_in_state("running")), ok(json!([]))],
    );
    assert_ne!(code, 0);
    assert_eq!(methods(&req), ["GET /api/vms/id", "GET /api/vms"]);
}

const SECOND: &str = "cccccccc-1111-2222-3333-444444444444";

fn two_networks() -> Value {
    let mut other = network_response();
    other["id"] = json!(SECOND);
    other["name"] = json!("office");
    other["subnetCidr"] = json!("10.19.0.0/24");
    other["gateway"] = json!("10.19.0.1");
    json!([network_response(), other])
}

fn attached(two: bool) -> Value {
    let mut vm = vm_response();
    vm["maxNetworks"] = json!(4);
    vm["networks"] = json!([{"networkId":NETWORK_ID,"ipv4":"172.31.0.10","internet":false,"securityGroupId":null,"mac":"02:fc:00:00:00:01","ipv6":null}]);
    if two {
        vm["networks"].as_array_mut().unwrap().push(json!({"networkId":SECOND,"ipv4":"10.19.0.8","internet":false,"securityGroupId":null,"ipv6":null,"mac":"02:fc:00:00:00:02"}));
    }
    vm
}

#[test]
fn adding_a_network_never_opens_internet_and_restarts_only_once_for_size_too() {
    let mut old = attached(false);
    old["state"] = json!("running");
    let new = attached(true);
    let mut on = new.clone();
    on["state"] = json!("running");
    let (status, requests) = update(
        &["--network", "office", "--ram", "2048", "--restart"],
        &[
            ok(old),
            ok(two_networks()),
            ("200 OK", vm_in_state("stopped")),
            ok(new.clone()),
            ok(new),
            ok(on),
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(
        methods(&requests),
        [
            "GET /api/vms/id",
            "GET /api/micro-networks",
            "POST /api/vms/id/stop",
            "PUT /api/vms/id/networks",
            "PUT /api/vms/id",
            "POST /api/vms/id/start"
        ]
    );
    let body: Value = serde_json::from_slice(&requests[3].body).unwrap();
    assert_eq!(
        body,
        json!({"networks":[{"networkId":NETWORK_ID,"internet":false},{"networkId":SECOND,"internet":false}]})
    );
}

#[test]
fn updating_by_id_changes_only_named_values_and_checks_the_address_before_writing() {
    let old = attached(true);
    let args = format!("{SECOND},address=10.19.0.11,internet=on");
    let (code, requests) = update(
        &["--network", &args],
        &[
            ok(old.clone()),
            ok(two_networks()),
            ok(json!([old.clone()])),
            ok(old),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(
        methods(&requests),
        [
            "GET /api/vms/id",
            "GET /api/micro-networks",
            "GET /api/vms",
            "PUT /api/vms/id/networks"
        ]
    );
    let request: Value = serde_json::from_slice(&requests[3].body).unwrap();
    assert_eq!(
        request["networks"][1],
        json!({"networkId":SECOND,"internet":true,"ipv4":"10.19.0.11"})
    );
}

#[test]
fn last_network_can_be_replaced_but_locks_old_services_and_invalid_choices_prevent_writes() {
    let (status, requests) = update(
        &["--remove-network", "lab", "--network", "office"],
        &[ok(attached(false)), ok(two_networks()), ok(attached(false))],
    );
    assert_eq!(status, 0);
    let body: Value = serde_json::from_slice(&requests[2].body).unwrap();
    assert_eq!(
        body,
        json!({"networks":[{"networkId":SECOND,"internet":false}]})
    );
    let mut locked = attached(false);
    locked["networkLock"] = json!({"kind":"stack","name":"web"});
    let mut full = attached(false);
    full["maxNetworks"] = json!(1);
    for (old, args) in [
        (attached(false), vec!["--remove-network", "lab"]),
        (attached(true), vec!["--address", "172.31.0.5"]),
        (
            attached(false),
            vec!["--network", "office,address=10.19.0.1"],
        ),
        (
            attached(false),
            vec!["--network", "office", "--network", SECOND],
        ),
        (attached(false), vec!["--network", "unknown"]),
        (vm_response(), vec!["--network", "office", "--cpu", "4"]),
        (locked, vec!["--network", "office", "--restart"]),
        (full, vec!["--network", "office"]),
    ] {
        let (code, requests) = update(
            &args,
            &[
                ok(old),
                ok(two_networks()),
                ok(json!([])),
                ok(attached(false)),
            ],
        );
        assert_ne!(code, 0, "{args:?}");
        assert!(requests.iter().all(|r| r.method == "GET"), "{args:?}");
    }
}

#[test]
fn create_by_name_leaves_the_subnet_choice_to_the_service_and_show_accepts_vm_id() {
    let (code, create) = run_once(
        &["network", "create", "office", "--json"],
        "201 Created",
        &network_response().to_string(),
    );
    assert_eq!(code, 0);
    let req: Value = serde_json::from_slice(&create.body).unwrap();
    assert_eq!(req["name"], "office");
    assert!(req.get("subnetCidr").is_none());
    let (code, get) = run_once(
        &["vm", "show", VM_ID],
        "200 OK",
        &attached(true).to_string(),
    );
    assert_eq!(code, 0);
    assert_eq!(get.path, format!("/api/vms/{VM_ID}"));
}

#[test]
fn a_later_resource_write_keeps_the_new_default_routes_policy_and_restores_cards_on_error() {
    let mut old = attached(false);
    old["state"] = json!("running");
    old["networks"][0]["internet"] = json!(true);
    old["networks"][0]["securityGroupId"] = json!(VM_ID);
    let mut changed = attached(false);
    changed["egressPolicy"] = json!("isolated");
    let (status, requests) = update(
        &["--network", "lab,internet=off", "--cpu", "2", "--restart"],
        &[
            ok(old.clone()),
            ok(two_networks()),
            ("200 OK", vm_in_state("stopped")),
            ok(changed),
            ("409 Conflict", "capacity".into()),
            ok(attached(false)),
            ok(old),
        ],
    );
    assert_ne!(status, 0);
    assert_eq!(
        methods(&requests),
        [
            "GET /api/vms/id",
            "GET /api/micro-networks",
            "POST /api/vms/id/stop",
            "PUT /api/vms/id/networks",
            "PUT /api/vms/id",
            "PUT /api/vms/id/networks",
            "POST /api/vms/id/start"
        ]
    );
    let body: Value = serde_json::from_slice(&requests[4].body).unwrap();
    assert_eq!(body["egressPolicy"], "isolated");
    let restored: Value = serde_json::from_slice(&requests[5].body).unwrap();
    assert_eq!(
        restored["networks"][0],
        json!({"networkId":NETWORK_ID,"internet":true,"ipv4":"172.31.0.10","securityGroupId":VM_ID})
    );
}

#[test]
fn a_running_setup_or_an_address_taken_by_a_secondary_card_prevents_even_a_stop() {
    let mut old = attached(false);
    old["networkLock"] = json!({"kind":"setup"});
    old["state"] = json!("running");
    let mut other = attached(true);
    other["id"] = json!(SECOND);
    let (status, requests) = update(
        &["--name", "new"],
        &[ok(old.clone()), ok(json!([])), ok(old.clone())],
    );
    assert_ne!(status, 0);
    assert_eq!(requests.len(), 1);
    old["networkLock"] = Value::Null;
    let (status, requests) = update(
        &["--network", "office,address=10.19.0.8", "--restart"],
        &[ok(old), ok(two_networks()), ok(json!([other]))],
    );
    assert_ne!(status, 0);
    assert_eq!(
        methods(&requests),
        ["GET /api/vms/id", "GET /api/micro-networks", "GET /api/vms"]
    );
}

#[test]
fn a_service_without_max_networks_is_refused_before_stopping_for_a_name_or_address() {
    for args in [
        &["--name", "next", "--cpu", "2", "--restart"][..],
        &["--address", "172.31.0.9", "--restart"],
    ] {
        let mut replies = vec![("200 OK", vm_in_state("running")), ok(json!([]))];
        if args[0] == "--address" {
            replies.push(ok(json!([network_response()])));
        }
        replies.push(("409 Conflict", "stop should never be called".into()));
        let (code, req) = update(args, &replies);
        assert_ne!(code, 0);
        assert_eq!(methods(&req), ["GET /api/vms/id"]);
    }
}
