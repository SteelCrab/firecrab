use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelRefusal {
    pub version: String,
    pub reason: String,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KernelSandbox {
    pub id: Uuid,
    pub name: String,
    pub next: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelSettings {
    pub auto_update: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateKernelSettingsRequest {
    pub auto_update: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateVmKernelRequest {
    /// An explicit null clears a choice. A missing field is a malformed request.
    #[serde(deserialize_with = "Option::deserialize")]
    pub version: Option<String>,
}

#[test]
fn kernel_settings_accept_additional_fields_from_newer_services() {
    let json = r#"{"autoUpdate":false,"channel":"stable"}"#;
    let settings: KernelSettings = serde_json::from_str(json).unwrap();
    assert!(!settings.auto_update);
    assert!(serde_json::from_str::<UpdateKernelSettingsRequest>(json).is_err());
}

#[test]
fn clearing_a_kernel_choice_requires_an_explicit_null() {
    assert!(serde_json::from_str::<UpdateVmKernelRequest>("{}").is_err());
    assert_eq!(
        serde_json::from_str::<UpdateVmKernelRequest>(r#"{"version":null}"#)
            .unwrap()
            .version,
        None
    );
}
