use serde::Serialize;

use crate::api_client::{ApiClient, ApiError};
use crate::shell::CommandRunner;
use firecrab_api_types::HostStatusResponse;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    /// `systemctl is-active` output for `firecrab-api.service` — "active",
    /// "inactive", "failed", or "unknown" if `systemctl` itself is missing.
    pub api_service: String,
    /// Same as `api_service`, for `firecrab-helper.service`.
    pub net_helper_service: String,
    /// Actual unit queried, including the legacy name before migration.
    pub helper_unit: String,
    /// `Some` only when the API answered; `host_error` explains a `None`.
    pub host: Option<HostStatusResponse>,
    pub host_error: Option<String>,
}

/// Wraps `systemctl is-active`; any runner error (missing binary, non-UTF8
/// output) collapses to `"unknown"` rather than failing the whole report.
///
/// `pub(crate)` so `service::units::is_active` can delegate to the same rule
/// instead of duplicating it.
pub(crate) fn systemd_is_active(runner: &dyn CommandRunner, unit: &str) -> String {
    match runner.run("systemctl", &["is-active", unit]) {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        Err(_) => "unknown".to_owned(),
    }
}

/// Partial-failure tolerant: an unreachable API still lets the systemd
/// portion print (issue #138's requirement — a dead API must not hide
/// otherwise-useful status).
pub fn collect(runner: &dyn CommandRunner, client: &ApiClient) -> StatusReport {
    let api_service = systemd_is_active(runner, "firecrab-api.service");
    let helper_unit = crate::service::units::helper_unit(runner);
    let net_helper_service = systemd_is_active(runner, helper_unit);
    let (host, host_error) = match client.get_host_status() {
        Ok(h) => (Some(h), None),
        Err(ApiError::Unreachable(msg)) => (None, Some(format!("unreachable: {msg}"))),
        Err(ApiError::Http { status, body }) => (None, Some(format!("HTTP {status}: {body}"))),
    };
    StatusReport {
        api_service,
        net_helper_service,
        helper_unit: helper_unit.to_owned(),
        host,
        host_error,
    }
}

/// Builds the plain-text rendering as a `String` — split out from
/// [`print_human`] so tests can assert on the formatted content (both the
/// `Some(host)` and `None` branches) without capturing real stdout.
fn format_human(report: &StatusReport) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    writeln!(out, "firecrab-api.service:        {}", report.api_service).unwrap();
    writeln!(out, "{}: {}", report.helper_unit, report.net_helper_service).unwrap();
    match &report.host {
        Some(h) => {
            writeln!(out, "host:").unwrap();
            writeln!(out, "  load average (1m): {:.2}", h.load_average_1m).unwrap();
            writeln!(
                out,
                "  memory: {} / {} MiB available",
                h.memory_available_mib, h.memory_total_mib
            )
            .unwrap();
            writeln!(
                out,
                "  disk:   {} / {} GiB available",
                h.disk_available_gib, h.disk_total_gib
            )
            .unwrap();
            writeln!(out, "  uptime: {}s", h.uptime_seconds).unwrap();
        }
        None => {
            writeln!(
                out,
                "host: {}",
                report.host_error.as_deref().unwrap_or("unreachable")
            )
            .unwrap();
        }
    }
    out
}

fn ui_hint(path: &std::ffi::OsStr, exe: Option<&std::path::Path>) -> String {
    use std::os::unix::fs::PermissionsExt;
    if std::env::split_paths(path).any(|dir| {
        dir.join("firecrab-ui")
            .metadata()
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    }) {
        return String::new();
    }
    let prefix = exe
        .and_then(std::path::Path::parent)
        .filter(|dir| dir.ends_with("bin"))
        .and_then(std::path::Path::parent)
        // The app's package and cargo also put the command into a bin folder.
        .filter(|prefix| prefix.join("lib/firecrab/firecrab-api").is_file())
        .and_then(std::path::Path::to_str)
        .filter(|prefix| *prefix != "/usr/local")
        .map(|prefix| format!("PREFIX='{}' ", prefix.replace('\'', r"'\''")))
        .unwrap_or_default();
    format!("To install firecrab-ui, run: {prefix}firecrab service install\n")
}

/// Plain-text rendering for a terminal (the default output mode).
pub fn print_human(report: &StatusReport) {
    print!(
        "{}{}",
        format_human(report),
        ui_hint(
            &std::env::var_os("PATH").unwrap_or_default(),
            std::env::current_exe().ok().as_deref()
        )
    );
}

/// `--json` output mode, for scripting.
pub fn print_json(report: &StatusReport) {
    println!("{}", serde_json::to_string_pretty(report).unwrap());
}

#[cfg(test)]
mod tests {
    use crate::api_client::ApiClient;
    use crate::shell::FakeCommandRunner;

    use super::*;

    #[test]
    fn the_install_hint_is_only_for_a_missing_ui() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().as_os_str();
        assert!(ui_hint(path, None).contains("firecrab service install"));
        let ui = root.path().join("firecrab-ui");
        std::fs::write(&ui, b"").unwrap();
        assert!(ui_hint(path, None).contains("firecrab service install"));
        std::fs::set_permissions(&ui, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ui_hint(path, None).is_empty());
    }

    #[test]
    fn the_ui_repair_reuses_the_installed_prefix() {
        let root = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let hint = |prefix: &std::path::Path| {
            ui_hint(empty.path().as_os_str(), Some(&prefix.join("bin/firecrab")))
        };
        let install = |name: &str| {
            let prefix = root.path().join(name);
            std::fs::create_dir_all(prefix.join("lib/firecrab")).unwrap();
            std::fs::write(prefix.join("lib/firecrab/firecrab-api"), b"").unwrap();
            prefix
        };
        let prefix = install("fc");
        assert!(hint(&prefix).contains(&format!(
            "run: PREFIX='{}' firecrab service install",
            prefix.display()
        )));
        assert!(hint(&install("don't")).contains(r"/don'\''t' firecrab service install"));
        // A command without a service beside it: the app's package or ~/.cargo.
        for prefix in ["/usr/local", "/usr", "/home/fire/.cargo"] {
            let hint = ui_hint(
                empty.path().as_os_str(),
                Some(&std::path::Path::new(prefix).join("bin/firecrab")),
            );
            assert!(hint.contains("run: firecrab service install"));
        }
        assert!(!hint(&root.path().join("empty")).contains("PREFIX"));
    }

    #[test]
    fn collect_reads_systemd_state_via_runner() {
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "systemctl",
            &["is-active", "firecrab-api.service"],
            0,
            "active\n",
            "",
        );
        fake.set(
            "systemctl",
            &["is-active", "firecrab-helper.service"],
            3,
            "inactive\n",
            "",
        );
        // Port 1 never listens — exercises the "API unreachable" branch so
        // this test does not depend on a live firecrab-api.
        let client = ApiClient::new("http://127.0.0.1:1".to_owned());
        let report = collect(&fake, &client);
        assert_eq!(report.api_service, "active");
        assert_eq!(report.net_helper_service, "inactive");
        assert!(report.host.is_none());
        assert!(report.host_error.is_some());
    }

    #[test]
    fn collect_reports_unknown_when_systemctl_missing() {
        let fake = FakeCommandRunner::new();
        let client = ApiClient::new("http://127.0.0.1:1".to_owned());
        let report = collect(&fake, &client);
        assert_eq!(report.api_service, "unknown");
    }

    #[test]
    fn format_human_none_host_shows_host_error() {
        let report = StatusReport {
            api_service: "active".to_owned(),
            net_helper_service: "inactive".to_owned(),
            helper_unit: "firecrab-helper.service".to_owned(),
            host: None,
            host_error: Some("unreachable: connection refused".to_owned()),
        };
        let text = format_human(&report);
        assert!(text.contains("firecrab-api.service:        active"));
        assert!(text.contains("firecrab-helper.service: inactive"));
        assert!(text.contains("host: unreachable: connection refused"));
    }

    #[test]
    fn format_human_none_host_falls_back_to_unreachable_when_no_error_text() {
        let report = StatusReport {
            api_service: "unknown".to_owned(),
            net_helper_service: "unknown".to_owned(),
            helper_unit: "firecrab-helper.service".to_owned(),
            host: None,
            host_error: None,
        };
        let text = format_human(&report);
        assert!(text.contains("host: unreachable"));
    }

    #[test]
    fn format_human_some_host_prints_host_metrics() {
        let report = StatusReport {
            api_service: "active".to_owned(),
            net_helper_service: "active".to_owned(),
            helper_unit: "firecrab-helper.service".to_owned(),
            host: Some(HostStatusResponse {
                load_average_1m: 0.42,
                memory_available_mib: 512,
                memory_total_mib: 2048,
                disk_available_gib: 10,
                disk_total_gib: 40,
                uptime_seconds: 3600,
                ..Default::default()
            }),
            host_error: None,
        };
        let text = format_human(&report);
        assert!(text.contains("host:"));
        assert!(text.contains("load average (1m): 0.42"));
        assert!(text.contains("memory: 512 / 2048 MiB available"));
        assert!(text.contains("disk:   10 / 40 GiB available"));
        assert!(text.contains("uptime: 3600s"));
    }

    #[test]
    fn print_human_and_print_json_do_not_panic() {
        let report = StatusReport {
            api_service: "active".to_owned(),
            net_helper_service: "active".to_owned(),
            helper_unit: "firecrab-helper.service".to_owned(),
            host: None,
            host_error: Some("unreachable: test".to_owned()),
        };
        print_human(&report);
        print_json(&report);
    }
    #[test]
    fn legacy_status_keeps_the_json_field_and_reports_the_actual_unit() {
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "systemctl",
            &[
                "show",
                "--property=LoadState",
                "--value",
                "firecrab-helper.service",
            ],
            0,
            "not-found\n",
            "",
        );
        fake.set(
            "systemctl",
            &[
                "show",
                "--property=LoadState",
                "--value",
                "firecrab-net-helper.service",
            ],
            0,
            "loaded\n",
            "",
        );
        fake.set(
            "systemctl",
            &["is-active", "firecrab-net-helper.service"],
            0,
            "active\n",
            "",
        );
        let report = collect(&fake, &ApiClient::new("http://127.0.0.1:1".to_owned()));
        assert!(format_human(&report).contains("firecrab-net-helper.service: active"));
        let json = serde_json::to_value(report).unwrap();
        assert_eq!(json["netHelperService"], "active");
        assert_eq!(json["helperUnit"], "firecrab-net-helper.service");
    }
}
