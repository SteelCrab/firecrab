//! Only the data for the resource table. No sandbox environment or credentials.

use crate::{HostStatusResponse, VmState, VmUsageSample};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct UsageResponse {
    pub host: HostStatusResponse,
    pub vms: Vec<VmStats>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VmStats {
    pub id: String,
    pub name: String,
    pub state: VmState,
    pub cpu: u8,
    pub ram: u32,
    pub disk_gb: u16,
    pub cpu_usage_percent: Option<f32>,
    pub memory_used_mib: Option<u64>,
    pub memory_cached_mib: Option<u64>,
    pub memory_total_mib: Option<u64>,
    pub disk_used_mib: Option<u64>,
    pub disk_total_mib: Option<u64>,
    pub disk_held_mib: Option<u64>,
    #[serde(default)]
    pub usage_history: Vec<VmUsageSample>,
}

impl VmStats {
    /// A guest reports its filesystem. Otherwise only the host allocation is known.
    pub fn disk(&self) -> (Option<u64>, u64) {
        let capacity = u64::from(self.disk_gb) * 1024;
        if let Some(used) = self.disk_used_mib {
            return (Some(used), self.disk_total_mib.unwrap_or(capacity));
        }
        (self.disk_held_mib, capacity)
    }
}
