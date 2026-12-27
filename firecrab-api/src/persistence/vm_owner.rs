//! Decides whether a VM belongs to a user or to a firecrab feature.

use firecrab_api_types::VmOwner;
use uuid::Uuid;

use super::{PersistenceError, Store};
use crate::model::{VmPurpose, VmRecord};

impl Store {
    /// Whether `vm` is a user's own machine, including one a stack made.
    pub(crate) fn is_user_vm(&self, vm: &VmRecord) -> Result<bool, PersistenceError> {
        Ok(self.vm_owner(vm)?.is_none())
    }

    /// The firecrab feature that runs `vm`, or `None` for a user's own VM.
    ///
    /// An unreadable owner is an error: neither answer is safe to assume.
    ///
    /// Each check takes the store lock itself, so none is held across them.
    pub(crate) fn vm_owner(&self, vm: &VmRecord) -> Result<Option<VmOwner>, PersistenceError> {
        match vm.purpose {
            VmPurpose::Instance => {}
            VmPurpose::Builder => return Ok(Some(VmOwner::Builder)),
            VmPurpose::Pool => return Ok(Some(VmOwner::Pool)),
            VmPurpose::Queue => return Ok(Some(VmOwner::Queue)),
        }
        if self.has_cluster_worker_receipt(vm.id)? {
            return Ok(Some(VmOwner::Cluster));
        }
        if self.sandbox_environment_owns_vm(vm.id)? {
            return Ok(Some(VmOwner::AiEnvironment));
        }
        if self.database_vm_service(vm.id)?.is_some() {
            return Ok(Some(VmOwner::MicroService));
        }
        let broker = self
            .managed_database_rabbitmq()?
            .is_some_and(|cluster| cluster.brokers.iter().any(|broker| broker.id == vm.id));
        Ok(broker.then_some(VmOwner::MessageBroker))
    }

    fn has_cluster_worker_receipt(&self, id: Uuid) -> Result<bool, PersistenceError> {
        Ok(self.lock().query_row(
            "SELECT EXISTS(SELECT 1 FROM cluster_worker_receipts WHERE id=?1)",
            [id.to_string()],
            |row| row.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use firecrab_api_types::{
        DeployMicroServiceRequest, MicroServiceDeployment, MicroServiceResponse, MicroServiceSpec,
        SandboxEnvironmentSpec, ServiceInstance, ServicePhase, VmOwner, VmState, WorkerIntent,
    };
    use firecrab_stack::{Binding, ResourceKind};
    use serde_json::json;
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::super::Store;
    use crate::handlers::vms::test_support::record;
    use crate::model::VmPurpose;
    use crate::pipe_databases::managed_rabbitmq::{Broker, Cluster};

    fn open() -> (TempDir, Store) {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(&directory.path().join("firecrab.db")).unwrap();
        (directory, store)
    }

    #[test]
    fn a_plain_instance_is_a_user_vm() {
        let (_directory, store) = open();
        let vm = record("plain", Uuid::new_v4());
        store.insert(&vm).unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), None);
    }

    #[test]
    fn a_stack_vm_is_a_user_vm() {
        let (_directory, store) = open();
        let vm = record("stacked", Uuid::new_v4());
        store.insert(&vm).unwrap();
        store.register_stack("demo").unwrap();
        store
            .bind_stack_resource(
                "demo",
                &Binding {
                    kind: ResourceKind::Vm,
                    key: "worker".to_owned(),
                    resource_id: vm.id,
                },
            )
            .unwrap();
        assert!(store.stack_binds_vm(vm.id).unwrap());
        assert_eq!(store.vm_owner(&vm).unwrap(), None);
    }

    #[test]
    fn builder_pool_and_queue_vms_are_not() {
        let (_directory, store) = open();
        for (purpose, owner) in [
            (VmPurpose::Builder, VmOwner::Builder),
            (VmPurpose::Pool, VmOwner::Pool),
            (VmPurpose::Queue, VmOwner::Queue),
        ] {
            let mut vm = record(purpose.id(), Uuid::new_v4());
            vm.purpose = purpose;
            store.insert(&vm).unwrap();
            assert_eq!(store.vm_owner(&vm).unwrap(), Some(owner));
        }
    }

    #[test]
    fn a_cluster_placement_is_not() {
        let (_directory, store) = open();
        let vm = record("placed", Uuid::new_v4());
        let host = Uuid::new_v4();
        let target = json!({
            "network": {"hostId": host, "resourceId": Uuid::new_v4().to_string()},
            "storage": {"hostId": host, "resourceId": "default"},
        });
        let intent: WorkerIntent = serde_json::from_value(json!({
            "generation": 0,
            "action": "create",
            "spec": {
                "name": "placed",
                "image": {
                    "alias": "fixture",
                    "version": "v1",
                    "kernelSha256": "a".repeat(64),
                    "rootfsSha256": "b".repeat(64),
                    "bootArgsSha256": "c".repeat(64),
                },
                "cpu": 1, "ram": 128, "diskGb": 2,
                "targets": [target],
            },
            "target": target,
        }))
        .unwrap();
        // A worker accepts the placement first and creates the VM after it.
        store
            .cluster_worker_admit(vm.id, Uuid::new_v4(), intent)
            .unwrap();
        store.insert(&vm).unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), Some(VmOwner::Cluster));
    }

    #[test]
    fn an_ai_environment_vm_is_not() {
        let (_directory, store) = open();
        let spec: SandboxEnvironmentSpec = serde_json::from_value(json!({
            "version": 1,
            "subnetCidr": "172.30.250.0/24",
            "roles": [{
                "name": "debug",
                "template": {
                    "name": "fixture",
                    "version": "v1",
                    "kernelSha256": "a".repeat(64),
                    "rootfsSha256": "b".repeat(64),
                    "initrdSha256": null,
                    "bootArgsSha256": "c".repeat(64),
                },
                "cpu": 1, "memoryMib": 256, "diskGb": 1,
                "executionMode": {
                    "kind": "agent_sandbox",
                    "runtime": "docker",
                    "image": format!("example.invalid/fixture@sha256:{}", "a".repeat(64)),
                },
            }],
        }))
        .unwrap();
        let environment = crate::ai_sandbox::environment::reservation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            Default::default(),
            spec,
        )
        .unwrap();
        store.reserve_sandbox_environment(&environment).unwrap();
        let vm = record("environment", environment.roles[0].vm_id);
        store.insert(&vm).unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), Some(VmOwner::AiEnvironment));
    }

    #[test]
    fn a_micro_service_replica_is_not() {
        let (_directory, store) = open();
        let vm = record("replica", Uuid::new_v4());
        store.insert(&vm).unwrap();
        store
            .link_database_service_vm(vm.id, Uuid::new_v4())
            .unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), Some(VmOwner::MicroService));

        // A rolling update records its replicas only in the deployment.
        let vm = record("rolling-replica", Uuid::new_v4());
        store.insert(&vm).unwrap();
        let spec: MicroServiceSpec = serde_json::from_value(
            json!({"name":"web","image":"nginx:latest","port":80,"cpu":1,"ram":256}),
        )
        .unwrap();
        let service = MicroServiceResponse {
            id: Uuid::new_v4(),
            spec: spec.clone(),
        };
        store.insert_micro_service(&service).unwrap();
        store
            .save_service_deployment(&MicroServiceDeployment {
                recovery: None,
                started_at: 0,
                finished_at: None,
                update: None,
                id: Uuid::new_v4(),
                service_id: service.id,
                phase: ServicePhase::Starting,
                spec,
                request: DeployMicroServiceRequest {
                    micro_network_id: None,
                    host_port: 30000,
                },
                digest: None,
                instances: vec![ServiceInstance {
                    vm_id: vm.id,
                    ipv4: String::new(),
                    host_port: 30000,
                    state: VmState::Created,
                    healthy: false,
                }],
                log: Vec::new(),
                error: None,
                domain_route_owned: false,
                internal_route_owned: false,
            })
            .unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), Some(VmOwner::MicroService));
    }

    #[test]
    fn a_managed_rabbitmq_broker_is_not() {
        let (_directory, store) = open();
        let vm = record("broker", Uuid::new_v4());
        let other = record("other", Uuid::new_v4());
        store.insert(&vm).unwrap();
        store.insert(&other).unwrap();
        store
            .save_managed_database_rabbitmq(&Cluster {
                id: Uuid::new_v4(),
                enabled: false,
                image: "rabbitmq".to_owned(),
                development: true,
                phase: "ready".to_owned(),
                error: None,
                brokers: vec![Broker {
                    id: vm.id,
                    ipv4: "172.30.0.2".to_owned(),
                    env: Default::default(),
                    files: Default::default(),
                }],
                config: None,
            })
            .unwrap();
        assert_eq!(store.vm_owner(&vm).unwrap(), Some(VmOwner::MessageBroker));
        assert_eq!(store.vm_owner(&other).unwrap(), None);
    }
}
