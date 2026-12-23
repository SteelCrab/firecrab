use super::*;
use crate::service_runtime::tests::{bootable_service, deployment, state};

#[test]
fn retries_start_after_failure_and_preserve_the_exact_side_effect_intent() {
    let mut record = deployment(Uuid::new_v4());
    let id = Uuid::new_v4();
    record.recovery = Some(Box::new(ServiceRecovery {
        replicas: BTreeMap::from([(
            id,
            firecrab_api_types::ReplicaHealth {
                attempts: 3,
                ..Default::default()
            },
        )]),
        repair: Some(ReplicaRepair {
            id: Uuid::new_v4(),
            vm_id: id,
            replacement_id: Some(Uuid::new_v4()),
            stage: ReplicaRepairStage::Replace,
            transition: None,
        }),
    }));
    let intent = record.recovery.as_ref().unwrap().repair.clone();
    failed(&mut record, 1_000);
    assert_eq!(record.phase, ServicePhase::Degraded);
    assert_eq!(
        record.recovery.as_ref().unwrap().replicas[&id].retry_at,
        1_020
    );
    assert_eq!(record.recovery.as_ref().unwrap().repair, intent);
    assert!(record.error.as_deref().unwrap().contains("five attempts"));
}

#[tokio::test]
async fn queued_worker_cannot_overwrite_stop_or_a_new_release() {
    let root = tempfile::tempdir().unwrap();
    let state = state(root.path()).await;
    let mut old = deployment(Uuid::new_v4());
    old.recovery = Some(Box::new(ServiceRecovery {
        replicas: Default::default(),
        repair: Some(ReplicaRepair {
            id: Uuid::new_v4(),
            vm_id: Uuid::new_v4(),
            replacement_id: None,
            stage: ReplicaRepairStage::Withdraw,
            transition: None,
        }),
    }));
    let permit = state
        .service_deploy_permits
        .clone()
        .acquire_owned()
        .await
        .unwrap();
    resume(state.clone(), old.clone());
    let mut stopped = old.clone();
    stopped.phase = ServicePhase::Stopped;
    state.store.save_service_deployment(&stopped).unwrap();
    drop(permit);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        state
            .store
            .service_deployment(old.service_id)
            .unwrap()
            .unwrap(),
        stopped
    );
    let mut newer = old.clone();
    newer.id = Uuid::new_v4();
    state.store.save_service_deployment(&newer).unwrap();
    resume(state.clone(), old);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        state
            .store
            .service_deployment(newer.service_id)
            .unwrap()
            .unwrap(),
        newer
    );
}

/// A service whose only replica is in `vm_state` and under repair, on the last
/// attempt that is left.
async fn under_repair(
    root: &std::path::Path,
    vm_state: VmState,
    stage: ReplicaRepairStage,
) -> (AppState, MicroServiceDeployment) {
    let (state, id, spec, alias) = bootable_service(root).await;
    let mut vm = vms::test_support::record("replica", Uuid::new_v4());
    vm.state = vm_state;
    vm.template_version = state
        .templates
        .resolve_alias(&alias)
        .unwrap()
        .version
        .clone();
    vm.template = alias;
    vms::test_support::seed_vm(&state, &vm);
    let mut record = deployment(id);
    record.spec = spec;
    record.request.micro_network_id = Some(vm.micro_network_id);
    record.digest = Some(vm.template_version.clone());
    record.instances.push(ServiceInstance {
        vm_id: vm.id,
        ipv4: "127.0.0.1".into(),
        host_port: 0,
        state: vm_state,
        healthy: false,
    });
    record.recovery = Some(Box::new(ServiceRecovery {
        replicas: BTreeMap::from([(
            vm.id,
            firecrab_api_types::ReplicaHealth {
                failures: 3,
                attempts: 5,
                ..Default::default()
            },
        )]),
        repair: Some(ReplicaRepair {
            id: Uuid::new_v4(),
            vm_id: vm.id,
            replacement_id: None,
            stage,
            transition: None,
        }),
    }));
    state.store.save_service_deployment(&record).unwrap();
    (state, record)
}

async fn saved_when(
    state: &AppState,
    id: Uuid,
    ready: impl Fn(&MicroServiceDeployment) -> bool,
) -> MicroServiceDeployment {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let saved = state.store.service_deployment(id).unwrap().unwrap();
        if ready(&saved) {
            return saved;
        }
        assert!(std::time::Instant::now() < deadline, "{saved:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The next boot can go on where `before` was, with the same VM and disk.
fn assert_left_for_the_next_boot(
    state: &AppState,
    before: &MicroServiceDeployment,
    mut after: MicroServiceDeployment,
) {
    let old = before.instances[0].vm_id;
    let repair =
        |record: &MicroServiceDeployment| record.recovery.as_ref().unwrap().repair.clone().unwrap();
    assert_eq!(repair(&after), repair(before));
    assert_eq!(after.instances.len(), 1);
    assert_eq!(after.instances[0].vm_id, old);
    let vms: Vec<Uuid> = state.store.load_all().unwrap().into_keys().collect();
    assert_eq!(vms, [old]);
    assert_eq!(after.recovery.as_ref().unwrap().replicas[&old].attempts, 4);
    assert!(super::super::admit(&mut after, i64::MAX / 2));
}

#[tokio::test]
async fn a_replica_that_a_host_stop_ended_is_started_again_not_replaced() {
    for stage in [ReplicaRepairStage::Start, ReplicaRepairStage::Replace] {
        let root = crate::firecracker::test_support::short_tempdir();
        let (state, record) = under_repair(root.path(), VmState::Stopped, stage).await;
        state.begin_host_stop();

        resume(state.clone(), record.clone());

        let after = saved_when(&state, record.service_id, |saved| {
            saved.phase == ServicePhase::Degraded
        })
        .await;
        assert_left_for_the_next_boot(&state, &record, after);
    }
}

/// The health check can outlast the time in which a host stop refuses starts.
#[tokio::test]
async fn a_start_that_a_host_stop_cut_off_does_not_replace_the_replica() {
    let root = crate::firecracker::test_support::short_tempdir();
    let (state, record) =
        under_repair(root.path(), VmState::Running, ReplicaRepairStage::Start).await;
    resume(state.clone(), record.clone());
    saved_when(&state, record.service_id, |saved| {
        saved
            .log
            .iter()
            .any(|line| line == "Starting Deploy replica 1")
    })
    .await;

    let long_ago = std::time::Instant::now()
        .checked_sub(Duration::from_secs(121))
        .unwrap();
    *state.host_stop_began.lock().unwrap() = Some(long_ago);

    let after = saved_when(&state, record.service_id, |saved| {
        saved.phase == ServicePhase::Degraded
    })
    .await;
    assert_left_for_the_next_boot(&state, &record, after);
}
