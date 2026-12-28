use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Ordered replacement of a sandbox's network cards.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UpdateVmNetworksRequest {
    pub networks: Vec<VmNetworkUpdate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VmNetworkUpdate {
    pub network_id: Uuid,
    #[serde(
        default,
        deserialize_with = "super::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ipv4: Option<String>,
    pub internet: bool,
    /// Omission keeps the selection on the same network. Null removes it.
    #[serde(
        default,
        deserialize_with = "super::deserialize_security_group_update",
        skip_serializing_if = "Option::is_none"
    )]
    pub security_group_id: Option<Option<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VmNetworkResponse {
    pub network_id: Uuid,
    pub ipv4: String,
    pub ipv6: Option<String>,
    pub mac: String,
    pub internet: bool,
    pub security_group_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VmNetworkLock {
    pub kind: VmNetworkLockKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum VmNetworkLockKind {
    Firecrab,
    Stack,
    Setup,
    #[serde(other)]
    Unknown,
}
