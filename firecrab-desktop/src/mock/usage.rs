use crate::host::{Vm, VmState};
use firecrab_api_types::{HostStatusResponse, UsageResponse, VmStats, VmUsageSample};

pub(crate) fn history(n: usize, level: f32) -> Vec<VmUsageSample> {
    (0..n)
        .map(|i| {
            let x = i as f32;
            VmUsageSample {
                at_ms: 1_800_000_000_000 + 3000 * i as u64,
                cpu_usage_percent: Some(
                    (level * (1. + 0.45 * (x / 5.).sin() + 0.25 * (x / 2.1).sin())).min(100.),
                ),
                memory_used_mib: None,
                memory_total_mib: None,
                memory_used_percent: None,
            }
        })
        .collect()
}

pub(super) fn sample(vms: &[Vm]) -> UsageResponse {
    let host = HostStatusResponse {
        cpu_count: Some(8),
        cpu_usage_percent: Some(26.),
        memory_total_mib: 8192,
        memory_available_mib: 4096,
        memory_free_mib: Some(2355),
        disk_total_mib: Some(62 * 1024),
        disk_used_mib: Some(27 * 1024),
        usage_history: history(60, 31.),
        ..Default::default()
    };
    let vms = vms
        .iter()
        .enumerate()
        .map(|(i, vm)| {
            let on = vm.state == VmState::Running;
            let disk = u64::from(vm.disk_gb) * 1024;
            let cpu = [18., 4., 61., 95.][i % 4];
            VmStats {
                id: vm.id.clone(),
                name: vm.name.clone(),
                state: if on {
                    firecrab_api_types::VmState::Running
                } else {
                    firecrab_api_types::VmState::Stopped
                },
                cpu: vm.cpu as u8,
                ram: vm.ram,
                disk_gb: vm.disk_gb as u16,
                cpu_usage_percent: on.then_some(cpu),
                memory_total_mib: on.then_some(vm.ram.into()),
                memory_used_mib: on.then_some(u64::from(vm.ram) * [35, 25, 53, 95][i % 4] / 100),
                memory_cached_mib: on.then_some(120),
                disk_used_mib: on.then_some(disk * [39, 15, 38, 91][i % 4] / 100),
                disk_total_mib: on.then_some(disk),
                disk_held_mib: Some(304),
                usage_history: if on { history(60, cpu) } else { vec![] },
            }
        })
        .collect();
    UsageResponse { host, vms }
}

pub(super) fn output(vms: &[Vm], args: &[String], json: bool) -> String {
    let mut usage = sample(vms);
    let mut names = args.iter();
    while let Some(arg) = names.clone().next() {
        match arg.as_str() {
            "--host" | "--api" => {
                names.nth(1);
            }
            "--json" | "--once" => {
                names.next();
            }
            "--" => {
                names.next();
                break;
            }
            _ => break,
        }
    }
    let targets = names.as_slice();
    if !targets.is_empty() {
        usage
            .vms
            .retain(|v| targets.contains(&v.name) || targets.contains(&v.id));
    }
    if json {
        return super::answers::pretty(serde_json::json!(usage));
    }
    let mut text = String::from("NAME\tCPU\tMEMORY (MiB)\tDISK (MiB)\n");
    for vm in usage.vms {
        let (disk, total) = vm.disk();
        let number = |n: Option<u64>| n.map_or_else(|| "-".into(), |n| n.to_string());
        let cpu = vm
            .cpu_usage_percent
            .map_or_else(|| "-".into(), |n| format!("{n:.1}%"));
        text.push_str(&format!(
            "{}\t{cpu}\t{} / {}\t{} / {total}\n",
            vm.name,
            number(vm.memory_used_mib),
            vm.ram,
            number(disk)
        ));
    }
    text.push_str("HOST\t26.0%\t5837 / 8192\t27648 / 63488\n");
    text
}
