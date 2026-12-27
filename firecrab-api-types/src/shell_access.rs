//! Which VMs a person may open a shell in, for `GET /api/shell-access`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::VmState;

/// Every VM, including those a firecrab feature owns, so a client can say why
/// a named VM cannot be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellAccessResponse {
    /// Sorted by name, then id.
    pub vms: Vec<ShellAccessVm>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellAccessVm {
    pub id: Uuid,
    pub name: String,
    pub state: VmState,
    /// `None` when the VM is a person's own and a shell may open in it.
    #[serde(default)]
    pub owner: Option<VmOwner>,
}

/// The firecrab feature that runs a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VmOwner {
    Builder,
    Pool,
    Queue,
    Cluster,
    AiEnvironment,
    MicroService,
    MessageBroker,
    /// An owner this client does not know yet.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owner_from_a_newer_api_decodes_as_unknown() {
        assert_eq!(
            serde_json::from_str::<VmOwner>("\"later\"").unwrap(),
            VmOwner::Unknown
        );
    }
}
