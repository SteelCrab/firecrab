//! All kernel operations run on the selected API host.
use crate::api_client::{ApiClient, ApiError};
use firecrab_api_types::{
    KernelResponse, KernelSettings, StartupStepOutcome, VmPurpose, VmResponse,
};
use serde_json::json;

mod update;

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Show the host catalog, installed files and the sandboxes using them.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Choose a kernel for the next boot of one or more sandboxes.
    Update {
        #[arg(
            required_unless_present = "all",
            conflicts_with = "all",
            value_name = "NAME"
        )]
        names: Vec<String>,
        /// Include every sandbox that can change its kernel.
        #[arg(long)]
        all: bool,
        /// Stop and start running sandboxes one at a time.
        #[arg(long)]
        restart: bool,
        /// Select a particular release. Older versions must already be installed.
        #[arg(long, value_name = "V", value_parser = release)]
        version: Option<String>,
        /// Print one JSON event per line.
        #[arg(long)]
        json: bool,
    },
    /// Read or change automatic updates at boot.
    Auto {
        #[arg(value_enum)]
        setting: Option<Switch>,
    },
    /// Remove unused kernel files from the host.
    Delete {
        #[arg(required_unless_present = "unused", conflicts_with = "unused", value_name = "VERSION", value_parser = release)]
        versions: Vec<String>,
        #[arg(long)]
        unused: bool,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum Switch {
    On,
    Off,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version
        .strip_suffix("-vsock1")
        .unwrap_or(version)
        .split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    parts.next().is_none().then_some([major, minor, patch])
}

fn release(version: &str) -> Result<String, String> {
    if version == "7.2.2-vsock1"
        || (numbers(version).is_some_and(|v| v[0] > 0)
            && version.split('.').all(|part| {
                part.len() <= 5
                    && (part.len() == 1 || !part.starts_with('0'))
                    && part.bytes().all(|b| b.is_ascii_digit())
            }))
    {
        return Ok(version.to_owned());
    }
    Err("Use a kernel version such as 7.4 or 7.3.11".into())
}

pub(crate) fn rollback(vm: &VmResponse) -> Option<String> {
    let refused = vm.kernel_refused.as_ref()?;
    vm.startup_timeline
        .iter()
        .any(|step| step.outcome == StartupStepOutcome::Failed)
        .then(|| {
            format!(
                "{} went back to {} after {} failed ({})",
                vm.name,
                vm.kernel_version.as_deref().unwrap_or("-"),
                refused.version,
                refused.reason
            )
        })
}

const SETTINGS: &str = "/api/kernels/settings";
pub(crate) const OLDER: &str = "This needs a newer Firecrab service";

pub fn run(client: &ApiClient, command: Command) -> Result<(), String> {
    let settings: KernelSettings = match client.get(SETTINGS) {
        Ok(settings) => settings,
        Err(ApiError::Http {
            status: 404 | 405, ..
        }) => {
            if matches!(command, Command::List { .. }) {
                list(
                    client,
                    matches!(command, Command::List { json: true }),
                    None,
                )
                .map_err(|e| e.to_string())?;
            }
            return Err(OLDER.into());
        }
        Err(error) => return Err(error.to_string()),
    };
    match command {
        Command::List { json } => {
            list(client, json, Some(settings.auto_update)).map_err(|e| e.to_string())
        }
        Command::Auto { setting } => {
            let result: KernelSettings = if let Some(setting) = setting {
                client
                    .put(
                        SETTINGS,
                        &firecrab_api_types::UpdateKernelSettingsRequest {
                            auto_update: matches!(setting, Switch::On),
                        },
                    )
                    .map_err(|e| e.to_string())?
            } else {
                settings
            };
            println!(
                "Automatic kernel updates are {}",
                if result.auto_update { "on" } else { "off" }
            );
            Ok(())
        }
        Command::Delete { versions, unused } => delete(client, versions, unused),
        Command::Update {
            names,
            all,
            version,
            restart,
            json,
        } => update::run(client, names, all, version, restart, json),
    }
}

fn list(client: &ApiClient, as_json: bool, auto: Option<bool>) -> Result<(), ApiError> {
    let rows: Vec<KernelResponse> = client.get("/api/kernels")?;
    let vms: Vec<VmResponse> = client.get("/api/vms")?;
    let distribution = vms
        .iter()
        .filter(|vm| {
            vm.purpose == VmPurpose::Instance
                && vm.kernel_updatable.is_some()
                && vm.kernel_version.is_none()
        })
        .map(|vm| firecrab_api_types::KernelSandbox {
            id: vm.id,
            name: vm.name.clone(),
            next: false,
        })
        .collect::<Vec<_>>();
    if as_json {
        println!(
            "{}",
            json!({"kernels": rows, "distribution": distribution, "autoUpdate": auto})
        );
        return Ok(());
    }
    println!(
        "{:<16} {:<8} {:>12}   {:<8} SANDBOXES",
        "VERSION", "NEWEST", "SIZE", "IN USE"
    );
    for row in rows {
        let users = row
            .sandboxes
            .iter()
            .map(|vm| {
                if vm.next {
                    format!("{} (next)", vm.name)
                } else {
                    vm.name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let size = row
            .size_bytes
            .map(|n| format!("{:.1} MiB", n as f64 / 1_048_576.0))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<16} {:<8} {:>12}   {:<8} {}",
            row.version,
            if row.newest && row.catalog_online == Some(true) {
                "newest"
            } else {
                ""
            },
            size,
            if row.in_use { "yes" } else { "no" },
            users
        );
    }
    if !distribution.is_empty() {
        let names = distribution
            .iter()
            .map(|vm| vm.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "{:<16} {:<8} {:>12}   {:<8} {names}",
            "Distribution", "", "-", "yes"
        );
    }
    Ok(())
}

fn delete(client: &ApiClient, mut versions: Vec<String>, unused: bool) -> Result<(), String> {
    if unused {
        let rows: Vec<KernelResponse> = client.get("/api/kernels").map_err(|e| e.to_string())?;
        versions = rows
            .into_iter()
            .filter(|row| row.installed && !row.in_use)
            .map(|row| release(&row.version))
            .collect::<Result<_, _>>()?;
    }
    if versions.is_empty() {
        println!("No unused kernels");
    }
    let mut failures = Vec::new();
    for version in versions {
        match client.delete(&format!("/api/kernels/{version}")) {
            Ok(()) => println!("Deleted {version}"),
            Err(error) => failures.push(format!("{version} - {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}
