use serde_json::json;

use crate::commands::Line;

use super::answers::pretty;

pub(super) fn answer(line: &Line, json: bool) -> String {
    let path = line.path.as_str();
    if json {
        let value = match path {
            "status" => {
                json!({"apiService":"active","netHelperService":"active","host":{"uptimeSeconds":3600}})
            }
            "info" => {
                json!({"version":"0.4.3","prefix":"/usr/local","datadir":"/var/lib/firecrab","confdir":"/etc/firecrab","unitdir":"/etc/systemd/system","apiBase":"http://127.0.0.1:5523"})
            }
            "doctor" => {
                json!({"results":[{"title":"kvm","status":"pass","detail":null,"fix":null}]})
            }
            "service settings" => {
                json!({"sleepy":true,"idle_minutes":10,"cpu":8,"memory_mib":16384})
            }
            "service doctor" => {
                json!({"ready":true,"checks":[{"id":"host_architecture","status":"pass","detail":"arm64"}]})
            }
            "service debug" => {
                json!({"os":"macos","api":{"state":"ready"},"service":{"state":"running"}})
            }
            "service resorce" => {
                json!({"os":"macos","current":{"cpu":8,"memoryMib":16384,"diskGib":64,"networkMode":"nat"},"pendingRestart":false})
            }
            "update" => {
                return json!({"current":"0.4.3","latest":"0.4.3","updateAvailable":false})
                    .to_string();
            }
            _ => return String::new(),
        };
        return pretty(value);
    }
    match path {
        "status" => "firecrab-api.service:        active\nfirecrab-helper.service: active\nhost:\n  load average (1m): 0.42\n  memory: 9100 / 15890 MiB available\n  disk:   300 / 450 GiB available\n  uptime: 3600s",
        "info" => "firecrab 0.4.3\n  prefix:  /usr/local\n  datadir: /var/lib/firecrab\n  confdir: /etc/firecrab\n  unitdir: /etc/systemd/system\n  api:     http://127.0.0.1:5523",
        "doctor" => "doctor: all checks passed (1 ok)",
        "update" => "firecrab 0.4.3\n  latest: 0.4.3\n  up to date",
        "service resorce" => "microManager resources\n  CPU: 8 / 10 vCPU\n  RAM: 16384 / 24576 MiB\n  disk: 64 GiB\n  physical disk available: 300 GiB\n  network: Nat\n  pending restart: false",
        "service status" => "microManager: running",
        "service settings" => "Saved settings.json. Run firecrab service start to apply resource/port changes and activate the controller.",
        "service debug" => "microManager debug (macos)\n[PASS] capability: arm64\n[PASS] service: running\n[PASS] guest: running\n[PASS] api: ready",
        "service doctor" => "[PASS] host_architecture: arm64\n[PASS] virtualization_framework: available\n[PASS] nested_virtualization: available",
        "service validate" => "[PASS] managed_home: ready\n[PASS] kernel: ready\n[PASS] initrd: ready\n[PASS] data_disk: ready",
        "service install" | "service reinstall" | "service repair" => "[PASS] guest: Debian provisioning\n[PASS] guest boot report and local API: ready\n[PASS] API: http://127.0.0.1:5523/",
        "service uninstall" => "[PASS] launchd: stopped\n[PASS] binaries: removed",
        "service start" => "[PASS] microManager: running (automatic wake enabled)",
        "service stop" => "[PASS] microManager: manually stopped (automatic wake blocked)",
        "service restart" => "[PASS] launchd: stopped\n[PASS] guest boot report and local API: ready",
        "service dev start" | "service dev restart" => "[PASS] API: http://127.0.0.1:5523/",
        "service dev stop" => "[PASS] development dashboard: stopped",
        "service dev clean" => "[PASS] installed release API: http://127.0.0.1:5523/",
        _ => "",
    }.into()
}
