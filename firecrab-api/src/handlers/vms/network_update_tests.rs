use super::test_support::{record, seed_vm, test_state};
use super::*;
use crate::firecracker::test_support::short_tempdir;
use crate::network::NetworkClient;
use firecrab_helper_protocol::{
    PROTOCOL_VERSION,
    framing::{read_frame, write_frame},
    network::{HelperFailure, NetworkRequest, NetworkRequestEnvelope, NetworkResponseEnvelope},
};
use std::sync::Mutex;

fn network(state: &AppState, cidr: &str) -> Uuid {
    let id = Uuid::new_v4();
    let spec = SubnetSpec::parse(id, cidr).unwrap();
    let value = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": format!("network-{id}"),
        "subnetCidr": cidr,
        "gateway": spec.gateway(),
        "internetEnabled": false,
        "dnsMode": "legacy_forward",
    }))
    .unwrap();
    state.store.insert_micro_network(&value).unwrap();
    id
}
fn request(vm: &VmRecord, target: Option<Uuid>) -> UpdateVmResourcesRequest {
    UpdateVmResourcesRequest {
        name: None,
        ipv4: None,
        micro_network_id: target,
        cpu: vm.cpu,
        ram: vm.ram,
        disk_gb: vm.disk_gb,
        egress_policy: vm.egress_policy,
        env: None,
        security_group_id: None,
    }
}
async fn update(
    state: &AppState,
    vm: &VmRecord,
    req: UpdateVmResourcesRequest,
) -> Result<Json<VmResponse>, AppError> {
    update_vm(
        State(state.clone()),
        Extension(RequestId(Uuid::new_v4())),
        Path(vm.id.to_string()),
        ValidatedJson(req),
    )
    .await
}
fn helper(
    root: &std::path::Path,
    fail_sync: bool,
) -> (NetworkClient, Arc<Mutex<Vec<NetworkRequest>>>) {
    helper_with_plan(
        root,
        HelperPlan {
            fail_sync,
            ..Default::default()
        },
    )
}

#[derive(Clone, Default)]
struct HelperPlan {
    fail_sync: bool,
    config: serde_json::Value,
    failed_tap: Option<Uuid>,
    conflict: Option<Ipv4Addr>,
    fail_pipe: bool,
}

fn helper_with_plan(
    root: &std::path::Path,
    plan: HelperPlan,
) -> (NetworkClient, Arc<Mutex<Vec<NetworkRequest>>>) {
    let socket = root.join("capture.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let received = log.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let received = received.clone();
            let plan = plan.clone();
            tokio::spawn(async move {
                let Ok(envelope) = read_frame::<_, NetworkRequestEnvelope>(&mut stream).await
                else {
                    return;
                };
                let error = match &envelope.request {
                    NetworkRequest::ApplyVmPolicy { ipv4, .. } if Some(*ipv4) == plan.conflict => {
                        Some("nft rejected vm_egress: File exists")
                    }
                    NetworkRequest::Pipe { .. } if plan.fail_pipe => Some("missing Pipe CLI"),
                    NetworkRequest::SyncDhcpLeases { .. } if plan.fail_sync => Some("DHCP failed"),
                    NetworkRequest::CreateTap { vm_id, .. } if plan.failed_tap == Some(*vm_id) => {
                        Some("TAP failed")
                    }
                    _ => None,
                };
                let pipe = matches!(envelope.request, NetworkRequest::Pipe { .. }).then(|| {
                    serde_json::from_value(serde_json::json!({
                        "config": plan.config,
                        "units": [],
                        "nginxAvailable": false,
                        "cloudflaredAvailable": false
                    }))
                    .unwrap()
                });
                received.lock().unwrap().push(envelope.request);
                let response = NetworkResponseEnvelope {
                    version: PROTOCOL_VERSION,
                    request_id: envelope.request_id,
                    pipe,
                    result: match error {
                        Some(detail) => Err(HelperFailure::Internal {
                            detail: detail.into(),
                        }),
                        None => Ok(()),
                    },
                };
                let _ = write_frame(&mut stream, &response).await;
            });
        }
    });
    (NetworkClient::with_socket_path(socket), log)
}
fn assert_lease(state: &AppState, vm: Uuid, lease: &Lease) {
    let actual = state.store.active_lease(vm).unwrap().unwrap();
    assert_eq!(
        (actual.ipv4, actual.ipv6, actual.mac),
        (lease.ipv4, lease.ipv6, lease.mac)
    );
}

#[tokio::test]
async fn move_updates_record_lease_dhcp_membership_and_next_start_without_live_tap_work() {
    for status in [VmState::Created, VmState::Stopped, VmState::Error] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let mut vm = record("network-move", Uuid::new_v4());
        vm.state = status;
        seed_vm(&state, &vm);
        let target = network(&state, "10.50.0.0/24");
        let old = state.store.active_lease(vm.id).unwrap().unwrap();
        let (client, log) = helper(root.path(), false);
        let state = state.with_test_network(client);
        let changed = update(&state, &vm, request(&vm, Some(target)))
            .await
            .unwrap()
            .0;
        assert_eq!(changed.micro_network_id, target);
        assert!(changed.ipv4.as_ref().unwrap().starts_with("10.50.0."));
        assert_eq!(
            state.store.load_all().unwrap()[&vm.id].micro_network_id,
            target
        );
        assert_eq!(state.vms.lock().unwrap()[&vm.id].micro_network_id, target);
        assert!(
            !state
                .store
                .micro_network_has_active_leases(vm.micro_network_id)
                .unwrap()
        );
        assert!(state.store.micro_network_has_active_leases(target).unwrap());
        let original_members = crate::handlers::micro_networks::get_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.micro_network_id.to_string()),
        )
        .await
        .unwrap()
        .0;
        let destination_members = crate::handlers::micro_networks::get_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(target.to_string()),
        )
        .await
        .unwrap()
        .0;
        assert!(original_members.vms.is_empty());
        assert_eq!(destination_members.vms.len(), 1);
        assert_eq!(destination_members.vms[0].id, vm.id);
        assert_eq!(destination_members.vms[0].ipv4, changed.ipv4);
        let lease = state.store.active_lease(vm.id).unwrap().unwrap();
        assert_eq!(lease.mac, old.mac);
        {
            let log = log.lock().unwrap();
            let leases = log
                .iter()
                .find_map(|message| match message {
                    NetworkRequest::SyncDhcpLeases { leases, .. } => Some(leases),
                    _ => None,
                })
                .expect("DHCP synchronization was not requested");
            assert!(leases.iter().any(|entry| entry.ipv4 == lease.ipv4));
            assert!(leases.iter().all(|entry| entry.ipv4 != old.ipv4));
            assert!(!log.iter().any(|message| matches!(
                message,
                NetworkRequest::CreateTap { .. } | NetworkRequest::ApplyVmPolicy { .. }
            )));
        }
        let revision = state.store.lease_revision().unwrap();
        setup_vm_network(&state, &state.store.load_all().unwrap()[&vm.id])
            .await
            .unwrap();
        assert_eq!(
            state.store.lease_revision().unwrap(),
            revision,
            "start reuses the new lease"
        );
        assert_lease(&state, vm.id, &lease);
        assert!(log.lock().unwrap().iter().any(|message| matches!(
            message,
            NetworkRequest::CreateTap { vm_id, micro_network_id }
                if *vm_id == vm.id && *micro_network_id == target
        )));
        let _ = crate::handlers::micro_networks::delete_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.micro_network_id.to_string()),
        )
        .await
        .unwrap();
        assert!(
            state
                .store
                .micro_network(vm.micro_network_id)
                .unwrap()
                .is_none()
        );
        let error = crate::handlers::micro_networks::delete_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(target.to_string()),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn same_or_omitted_network_preserves_the_lease_and_running_env_updates() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("unchanged", Uuid::new_v4());
    vm.state = VmState::Running;
    seed_vm(&state, &vm);
    let lease = state.store.active_lease(vm.id).unwrap().unwrap();
    let revision = state.store.lease_revision().unwrap();
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    for target in [None, Some(vm.micro_network_id)] {
        let mut req = request(&vm, target);
        req.env = Some(BTreeMap::from([("APP".into(), "new".into())]));
        let result = update(&state, &vm, req).await.unwrap().0;
        assert_eq!(result.env.get("APP").map(String::as_str), Some("new"));
        assert_eq!(result.micro_network_id, vm.micro_network_id);
        assert_lease(&state, vm.id, &lease);
        assert_eq!(state.store.lease_revision().unwrap(), revision);
    }
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn unknown_network_and_live_states_fail_before_changing_resources_or_lease() {
    for status in [
        VmState::Created,
        VmState::Running,
        VmState::Starting,
        VmState::Stopping,
        VmState::Paused,
    ] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let mut vm = record("reject-move", Uuid::new_v4());
        vm.state = status;
        seed_vm(&state, &vm);
        let lease = state.store.active_lease(vm.id).unwrap().unwrap();
        let error = update(&state, &vm, request(&vm, Some(Uuid::new_v4())))
            .await
            .err()
            .unwrap();
        if status == VmState::Created {
            assert!(error.field_names().contains(&"microNetworkId".to_string()));
            assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
        } else {
            assert_eq!(error.code(), "network_in_use");
            let target = network(&state, "10.51.0.0/24");
            let mut req = request(&vm, Some(target));
            req.env = Some(BTreeMap::new());
            let error = update(&state, &vm, req).await.err().unwrap();
            assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        }
        assert_eq!(state.vms.lock().unwrap()[&vm.id], vm);
        assert_eq!(state.store.load_all().unwrap()[&vm.id], vm);
        assert_lease(&state, vm.id, &lease);
    }
}

#[tokio::test]
async fn exhausted_destination_and_failed_lease_insert_roll_back_vm_and_lease_together() {
    for failure in ["exhausted", "insert"] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let vm = record("rollback-move", Uuid::new_v4());
        seed_vm(&state, &vm);
        let target = network(&state, "10.52.0.0/30");
        if failure == "exhausted" {
            state
                .store
                .allocate_lease(
                    Uuid::new_v4(),
                    SubnetSpec::parse(target, "10.52.0.0/30").unwrap(),
                )
                .unwrap();
        } else {
            let conn = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
            conn.execute_batch(&format!(
                "CREATE TRIGGER reject_new_lease BEFORE INSERT ON network_leases
                 WHEN NEW.micro_network_id='{target}'
                 BEGIN SELECT RAISE(FAIL,'injected lease insert error'); END;"
            ))
            .unwrap();
        }
        let lease = state.store.active_lease(vm.id).unwrap().unwrap();
        let revision = state.store.lease_revision().unwrap();
        let mut req = request(&vm, Some(target));
        req.cpu = 2;
        req.env = Some(BTreeMap::from([("APP".into(), "changed".into())]));
        let error = update(&state, &vm, req).await.err().unwrap();
        if failure == "exhausted" {
            assert!(error.field_names().contains(&"microNetworkId".to_string()));
        }
        assert_eq!(
            error.into_response().status(),
            if failure == "exhausted" {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        );
        assert_eq!(state.store.load_all().unwrap()[&vm.id], vm);
        assert_eq!(state.vms.lock().unwrap()[&vm.id], vm);
        assert_lease(&state, vm.id, &lease);
        assert_eq!(state.store.lease_revision().unwrap(), revision);
    }
}

#[tokio::test]
async fn network_move_does_not_detach_an_incompatible_security_group_implicitly() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("protected", Uuid::new_v4());
    seed_vm(&state, &vm);
    let group = Uuid::new_v4();
    state
        .store
        .insert_security_group(
            &serde_json::from_value(serde_json::json!({
                "id": group,
                "name": "original",
                "microNetworkId": vm.micro_network_id,
                "rules": [],
            }))
            .unwrap(),
        )
        .unwrap();
    vm.security_group_id = Some(group);
    state.store.update(&vm).unwrap();
    state.vms.lock().unwrap().insert(vm.id, vm.clone());
    let target = network(&state, "10.53.0.0/24");
    let lease = state.store.active_lease(vm.id).unwrap().unwrap();
    let error = update(&state, &vm, request(&vm, Some(target)))
        .await
        .err()
        .unwrap();
    assert!(error.field_names().contains(&"securityGroupId".to_string()));
    assert_eq!(
        state.store.load_all().unwrap()[&vm.id].security_group_id,
        Some(group)
    );
    assert_lease(&state, vm.id, &lease);
    let mut req = request(&vm, Some(target));
    req.security_group_id = Some(None);
    let result = update(&state, &vm, req).await.unwrap().0;
    assert_eq!(result.security_group_id, None);
    assert_eq!(result.micro_network_id, target);
    let moved = state.vms.lock().unwrap()[&vm.id].clone();
    let mut req = request(&moved, Some(vm.micro_network_id));
    req.security_group_id = Some(Some(group));
    let restored = update(&state, &moved, req).await.unwrap().0;
    assert_eq!(restored.micro_network_id, vm.micro_network_id);
    assert_eq!(restored.security_group_id, Some(group));
}

#[tokio::test]
async fn stale_error_state_with_a_live_shim_lock_cannot_change_network() {
    use std::os::fd::AsRawFd;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("orphaned", Uuid::new_v4());
    vm.state = VmState::Error;
    seed_vm(&state, &vm);
    let target = network(&state, "10.54.0.0/24");
    let paths =
        crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(&vm.storage_root), vm.id);
    std::fs::create_dir_all(&paths.dir).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(paths.dir.join("vm.lock"))
        .unwrap();
    // SAFETY: this test owns the file descriptor and drop releases its lock.
    assert_eq!(
        unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let error = update(&state, &vm, request(&vm, Some(target)))
        .await
        .err()
        .unwrap();
    assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    assert_eq!(
        state.store.load_all().unwrap()[&vm.id].micro_network_id,
        vm.micro_network_id
    );
}

#[tokio::test]
async fn dhcp_failure_reports_the_committed_network_and_keeps_the_new_lease() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("dhcp-failure", Uuid::new_v4());
    seed_vm(&state, &vm);
    let target = network(&state, "10.55.0.0/24");
    let (client, _log) = helper(root.path(), true);
    let state = state.with_test_network(client);
    let error = update(&state, &vm, request(&vm, Some(target)))
        .await
        .err()
        .unwrap();
    assert!(error.description().contains("change was saved"));
    assert_eq!(
        error.into_response().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        state.store.load_all().unwrap()[&vm.id].micro_network_id,
        target
    );
    assert_eq!(state.vms.lock().unwrap()[&vm.id].micro_network_id, target);
    assert!(
        state
            .store
            .active_lease(vm.id)
            .unwrap()
            .unwrap()
            .ipv4
            .to_string()
            .starts_with("10.55.0.")
    );
}

#[tokio::test]
async fn cancelled_http_waiter_cannot_release_the_move_guard_before_commit_and_sync() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("cancelled-move", Uuid::new_v4());
    seed_vm(&state, &vm);
    let target = network(&state, "10.56.0.0/24");
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    let blocker = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let moving = state.clone();
    let original = vm.clone();
    let first =
        tokio::spawn(
            async move { update(&moving, &original, request(&original, Some(target))).await },
        );
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.vms.lock().unwrap()[&vm.id].micro_network_id != target {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    first.abort();
    let following = state.clone();
    let original = vm.clone();
    let second =
        tokio::spawn(async move { update(&following, &original, request(&original, None)).await });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !second.is_finished(),
        "a cancelled HTTP waiter released the live move's guard"
    );
    blocker.execute_batch("ROLLBACK").unwrap();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), second)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        state.store.load_all().unwrap()[&vm.id].micro_network_id,
        target
    );
    assert_eq!(state.vms.lock().unwrap()[&vm.id].micro_network_id, target);
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|request| matches!(request, NetworkRequest::SyncDhcpLeases { .. }))
    );
}

#[tokio::test]
async fn a_former_member_can_be_edited_moved_and_deleted_and_protects_its_image() {
    let root = short_tempdir();
    std::fs::create_dir(root.path().join("data")).unwrap();
    rusqlite::Connection::open(root.path().join("data/firecrab.db"))
        .unwrap()
        .execute_batch(include_str!("../../persistence/retire_pools/0.5.3.sql"))
        .unwrap();
    let state = test_state(root.path()).await;
    let vm = state
        .store
        .load_all()
        .unwrap()
        .into_values()
        .next()
        .unwrap();
    assert_eq!(vm.state, VmState::Stopped);
    assert!(keeps_its_files(&vm));
    let request_id = Extension(RequestId(Uuid::new_v4()));
    let error = crate::handlers::images::delete_image(
        State(state.clone()),
        Path(vm.template.clone()),
        request_id,
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), "in_use");
    assert!(error.field_names().contains(&"vms".to_owned()));

    let target = network(&state, "10.57.0.0/24");
    let mut edit = request(&vm, Some(target));
    edit.name = Some("my-work".into());
    edit.egress_policy = EgressPolicy::Isolated;
    let changed = update(&state, &vm, edit).await.unwrap().0;
    assert_eq!(changed.name, "my-work");
    assert_eq!(changed.micro_network_id, target);
    assert_eq!(changed.egress_policy, EgressPolicy::Isolated);
    assert_eq!(changed.storage_root, vm.storage_root);
    delete_vm(State(state.clone()), request_id, Path(vm.id.to_string()))
        .await
        .unwrap();
    assert!(!state.store.load_all().unwrap().contains_key(&vm.id));
    assert!(state.store.active_lease(vm.id).unwrap().is_none());
}

#[tokio::test]
async fn queue_engines_cannot_be_moved_through_vm_resource_updates() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("engine", Uuid::new_v4());
    vm.purpose = crate::model::VmPurpose::Queue;
    seed_vm(&state, &vm);
    let target = network(&state, "10.57.0.0/24");
    let error = update(&state, &vm, request(&vm, Some(target)))
        .await
        .err()
        .unwrap();
    assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    assert_eq!(state.store.load_all().unwrap()[&vm.id], vm);
}

#[tokio::test]
async fn renames_work_in_all_settled_states_but_mixed_changes_need_an_inactive_vm() {
    use VmState::*;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    for status in [
        Created, Starting, Running, Pausing, Paused, Resuming, Stopping, Stopped, Error,
    ] {
        for mixed in [false, true] {
            let mut vm = record(&format!("old-{status:?}-{mixed}"), Uuid::new_v4());
            vm.state = status;
            seed_vm(&state, &vm);
            let mut req = request(&vm, None);
            let name = format!("new-{status:?}-{mixed}");
            req.name = Some(name.clone());
            if mixed {
                req.cpu += 1;
            }
            let allowed =
                status.can_edit_resources() || !mixed && matches!(status, Running | Paused);
            let result = update(&state, &vm, req).await;
            assert_eq!(result.is_ok(), allowed, "{status:?}, mixed {mixed}");
            let stored = state.store.load_all().unwrap();
            assert_eq!(stored[&vm.id].name, if allowed { name } else { vm.name });
            assert_eq!(stored[&vm.id].state, status);
            assert_eq!(stored[&vm.id].cpu, vm.cpu + u8::from(allowed && mixed));
            assert!(stored[&vm.id] == state.vms.lock().unwrap()[&vm.id]);
        }
    }
}

#[tokio::test]
async fn two_renames_to_one_name_have_one_winner_and_a_managed_name_is_reserved_too() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let a = record("one", Uuid::new_v4());
    let b = record("two", Uuid::new_v4());
    let mut c = record("engine", Uuid::new_v4());
    c.purpose = crate::model::VmPurpose::Queue;
    for vm in [&a, &b, &c] {
        seed_vm(&state, vm);
    }
    let rename = |vm, name: &str| {
        let mut req = request(vm, None);
        req.name = Some(name.into());
        req
    };
    let bad = update(&state, &a, rename(&a, "-wrong"))
        .await
        .err()
        .unwrap();
    assert!(bad.field_names().contains(&"name".into()));
    let taken = update(&state, &a, rename(&a, "engine"))
        .await
        .err()
        .unwrap();
    assert_eq!(taken.code(), "name_taken");
    let (one, two) = tokio::join!(
        update(&state, &a, rename(&a, "dev")),
        update(&state, &b, rename(&b, "dev"))
    );
    assert_ne!(one.is_ok(), two.is_ok());
    let conflict = one.err().or(two.err()).unwrap();
    assert_eq!(conflict.code(), "name_taken");
    assert_eq!(conflict.into_response().status(), StatusCode::CONFLICT);
    assert_eq!(
        state
            .store
            .load_all()
            .unwrap()
            .values()
            .filter(|v| v.name == "dev")
            .count(),
        1
    );
}

fn address(vm: &VmRecord, ip: &str) -> UpdateVmResourcesRequest {
    let mut req = request(vm, None);
    req.ipv4 = Some(ip.into());
    req
}

#[tokio::test]
async fn only_free_host_addresses_are_accepted_and_a_released_address_can_be_reused() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let a = record("first", Uuid::new_v4());
    let b = record("second", Uuid::new_v4());
    seed_vm(&state, &a);
    seed_vm(&state, &b);
    let old = state.store.active_lease(a.id).unwrap().unwrap();
    let revision = state.store.lease_revision().unwrap();
    for ip in [
        "172.30.0.0",
        "172.30.0.1",
        "172.30.0.255",
        "10.1.2.3",
        "bad",
    ] {
        let err = update(&state, &a, address(&a, ip)).await.err().unwrap();
        assert_eq!(err.field_names(), ["ipv4"]);
        assert!(
            err.description().contains("172.30.0.2") && err.description().contains("172.30.0.254")
        );
    }
    let mut req = address(&a, "172.30.0.3");
    req.name = Some("taken".into());
    let taken = update(&state, &a, req).await.err().unwrap();
    assert_eq!(taken.code(), "address_taken");
    assert_eq!(taken.into_response().status(), StatusCode::CONFLICT);
    assert_eq!(state.vms.lock().unwrap()[&a.id].name, "first");
    let _ = update(&state, &a, address(&a, "172.30.0.2")).await.unwrap();
    assert_eq!(state.store.lease_revision().unwrap(), revision);
    let changed = update(&state, &a, address(&a, "172.30.0.254"))
        .await
        .unwrap()
        .0;
    assert_eq!(changed.ipv4.as_deref(), Some("172.30.0.254"));
    assert_eq!(changed.mac, Some(old.mac.to_string()));
    assert_eq!(state.store.lease_revision().unwrap(), revision + 1);
    let _ = update(&state, &b, address(&b, "172.30.0.2")).await.unwrap();
    let conn = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
    let n: u32 = conn.query_row("SELECT count(*) FROM network_leases WHERE vm_id=?1 AND ipv4='172.30.0.2' AND released_at IS NOT NULL", [a.id.to_string()], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn a_running_vm_can_repeat_its_address_and_name_but_cannot_move_or_mix_a_rename_and_env() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("online", Uuid::new_v4());
    vm.state = VmState::Running;
    seed_vm(&state, &vm);
    let mut req = address(&vm, "172.30.0.2");
    req.name = Some(vm.name.clone());
    let _ = update(&state, &vm, req.clone()).await.unwrap();
    req.name = Some("new".into());
    req.env = Some(BTreeMap::from([("APP".into(), "new".into())]));
    assert!(update(&state, &vm, req).await.is_err());
    assert!(
        update(&state, &vm, address(&vm, "172.30.0.4"))
            .await
            .is_err()
    );
    assert!(state.vms.lock().unwrap()[&vm.id] == vm);
}

#[tokio::test]
async fn a_selected_address_and_name_survive_a_restart_and_are_used_on_the_new_network() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("original", Uuid::new_v4());
    seed_vm(&state, &vm);
    let old = state.store.active_lease(vm.id).unwrap().unwrap();
    let target = network(&state, "10.58.0.0/24");
    let mut req = address(&vm, "10.58.0.90");
    req.micro_network_id = Some(target);
    req.name = Some("kept".into());
    let _ = update(&state, &vm, req).await.unwrap();
    drop(state);
    let reopened = test_state(root.path()).await;
    assert_eq!(reopened.vms.lock().unwrap()[&vm.id].name, "kept");
    let revision = reopened.store.lease_revision().unwrap();
    setup_vm_network(&reopened, &reopened.store.load_all().unwrap()[&vm.id])
        .await
        .unwrap();
    let lease = reopened.store.active_lease(vm.id).unwrap().unwrap();
    assert_eq!(lease.mac, old.mac);
    assert_eq!(lease.ipv4.to_string(), "10.58.0.90");
    assert_eq!(reopened.store.lease_revision().unwrap(), revision);
}

#[tokio::test]
async fn a_failed_address_insert_rolls_every_field_back_but_a_failed_dhcp_sync_reports_the_saved_change()
 {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("rollback", Uuid::new_v4());
    seed_vm(&state, &vm);
    let old = state.store.active_lease(vm.id).unwrap().unwrap();
    let conn = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
    conn.execute_batch("CREATE TRIGGER refuse BEFORE INSERT ON network_leases BEGIN SELECT RAISE(ABORT,'failed'); END;").unwrap();
    let mut req = address(&vm, "172.30.0.77");
    req.name = Some("new".into());
    req.cpu = 4;
    req.disk_gb = 8;
    let err = update(&state, &vm, req.clone()).await.err().unwrap();
    assert_eq!(
        err.into_response().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert!(state.vms.lock().unwrap()[&vm.id] == vm);
    assert!(state.store.load_all().unwrap()[&vm.id] == vm);
    assert_lease(&state, vm.id, &old);
    conn.execute_batch("DROP TRIGGER refuse").unwrap();
    let (client, _) = helper(root.path(), true);
    let state = state.with_test_network(client);
    let err = update(&state, &vm, req).await.err().unwrap();
    assert!(err.description().contains("change was saved"));
    assert_eq!(
        err.into_response().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(state.store.load_all().unwrap()[&vm.id].name, "new");
    assert_eq!(
        state
            .store
            .active_lease(vm.id)
            .unwrap()
            .unwrap()
            .ipv4
            .to_string(),
        "172.30.0.77"
    );
}

async fn save(
    state: &AppState,
    vm: &VmRecord,
    cards: serde_json::Value,
) -> Result<VmResponse, AppError> {
    update_vm_networks(
        State(state.clone()),
        Extension(RequestId(Uuid::new_v4())),
        Path(vm.id.to_string()),
        ValidatedJson(serde_json::from_value(serde_json::json!({"networks": cards})).unwrap()),
    )
    .await
    .map(|r| r.0)
}

#[tokio::test]
async fn extra_cards_keep_their_addresses_and_never_publish_a_second_name() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("cards", Uuid::new_v4());
    seed_vm(&state, &vm);
    let second = network(&state, "10.60.0.0/24");
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    let first = json!({"networkId":vm.micro_network_id,"internet":false});
    let other = json!({"networkId":second,"internet":false,"ipv4":"10.60.0.23"});
    let old = save(&state, &vm, json!([first, other])).await.unwrap();
    assert_eq!(old.max_networks, Some(4));
    let before = old.networks.unwrap();
    assert_eq!(before[1].ipv4, "10.60.0.23");
    assert_eq!(old.ipv4.as_ref(), Some(&before[0].ipv4));
    let new = save(
        &state,
        &vm,
        json!([{"networkId":second,"internet":false},first]),
    )
    .await
    .unwrap();
    assert_eq!(new.micro_network_id, second);
    assert_eq!(
        new.networks.unwrap(),
        [before[1].clone(), before[0].clone()]
    );
    let revision = state.store.lease_revision().unwrap();
    state.vms.lock().unwrap().get_mut(&vm.id).unwrap().state = VmState::Running;
    save(&state, &vm, json!([other, first])).await.unwrap();
    assert_eq!(state.store.lease_revision().unwrap(), revision);
    assert_eq!(
        update(&state, &vm, request(&vm, Some(second)))
            .await
            .unwrap_err()
            .code(),
        "multiple_networks"
    );
    let requests = log.lock().unwrap();
    let snapshots: Vec<_> = requests
        .iter()
        .filter_map(|r| match r {
            NetworkRequest::SyncDhcpLeases { leases, .. } => Some(leases),
            _ => None,
        })
        .collect();
    assert_eq!(snapshots.len(), 2);
    assert!(
        snapshots
            .iter()
            .all(|s| s.len() == 1 && s[0].vm_id == vm.id)
    );
    assert_eq!(snapshots[1][0].ipv4.to_string(), "10.60.0.23");
}

#[tokio::test]
async fn invalid_lists_never_change_an_existing_lease() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("invalid", Uuid::new_v4());
    seed_vm(&state, &vm);
    let revision = state.store.lease_revision().unwrap();
    let card = json!({"networkId":vm.micro_network_id,"internet":true});
    for body in [
        json!([]),
        json!([card, card]),
        json!([card, card, card, card, card]),
        json!([{"networkId":Uuid::new_v4(),"internet":false}]),
        json!([{"networkId":vm.micro_network_id,"internet":false,"ipv4":"172.30.0.1"}]),
    ] {
        let error = save(&state, &vm, body).await.unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.store.lease_revision().unwrap(), revision);
        assert_eq!(state.vms.lock().unwrap()[&vm.id], vm);
    }
}

#[tokio::test]
async fn four_cards_follow_the_switches_at_start_and_are_torn_down_together() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("four", Uuid::new_v4());
    seed_vm(&state, &vm);
    let networks = [
        network(&state, "10.61.0.0/24"),
        network(&state, "10.62.0.0/24"),
        vm.micro_network_id,
        network(&state, "10.63.0.0/24"),
    ];
    let body = networks.map(|id| json!({"networkId":id,"internet":true}));
    let saved = save(&state, &vm, json!(body)).await.unwrap();
    assert_eq!(saved.micro_network_id, vm.micro_network_id);
    state
        .store
        .set_micro_network_internet(networks[1], true)
        .unwrap();
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    let (_, claimed) = claim_start(
        State(state.clone()),
        Extension(RequestId(Uuid::new_v4())),
        Path(vm.id.to_string()),
    )
    .await
    .unwrap();
    assert_eq!(claimed.micro_network_id, networks[1]);
    let current = vm_response(
        &state,
        &claimed,
        state.store.active_lease(vm.id).unwrap().as_ref(),
    );
    assert_eq!(current.networks, saved.networks);
    let nics = setup_vm_network(&state, &claimed).await.unwrap();
    assert_eq!(nics.len(), 4);
    let cards = state.store.cards(&claimed).unwrap();
    assert_eq!(cards[1].id, vm.id);
    for (nic, index) in nics.iter().zip([1, 0, 2, 3]) {
        assert_eq!(
            nic.guest_mac.to_string(),
            current.networks.as_ref().unwrap()[index].mac
        );
        assert_eq!(
            nic.tap_name,
            firecrab_helper_protocol::network::tap_name(cards[index].id)
        );
    }
    assert_eq!(active_vm_policy_specs(&state).await.unwrap().len(), 4);
    teardown_vm_network(&state, vm.id).await;
    for card in cards {
        let messages = log.lock().unwrap();
        assert!(
            messages
                .iter()
                .any(|r| matches!(r,NetworkRequest::ApplyVmPolicy{vm_id,..} if *vm_id==card.id))
        );
        assert!(
            messages
                .iter()
                .any(|r| matches!(r,NetworkRequest::RemoveVmPolicy{vm_id} if *vm_id==card.id))
        );
        assert!(
            messages
                .iter()
                .any(|r| matches!(r,NetworkRequest::DeleteTap{vm_id} if *vm_id==card.id))
        );
    }
    state.store.delete(vm.id).unwrap();
    for id in networks {
        assert!(!state.store.micro_network_has_active_leases(id).unwrap());
    }
    assert_eq!(state.store.card_ids(vm.id).unwrap(), [vm.id]);
}

#[tokio::test]
async fn a_conflict_on_a_static_card_only_rotates_that_lease() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("rotate", Uuid::new_v4());
    seed_vm(&state, &vm);
    let other = network(&state, "10.64.0.0/24");
    let before = save(
        &state,
        &vm,
        json!([
            {"networkId": vm.micro_network_id, "internet": true},
            {"networkId": other, "internet": false}
        ]),
    )
    .await
    .unwrap();
    let socket = root.path().join("conflict.sock");
    let (_helper, requests) = crate::network::test_support::spawn_policy_collision_helper(
        &socket,
        [Ipv4Addr::new(10, 64, 0, 2)],
    );
    let state = state.with_test_network(NetworkClient::with_socket_path(socket));
    setup_vm_network(&state, &vm).await.unwrap();
    let old = state.store.active_lease(vm.id).unwrap();
    let after = vm_response(&state, &vm, old.as_ref());
    assert_eq!(after.ipv4, before.ipv4);
    assert_eq!(after.networks.unwrap()[1].ipv4, "10.64.0.3");
    assert!(
        requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| matches!(r,NetworkRequest::DeleteTap{vm_id} if *vm_id!=vm.id))
    );
}

#[tokio::test]
async fn a_lease_from_another_bridge_is_never_attached() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("wrong", Uuid::new_v4());
    seed_vm(&state, &vm);
    let conn = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
    conn.execute(
        "UPDATE network_leases SET micro_network_id=?1",
        [Uuid::new_v4().to_string()],
    )
    .unwrap();
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    assert!(setup_vm_network(&state, &vm).await.is_err());
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|r| matches!(r, NetworkRequest::CreateTap { .. }))
    );
}

#[tokio::test]
async fn simultaneous_saves_and_network_deletion_leave_only_whole_lists() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("race", Uuid::new_v4());
    seed_vm(&state, &vm);
    let a = network(&state, "10.65.0.0/24");
    let b = network(&state, "10.66.0.0/24");
    let list = |id: Uuid| json!([{"networkId":vm.micro_network_id,"internet":true},{"networkId":id,"internet":false}]);
    let (one, two) = tokio::join!(save(&state, &vm, list(a)), save(&state, &vm, list(b)));
    assert!(one.is_ok() && two.is_ok());
    let cards = state.store.cards(&vm).unwrap();
    assert_eq!(cards.len(), 2);
    let free = if cards[1].network_id == a { b } else { a };
    let (saved, deleted) = tokio::join!(
        save(&state, &vm, list(free)),
        crate::handlers::micro_networks::delete_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(free.to_string())
        )
    );
    assert_ne!(saved.is_ok(), deleted.is_ok());
    assert_eq!(
        state.store.micro_network_has_active_leases(free).unwrap(),
        saved.is_ok()
    );
    let (changed, start) = tokio::join!(
        save(
            &state,
            &vm,
            json!([{"networkId":vm.micro_network_id,"internet":true}])
        ),
        claim_start(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string())
        )
    );
    assert!(start.is_ok());
    assert_eq!(
        state.store.active_leases().unwrap().len(),
        if changed.is_ok() { 1 } else { 2 }
    );
}

#[tokio::test]
async fn routes_and_both_forms_of_quick_tunnel_block_both_puts_before_reuse() {
    use serde_json::json;
    for (name, config) in [
        (
            "demo.example",
            json!({"routes":[{"host":"demo.example","upstreams":["172.30.0.2:8080"]}]}),
        ),
        (
            "Quick Tunnel",
            json!({"routes":[],"quickTunnel":{"upstreams":["172.30.0.2:8080"]}}),
        ),
        (
            "reader",
            json!({
                "routes": [],
                "quickTunnels": [{
                    "id": Uuid::new_v4(),
                    "name": "reader",
                    "target": {"type": "apps", "upstreams": ["172.30.0.2:8080"]}
                }]
            }),
        ),
    ] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let vm = record("routed", Uuid::new_v4());
        seed_vm(&state, &vm);
        let old = state.store.active_lease(vm.id).unwrap().unwrap();
        let target = network(&state, "10.72.0.0/24");
        let (client, _log) = helper_with_plan(
            root.path(),
            HelperPlan {
                config,
                ..Default::default()
            },
        );
        let state = state.with_test_network(client);
        for err in [
            update(&state, &vm, address(&vm, "172.30.0.68"))
                .await
                .unwrap_err(),
            save(&state, &vm, json!([{"networkId":target,"internet":false}]))
                .await
                .unwrap_err(),
        ] {
            assert_eq!(err.code(), "address_in_route");
            assert!(err.description().contains(name));
        }
        assert_lease(&state, vm.id, &old);
    }
}

#[tokio::test]
async fn a_failed_setup_tracks_both_puts_and_a_running_setup_blocks_name_and_network_changes() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("setup", Uuid::new_v4());
    seed_vm(&state, &vm);
    let id = Uuid::new_v4();
    let setup: crate::workspace_setup::SavedSetup = serde_json::from_value(json!({
        "request": {"id": id, "name": "original"},
        "progress": {
            "id": id, "vmId": vm.id, "name": vm.name,
            "cpu": vm.cpu, "ram": vm.ram, "diskGb": vm.disk_gb,
            "microNetworkId": vm.micro_network_id, "state": "failed", "phase": "start"
        },
        "reserved_network": Uuid::new_v4()
    }))
    .unwrap();
    state.store.save_workspace_setup(&setup).unwrap();
    let mut req = request(&vm, None);
    req.name = Some("changed".into());
    req.disk_gb = 8;
    req.cpu = 2;
    req.ram = 2048;
    let _ = update(&state, &vm, req).await.unwrap();
    let target = network(&state, "10.70.0.0/24");
    let list = json!([{"networkId":target,"internet":false},{"networkId":vm.micro_network_id,"internet":false}]);
    save(&state, &vm, list.clone()).await.unwrap();
    let mut saved = state.store.workspace_setup(id).unwrap().unwrap();
    assert_eq!(saved.request, setup.request);
    assert_eq!(saved.progress.name, "changed");
    assert_eq!(
        (
            saved.progress.cpu,
            saved.progress.ram,
            saved.progress.disk_gb
        ),
        (2, 2048, 8)
    );
    assert_eq!(saved.progress.micro_network_id, Some(target));
    saved.progress.state = firecrab_api_types::WorkspaceSetupState::Running;
    state.store.save_workspace_setup(&saved).unwrap();
    let unchanged = save(&state, &vm, list).await.unwrap();
    assert_eq!(
        unchanged.network_lock.unwrap().kind,
        firecrab_api_types::VmNetworkLockKind::Setup
    );
    let latest = state.store.load_all().unwrap().remove(&vm.id).unwrap();
    let mut req = request(&latest, None);
    req.name = Some("busy".into());
    assert_eq!(
        update(&state, &vm, req).await.unwrap_err().code(),
        "setup_running"
    );
    assert_eq!(
        save(&state, &vm, json!([{"networkId":target,"internet":false}]))
            .await
            .unwrap_err()
            .code(),
        "setup_running"
    );
}

fn seed_stack_vm(state: &AppState) -> VmRecord {
    use firecrab_stack::{Binding, ResourceKind};

    let vm = record("web", Uuid::new_v4());
    seed_vm(state, &vm);
    state.store.register_stack("demo").unwrap();
    state
        .store
        .bind_stack_resource(
            "demo",
            &Binding {
                kind: ResourceKind::Vm,
                key: "web".into(),
                resource_id: vm.id,
            },
        )
        .unwrap();
    vm
}

#[tokio::test]
async fn a_stack_binding_protects_only_its_own_vms_name() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = seed_stack_vm(&state);
    let other = record("other", Uuid::new_v4());
    seed_vm(&state, &other);
    for network in [None, Some(vm.micro_network_id)] {
        let mut req = request(&vm, network);
        req.name = Some("renamed".into());
        let response = update(&state, &vm, req).await.unwrap_err().into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"]["code"], "stack_managed");
        assert_eq!(json["error"]["fields"]["stack"], "demo");
        assert_eq!(state.store.load_all().unwrap()[&vm.id].name, vm.name);
        assert_eq!(state.vms.lock().unwrap()[&vm.id].name, vm.name);
    }

    let mut req = request(&other, None);
    req.name = Some("renamed".into());
    let renamed = update(&state, &other, req).await.unwrap().0;
    assert_eq!(renamed.name, "renamed");
    assert_eq!(state.store.load_all().unwrap()[&other.id].name, "renamed");
}

#[tokio::test]
async fn a_stack_vm_can_repeat_its_name_when_changing_cpu() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = seed_stack_vm(&state);
    let mut req = request(&vm, None);
    req.name = Some(vm.name.clone());
    req.cpu += 1;
    let updated = update(&state, &vm, req).await.unwrap().0;
    assert_eq!(updated.name, vm.name);
    assert_eq!(updated.cpu, vm.cpu + 1);
    assert_eq!(state.store.load_all().unwrap()[&vm.id].cpu, vm.cpu + 1);
}

#[tokio::test]
async fn a_stack_lock_names_the_stack_and_allows_an_unchanged_list() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = seed_stack_vm(&state);
    let internet = vm.egress_policy == EgressPolicy::Internet;
    let unchanged = save(
        &state,
        &vm,
        json!([{"networkId":vm.micro_network_id,"internet":internet}]),
    )
    .await
    .unwrap();
    let lock = unchanged.network_lock.unwrap();
    assert_eq!(lock.kind, firecrab_api_types::VmNetworkLockKind::Stack);
    assert_eq!(lock.name.as_deref(), Some("demo"));
    let err = save(
        &state,
        &vm,
        json!([{"networkId":Uuid::new_v4(),"internet":false}]),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "stack_managed");
    assert!(err.description().contains("demo"));
}

#[tokio::test]
async fn a_static_cards_group_is_protected_and_only_exact_peer_rules_warn_when_it_leaves() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("peer", Uuid::new_v4());
    seed_vm(&state, &vm);
    let second = network(&state, "10.71.0.0/24");
    let group = Uuid::new_v4();
    let rule = |cidr: &str| json!({"direction":"ingress","protocol":"tcp","portFrom":80,"portTo":80,"peerCidr":cidr});
    let saved: firecrab_api_types::SecurityGroupResponse = serde_json::from_value(json!({
        "id":group,"name":"reader","microNetworkId":second,
        "rules":[rule("10.71.0.0/24"),rule("10.71.0.22/32")]
    }))
    .unwrap();
    state.store.insert_security_group(&saved).unwrap();
    assert!(
        state
            .store
            .replace_security_group_rules(group, &saved.rules)
            .unwrap()
    );
    let first = json!({"networkId":vm.micro_network_id,"internet":true});
    let next =
        json!({"networkId":second,"internet":false,"securityGroupId":group,"ipv4":"10.71.0.22"});
    save(&state, &vm, json!([first, next])).await.unwrap();
    assert!(matches!(
        state.store.delete_security_group(group),
        Err(PersistenceError::SecurityGroupInUse)
    ));
    assert!(
        state
            .store
            .extra_group_members(group)
            .unwrap()
            .contains(&vm.id)
    );
    let response = save(
        &state,
        &vm,
        json!([first,{"networkId":second,"internet":false,"ipv4":"10.71.0.23"}]),
    )
    .await
    .unwrap();
    assert_eq!(response.networks.unwrap()[1].security_group_id, Some(group));
    assert_eq!(response.warnings.len(), 1);
    assert!(response.warnings[0].contains("reader rule 2"));
    save(&state, &vm, json!([first])).await.unwrap();
    assert!(state.store.delete_security_group(group).unwrap());
}

#[tokio::test]
async fn a_missing_static_lease_does_not_hide_other_cards_from_the_firewall() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("healthy", Uuid::new_v4());
    seed_vm(&state, &vm);
    let ids = [
        vm.micro_network_id,
        network(&state, "10.79.0.0/24"),
        network(&state, "10.80.0.0/24"),
    ];
    save(
        &state,
        &vm,
        json!(ids.map(|id| json!({"networkId":id,"internet":true}))),
    )
    .await
    .unwrap();
    let cards = state.store.cards(&vm).unwrap();
    vm.state = VmState::Running;
    state.store.update(&vm).unwrap();
    state.store.release_lease(cards[1].id).unwrap();
    let policies = active_vm_policy_specs(&state).await.unwrap();
    assert_eq!(policies.len(), 2);
    assert!(policies.iter().any(|p| p.vm_id == vm.id));
    assert!(policies.iter().any(|p| p.vm_id == cards[2].id));
    assert!(setup_vm_network(&state, &vm).await.is_err());
}

#[tokio::test]
async fn interrupted_replacement_and_a_downgraded_delete_cannot_strand_extra_leases() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("atomic", Uuid::new_v4());
    seed_vm(&state, &vm);
    let next = network(&state, "10.81.0.0/24");
    let cards = json!([{"networkId":next,"internet":false},{"networkId":vm.micro_network_id,"internet":false}]);
    let path = root.path().join("data/firecrab.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    let before = state.store.active_lease(vm.id).unwrap().unwrap();
    let revision = state.store.lease_revision().unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_extra AFTER INSERT ON vm_network_cards
         BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    )
    .unwrap();
    assert!(save(&state, &vm, cards.clone()).await.is_err());
    assert_lease(&state, vm.id, &before);
    assert_eq!(state.store.lease_revision().unwrap(), revision);
    assert_eq!(
        state.store.load_all().unwrap()[&vm.id].micro_network_id,
        vm.micro_network_id
    );
    assert_eq!(
        state.vms.lock().unwrap()[&vm.id].micro_network_id,
        vm.micro_network_id
    );
    assert!(!state.store.micro_network_has_active_leases(next).unwrap());
    conn.execute_batch("DROP TRIGGER fail_extra;").unwrap();
    save(&state, &vm, cards).await.unwrap();
    conn.execute("DELETE FROM vms WHERE id=?1", [vm.id.to_string()])
        .unwrap();
    drop(conn);
    drop(state);
    let reopened = crate::persistence::Store::open(&path).unwrap();
    assert!(reopened.active_leases().unwrap().is_empty());
    assert_eq!(reopened.card_ids(vm.id).unwrap(), [vm.id]);
}

#[tokio::test]
async fn a_failed_second_tap_undoes_every_card_but_keeps_the_reserved_addresses() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("partial", Uuid::new_v4());
    seed_vm(&state, &vm);
    let second = network(&state, "10.83.0.0/24");
    let saved = save(
        &state,
        &vm,
        json!([
            {"networkId": vm.micro_network_id, "internet": true},
            {"networkId": second, "internet": false}
        ]),
    )
    .await
    .unwrap();
    let ids = state.store.card_ids(vm.id).unwrap();
    let (client, log) = helper_with_plan(
        root.path(),
        HelperPlan {
            failed_tap: Some(ids[1]),
            ..Default::default()
        },
    );
    let state = state.with_test_network(client);
    assert!(setup_vm_network(&state, &vm).await.is_err());
    let lease = state.store.active_lease(vm.id).unwrap();
    assert_eq!(
        networks::response(&state, &vm, lease.as_ref()),
        saved.networks
    );
    let messages = log.lock().unwrap();
    assert!(
        messages
            .iter()
            .any(|r| matches!(r,NetworkRequest::ApplyVmPolicy{vm_id,..} if *vm_id==vm.id))
    );
    for id in ids {
        assert!(
            messages
                .iter()
                .any(|r| matches!(r,NetworkRequest::DeleteTap{vm_id} if *vm_id==id))
        );
        assert!(
            messages
                .iter()
                .any(|r| matches!(r,NetworkRequest::RemoveVmPolicy{vm_id} if *vm_id==id))
        );
    }
}

#[tokio::test]
async fn recovery_reattaches_every_tap_of_two_and_four_card_guests_in_one_firewall_snapshot() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let extras = [
        network(&state, "10.84.0.0/24"),
        network(&state, "10.85.0.0/24"),
        network(&state, "10.86.0.0/24"),
    ];
    let mut expected = HashSet::new();
    for (name, count) in [("pair", 1), ("four", 3)] {
        let mut vm = record(name, Uuid::new_v4());
        seed_vm(&state, &vm);
        let mut body = vec![json!({"networkId":vm.micro_network_id,"internet":true})];
        body.extend(
            extras[..count]
                .iter()
                .map(|id| json!({"networkId":id,"internet":false})),
        );
        save(&state, &vm, json!(body)).await.unwrap();
        expected.extend(
            state
                .store
                .cards(&vm)
                .unwrap()
                .into_iter()
                .map(|card| (card.id, card.network_id)),
        );
        vm.state = VmState::Running;
        state.store.update(&vm).unwrap();
    }
    *state.vms.lock().unwrap() = state.store.load_all().unwrap();
    let (client, log) = helper(root.path(), false);
    let state = state.with_test_network(client);
    crate::reconcile::retry_networks(&state).await.unwrap();
    let messages = log.lock().unwrap();
    let taps = messages
        .iter()
        .filter_map(|request| match request {
            NetworkRequest::CreateTap {
                vm_id,
                micro_network_id,
            } => Some((*vm_id, *micro_network_id)),
            _ => None,
        })
        .collect::<HashSet<_>>();
    assert_eq!(expected.len(), 6);
    assert_eq!(taps, expected);
    assert!(messages.iter().any(
        |r| matches!(r,NetworkRequest::EnsureFirewall{vm_policies,..} if vm_policies.len()==6)
    ));
}

#[tokio::test]
async fn reopening_after_a_legacy_move_releases_only_the_duplicate_card() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut moved = record("moved", Uuid::new_v4());
    let healthy = record("healthy", Uuid::new_v4());
    let second = network(&state, "10.87.0.0/24");
    for vm in [&moved, &healthy] {
        seed_vm(&state, vm);
        save(
            &state,
            vm,
            json!([
                {"networkId": vm.micro_network_id, "internet": true},
                {"networkId": second, "internet": false}
            ]),
        )
        .await
        .unwrap();
    }
    let extra = state.store.card_ids(moved.id).unwrap()[1];
    let kept = state.store.card_ids(healthy.id).unwrap();
    let original = state.store.active_lease(kept[1]).unwrap().unwrap();

    // 0.5.2 could move the primary without knowing about the other leases.
    moved.micro_network_id = second;
    let subnet = SubnetSpec::parse(second, "10.87.0.0/24").unwrap();
    let primary = state
        .store
        .rotate_lease(moved.id, subnet, &HashSet::new())
        .unwrap();
    state.store.update(&moved).unwrap();
    drop(state);

    let state = test_state(root.path()).await;
    assert_eq!(state.store.card_ids(moved.id).unwrap(), [moved.id]);
    assert!(state.store.active_lease(extra).unwrap().is_none());
    assert_lease(&state, moved.id, &primary);
    assert_eq!(state.store.card_ids(healthy.id).unwrap(), kept);
    assert_lease(&state, kept[1], &original);
    assert!(
        cards::start_plan(&state, &moved, Uuid::new_v4())
            .unwrap()
            .is_empty()
    );
    let interfaces = setup_vm_network(&state, &moved).await.unwrap();
    assert_eq!(interfaces.len(), 1);
    assert_eq!(interfaces[0].ipv4, primary.ipv4);
}

#[tokio::test]
async fn reopening_after_a_legacy_move_keeps_the_primary_and_the_order_of_later_cards() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let mut vm = record("ordered", Uuid::new_v4());
    seed_vm(&state, &vm);
    let duplicate = network(&state, "10.88.0.0/24");
    let last = network(&state, "10.89.0.0/24");
    save(
        &state,
        &vm,
        json!([
            {"networkId": duplicate, "internet": false},
            {"networkId": vm.micro_network_id, "internet": true},
            {"networkId": last, "internet": false}
        ]),
    )
    .await
    .unwrap();
    let original = state.store.cards(&vm).unwrap();
    assert_eq!(original[1].id, vm.id);
    vm.micro_network_id = duplicate;
    let subnet = SubnetSpec::parse(duplicate, "10.88.0.0/24").unwrap();
    state
        .store
        .rotate_lease(vm.id, subnet, &HashSet::new())
        .unwrap();
    state.store.update(&vm).unwrap();
    drop(state);
    let reopened = crate::persistence::Store::open(&root.path().join("data/firecrab.db")).unwrap();
    let cards = reopened.cards(&vm).unwrap();
    assert_eq!(
        cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        [vm.id, original[2].id]
    );
    assert!(reopened.active_lease(original[0].id).unwrap().is_none());
}

async fn assert_automatic_move(state: &AppState, vm: &VmRecord, expected: Lease) {
    let target = network(state, "10.90.0.0/24");
    let changed = save(
        state,
        vm,
        serde_json::json!([{"networkId": target, "internet": false}]),
    )
    .await
    .unwrap();
    let card = &changed.networks.unwrap()[0];
    assert_eq!(card.network_id, target);
    assert_eq!(card.ipv4, "10.90.0.2");
    assert_eq!(card.mac, expected.mac.to_string());
    assert_eq!(
        state.store.active_lease(vm.id).unwrap().unwrap().mac,
        expected.mac
    );
}

#[tokio::test]
async fn replacing_the_only_network_without_an_address_keeps_the_mac() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("single", Uuid::new_v4());
    seed_vm(&state, &vm);
    let first = state.store.active_lease(vm.id).unwrap().unwrap();
    assert_automatic_move(&state, &vm, first).await;
}

#[tokio::test]
async fn a_taken_mac_still_uses_the_next_salt_after_moving() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("single", Uuid::new_v4());
    seed_vm(&state, &vm);
    let first = state.store.active_lease(vm.id).unwrap().unwrap();
    // Give the first MAC to a peer, then let IPAM pick the next salt.
    let peer = record("peer", Uuid::new_v4());
    state.store.insert(&peer).unwrap();
    let conn = rusqlite::Connection::open(root.path().join("data/firecrab.db")).unwrap();
    conn.execute(
        "UPDATE network_leases SET vm_id=?1 WHERE vm_id=?2",
        [peer.id.to_string(), vm.id.to_string()],
    )
    .unwrap();
    let subnet = SubnetSpec::legacy_default_subnet(vm.micro_network_id);
    let salted = state.store.allocate_lease(vm.id, subnet).unwrap();
    assert_ne!(salted.mac, first.mac);
    assert_automatic_move(&state, &vm, salted).await;
}

#[tokio::test]
async fn pipe_unavailable_blocks_an_edit_but_does_not_block_conflict_recovery() {
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("unavailable", Uuid::new_v4());
    seed_vm(&state, &vm);
    let old = state.store.active_lease(vm.id).unwrap().unwrap();
    let (client, log) = helper_with_plan(
        root.path(),
        HelperPlan {
            conflict: Some(old.ipv4),
            fail_pipe: true,
            ..Default::default()
        },
    );
    let state = state.with_test_network(client);
    let err = update(&state, &vm, address(&vm, "172.30.0.55"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "pipe_unavailable");
    assert_lease(&state, vm.id, &old);
    let interfaces = setup_vm_network(&state, &vm).await.unwrap();
    assert_ne!(interfaces[0].ipv4, old.ipv4);
    let requests = log.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| matches!(r, NetworkRequest::Pipe { .. }))
            .count(),
        2
    );
    assert!(requests.iter().any(
        |r| matches!(r, NetworkRequest::SyncDhcpLeases { leases, .. }
        if leases.iter().any(|entry| entry.ipv4 == interfaces[0].ipv4))
    ));
}

#[tokio::test]
async fn a_busy_pipe_lock_bounds_the_wait_and_skips_inspect_during_conflict_recovery() {
    use std::time::Duration;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("busy", Uuid::new_v4());
    seed_vm(&state, &vm);
    let old = state.store.active_lease(vm.id).unwrap().unwrap();
    let (client, log) = helper_with_plan(
        root.path(),
        HelperPlan {
            conflict: Some(old.ipv4),
            ..Default::default()
        },
    );
    let state = state.with_test_network(client);
    let _guard = crate::handlers::pipe::MUTATIONS.lock().await;
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let interfaces = tokio::time::timeout(Duration::from_secs(6), setup_vm_network(&state, &vm))
        .await
        .expect("start waited for a busy tunnel")
        .unwrap();
    assert!(start.elapsed() >= Duration::from_secs(5));
    assert_ne!(interfaces[0].ipv4, old.ipv4);
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|r| matches!(r, NetworkRequest::Pipe { .. }))
    );
}

fn dual_stack(state: &AppState, mode: &str) -> Uuid {
    let id = Uuid::new_v4();
    let value = serde_json::from_value(serde_json::json!({
        "id": id, "name": "dual", "subnetCidr": "10.91.0.0/24", "gateway": "10.91.0.1",
        "internetEnabled": false, "ipv6Cidr": "fd66:24::/64", "ipv6AddressMode": mode
    }))
    .unwrap();
    state.store.insert_micro_network(&value).unwrap();
    id
}

#[tokio::test]
async fn a_route_to_the_leased_ipv6_address_stops_a_move() {
    use serde_json::json;
    for mode in ["dhcpv6", "slaac"] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let mut vm = record("v6-route", Uuid::new_v4());
        vm.micro_network_id = dual_stack(&state, mode);
        seed_vm(&state, &vm);
        let old = state.store.active_lease(vm.id).unwrap().unwrap();
        let upstream = format!("[{}]:80", old.ipv6.unwrap());
        let (client, _) = helper_with_plan(
            root.path(),
            HelperPlan {
                config: json!({"routes": [{"host": "v6.example", "upstreams": [upstream]}]}),
                ..Default::default()
            },
        );
        let state = state.with_test_network(client);
        let target = network(&state, "10.92.0.0/24");
        let error = save(
            &state,
            &vm,
            json!([{"networkId": target, "internet": false}]),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "address_in_route");
        assert!(error.description().contains(&upstream));
        assert_lease(&state, vm.id, &old);
    }
}

#[tokio::test]
async fn a_route_to_either_address_stops_conflict_recovery_without_rotating() {
    for upstream in ["[::ffff:10.91.0.2]:80", "[fd66:24::2]:80"] {
        let root = short_tempdir();
        let state = test_state(root.path()).await;
        let mut vm = record("in-use", Uuid::new_v4());
        vm.micro_network_id = dual_stack(&state, "dhcpv6");
        seed_vm(&state, &vm);
        let old = state.store.active_lease(vm.id).unwrap().unwrap();
        let (client, _) = helper_with_plan(
            root.path(),
            HelperPlan {
                conflict: Some(old.ipv4),
                config: serde_json::json!({"routes": [{"host": "used.example", "upstreams": [upstream]}]}),
                ..Default::default()
            },
        );
        let state = state.with_test_network(client);
        let error = setup_vm_network(&state, &vm)
            .await
            .expect_err("a route still uses this card");
        assert!(error.contains("address_in_route") && error.contains("used.example"));
        assert_lease(&state, vm.id, &old);
    }
}

#[tokio::test]
async fn only_exact_ipv6_peer_rules_warn_when_a_secondary_card_is_removed() {
    use serde_json::json;
    let root = short_tempdir();
    let state = test_state(root.path()).await;
    let vm = record("v6-peer", Uuid::new_v4());
    seed_vm(&state, &vm);
    let second = dual_stack(&state, "dhcpv6");
    let first = json!({"networkId": vm.micro_network_id, "internet": true});
    let saved = save(
        &state,
        &vm,
        json!([first, {"networkId": second, "internet": false}]),
    )
    .await
    .unwrap();
    assert_eq!(
        saved.networks.unwrap()[1].ipv6.as_deref(),
        Some("fd66:24::2")
    );
    let rule = |cidr: &str| {
        json!({
            "direction": "ingress", "protocol": "tcp", "portFrom": 80, "portTo": 80, "peerCidr": cidr
        })
    };
    let group: firecrab_api_types::SecurityGroupResponse = serde_json::from_value(json!({
        "id": Uuid::new_v4(), "name": "v6-reader", "microNetworkId": second,
        "rules": [rule("fd66:24::/64"), rule("fd66:24::2/128")]
    }))
    .unwrap();
    state.store.insert_security_group(&group).unwrap();
    state
        .store
        .replace_security_group_rules(group.id, &group.rules)
        .unwrap();
    let response = save(&state, &vm, json!([first])).await.unwrap();
    assert_eq!(response.warnings.len(), 1);
    assert!(response.warnings[0].contains("v6-reader rule 2"));
    assert!(response.warnings[0].contains("fd66:24::2/128"));
}
