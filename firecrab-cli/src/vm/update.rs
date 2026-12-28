//! Validate the whole edit before interrupting a running guest.

use std::net::{Ipv4Addr, TcpListener};

use firecrab_api_types::{
    UpdateVmNetworksRequest, UpdateVmPortForwardsRequest, UpdateVmResourcesRequest,
    VmNetworkLockKind, VmPurpose, valid_vm_name,
};

use super::networks::Choice;
use super::*;
use crate::api_client::is_loopback;

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("change").required(true).multiple(true)
    .args(["name", "cpu", "ram", "disk_gb", "address", "publish", "unpublish", "network", "remove_network"])))]
pub struct Args {
    /// MicroVM UUID or name.
    #[arg(value_name = "VM")]
    target: String,
    /// New display name.
    #[arg(long)]
    name: Option<String>,
    /// Virtual CPUs, from 1 to 32.
    #[arg(long, value_name = "N")]
    cpu: Option<u8>,
    /// Memory, a power of two from 128 to 32768 MiB.
    #[arg(long, value_name = "MIB")]
    ram: Option<u32>,
    /// Disk capacity in GiB. A disk can only grow.
    #[arg(long, value_name = "GIB")]
    disk_gb: Option<u16>,
    /// Available IPv4 address on the current network.
    #[arg(long, value_name = "IPV4")]
    address: Option<Ipv4Addr>,
    /// Add or edit a network by name or ID. Omitted settings are retained.
    #[arg(long, value_name = "NAME[,address=IPV4][,internet=on|off]")]
    network: Vec<Choice>,
    /// Detach a network by name or ID. At least one must remain.
    #[arg(long, value_name = "NAME")]
    remove_network: Vec<String>,
    /// Add or replace a host port. Repeat for more ports.
    #[arg(short = 'p', long, value_name = "HOST:GUEST[/PROTO]", value_parser = parse_publish)]
    publish: Vec<PortForward>,
    /// Remove a published port. The default protocol is TCP.
    #[arg(long, value_name = "HOST[/PROTO]", value_parser = parse_unpublish)]
    unpublish: Vec<(u16, PortProtocol)>,
    /// Allow stopping and starting an active VM for resource or address changes.
    #[arg(long)]
    restart: bool,
    /// Emit the resulting VM as JSON.
    #[arg(long)]
    json: bool,
}

fn parse_unpublish(text: &str) -> Result<(u16, PortProtocol), String> {
    let (port, protocol) = text.split_once('/').unwrap_or((text, "tcp"));
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err("use HOST[/PROTO]".into());
    }
    let rule = parse_publish(&format!("{port}:1/{protocol}"))?;
    Ok((rule.host_port, rule.protocol))
}

fn key(rule: &PortForward) -> (u16, PortProtocol) {
    (rule.host_port, rule.protocol)
}

impl Args {
    fn resources(&self, vm: &VmResponse) -> Result<UpdateVmResourcesRequest, Error> {
        let cpu = self.cpu.unwrap_or(vm.cpu);
        let ram = self.ram.unwrap_or(vm.ram);
        let disk_gb = self.disk_gb.unwrap_or(vm.disk_gb);
        if !(1..=32).contains(&cpu) {
            return Err(Error::Update("use 1 to 32 CPUs".into()));
        }
        if !(128..=32768).contains(&ram) || !ram.is_power_of_two() {
            return Err(Error::Update(
                "use a power of two from 128 to 32768 MiB".into(),
            ));
        }
        if disk_gb < vm.disk_gb || disk_gb > 500 {
            return Err(Error::Update(format!(
                "use {} to 500 GiB. The disk cannot shrink",
                vm.disk_gb
            )));
        }
        if self.name.as_deref().is_some_and(|s| !valid_vm_name(s)) {
            return Err(Error::Update("use 1-64 ASCII letters, numbers, '.', '_' or '-', starting with a letter or number".into()));
        }
        let name = self.name.clone().filter(|name| name != &vm.name);
        let ipv4 = self
            .address
            .map(|ip| ip.to_string())
            .filter(|ip| Some(ip) != vm.ipv4.as_ref());
        if (name.is_some() || ipv4.is_some()) && vm.purpose != VmPurpose::Instance {
            return Err(Error::Update(
                "change this VM through its owning service or pool".into(),
            ));
        }
        Ok(UpdateVmResourcesRequest {
            name,
            cpu,
            ram,
            disk_gb,
            ipv4,
            egress_policy: vm.egress_policy,
            micro_network_id: None,
            security_group_id: None,
            env: None,
        })
    }

    fn rules(&self, vm: &VmResponse) -> Vec<PortForward> {
        let mut rules = vm.port_forwards.clone();
        rules.retain(|rule| !self.unpublish.contains(&key(rule)));
        for rule in &self.publish {
            if let Some(old) = rules.iter_mut().find(|old| key(old) == key(rule)) {
                old.clone_from(rule);
            } else {
                rules.push(rule.clone());
            }
        }
        rules
    }
}

fn check_address(client: &ApiClient, id: Uuid, ip: Ipv4Addr) -> Result<(), Error> {
    let networks: Vec<MicroNetworkResponse> = client.get("/api/micro-networks")?;
    let network = networks
        .iter()
        .find(|n| n.id == id)
        .ok_or_else(|| Error::NetworkNotFound(id.to_string()))?;
    in_range(network, ip)
}

pub(super) fn in_range(network: &MicroNetworkResponse, ip: Ipv4Addr) -> Result<(), Error> {
    let invalid = || Error::Update("cannot read the VM's network address range".into());
    let (base, prefix) = network.subnet_cidr.split_once('/').ok_or_else(invalid)?;
    let base = base.parse::<Ipv4Addr>().map_err(|_| invalid())?;
    let prefix = prefix
        .parse::<u8>()
        .ok()
        .filter(|p| (1..=30).contains(p))
        .ok_or_else(invalid)?;
    let last = u32::from(base) | (u32::MAX >> prefix);
    let first = u32::from(base).checked_add(2).ok_or_else(invalid)?;
    if !(first..last).contains(&u32::from(ip)) {
        return Err(Error::Update(format!(
            "use an address from {} to {}. {} is the gateway",
            Ipv4Addr::from(first),
            Ipv4Addr::from(last - 1),
            network.gateway
        )));
    }
    Ok(())
}

fn listen(port: u16, vms: &[VmResponse], rules: &[PortForward]) -> Result<(), Error> {
    let Err(error) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
        return Ok(());
    };
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        return Err(Error::Update(format!(
            "this computer does not allow listening on port {port}"
        )));
    }
    let free = (1..=u16::MAX)
        .flat_map(|step| [port.checked_add(step), port.checked_sub(step)])
        .flatten()
        .find(|&n| {
            n != 0
                && !rules
                    .iter()
                    .chain(vms.iter().flat_map(|v| &v.port_forwards))
                    .any(|r| key(r) == (n, PortProtocol::Tcp))
                && TcpListener::bind((Ipv4Addr::LOCALHOST, n)).is_ok()
        });
    let hint = free.map_or_else(String::new, |n| format!(". Try port {n}"));
    Err(Error::Update(format!(
        "cannot listen on 127.0.0.1:{port}: {error}{hint}"
    )))
}

fn preflight(
    client: &ApiClient,
    vm: &VmResponse,
    req: &UpdateVmResourcesRequest,
    rules: &[PortForward],
) -> Result<Vec<Uuid>, Error> {
    let added: Vec<_> = rules
        .iter()
        .filter(|r| !vm.port_forwards.iter().any(|old| key(old) == key(r)))
        .collect();
    if req.name.is_none() && req.ipv4.is_none() && added.is_empty() {
        return Ok(Vec::new());
    }
    let vms: Vec<VmResponse> = client.get("/api/vms")?;
    for other in vms.iter().filter(|other| other.id != vm.id) {
        if req.name.as_ref() == Some(&other.name) {
            return Err(Error::Update(format!(
                "a VM named {} already exists",
                other.name
            )));
        }
        if let Some(ip) = &req.ipv4
            && networks::addresses(other).any(|address| address.to_string() == *ip)
        {
            return Err(Error::Update(format!(
                "{} already uses address {ip}",
                other.name
            )));
        }
        for rule in &added {
            if other.port_forwards.iter().any(|r| key(r) == key(rule)) {
                return Err(Error::Update(format!(
                    "{} already uses port {}/{}",
                    other.name, rule.host_port, rule.protocol
                )));
            }
        }
    }
    if let Some(ip) = &req.ipv4 {
        check_address(
            client,
            vm.micro_network_id,
            ip.parse()
                .map_err(|_| Error::Update("invalid IPv4 address".into()))?,
        )?;
    }
    if is_loopback(client.base_url()) {
        for rule in added {
            if rule.protocol == PortProtocol::Tcp {
                listen(rule.host_port, &vms, rules)?;
            }
        }
    }
    Ok(vms.into_iter().map(|vm| vm.id).collect())
}

fn restart_fields(vm: &VmResponse, req: &UpdateVmResourcesRequest) -> Vec<&'static str> {
    [
        (vm.cpu != req.cpu, "cpu"),
        (vm.ram != req.ram, "ram"),
        (vm.disk_gb != req.disk_gb, "disk-gb"),
        (req.ipv4.is_some(), "address"),
    ]
    .into_iter()
    .filter_map(|(changed, field)| changed.then_some(field))
    .collect()
}

fn start(client: &ApiClient, path: &str) -> Result<VmResponse, Error> {
    let vm: VmResponse = client.post_empty(&format!("{path}/start"))?;
    wait_until_running(client, vm, Duration::from_secs(120))
}

fn save(
    client: &ApiClient,
    path: &str,
    vm: &VmResponse,
    resources: Option<&UpdateVmResourcesRequest>,
    networks: Option<&UpdateVmNetworksRequest>,
    rules: Vec<PortForward>,
    _listed: &[Uuid],
) -> Result<VmResponse, Error> {
    let publish = rules != vm.port_forwards;
    let mut saved = vm.clone();
    let mut warnings = Vec::new();
    let network_path = format!("{path}/networks");
    if let Some(request) = networks {
        saved = client.put(&network_path, request).map_err(|error| {
            Error::Update(format!(
                "network update failed. Remaining settings were not applied: {error}"
            ))
        })?;
        warnings.append(&mut saved.warnings);
    }
    if let Some(req) = resources {
        // The first card may have changed. Its policy now belongs to this VM.
        let mut req = req.clone();
        req.egress_policy = saved.egress_policy;
        saved = client.put(path, &req).map_err(|error| {
            let error = if let ApiError::Http { status: 409, body } = &error
                && let Ok(reply) = serde_json::from_str::<firecrab_api_types::ErrorResponse>(body)
                && reply.error.code == "stack_managed"
            {
                reply
                    .error
                    .message
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                error.to_string()
            };
            let ports = if publish {
                ". Ports were not changed"
            } else {
                ""
            };
            if networks.is_some()
                && let Err(rollback) =
                    client.put::<_, VmResponse>(&network_path, &networks::restore(vm))
            {
                return Error::Update(format!(
                    "VM update failed: {error}. Could not restore the networks: {rollback}{ports}"
                ));
            }
            Error::Update(format!("VM update failed: {error}{ports}"))
        })?;
        warnings.append(&mut saved.warnings);
        // A later port change or start can fail after the rename has stuck.
        if saved.id == vm.id && saved.name != vm.name && is_loopback(client.base_url()) {
            if let Err(reason) = crate::sandbox_shell::keys::refresh(saved.id, &saved.name) {
                warnings.push(format!("Could not refresh the SSH entry. {reason}"));
            }
            #[cfg(target_os = "macos")]
            crate::sandbox_shell::renamed(client.base_url(), vm, _listed);
        }
    }
    if publish {
        let request = UpdateVmPortForwardsRequest {
            port_forwards: rules,
        };
        saved = client
            .put(&format!("{path}/port-forwards"), &request)
            .map_err(|error| {
                let applied = if networks.is_some() || resources.is_some() {
                    "VM settings were saved. "
                } else {
                    ""
                };
                Error::Update(format!("{applied}Port update failed: {error}"))
            })?;
    }
    saved.warnings = warnings;
    Ok(saved)
}

fn apply(client: &ApiClient, vm: &VmResponse, args: &Args) -> Result<VmResponse, Error> {
    let mut req = args.resources(vm)?;
    if (req.name.is_some() || req.ipv4.is_some()) && vm.max_networks.is_none() {
        return Err(Error::Update(super::networks::OLDER_SERVICE.into()));
    }
    if req.ipv4.is_some()
        || vm
            .network_lock
            .as_ref()
            .is_some_and(|lock| lock.kind == VmNetworkLockKind::Setup)
    {
        networks::check_lock(vm)?;
    }
    let networks = networks::network_changes(
        vm,
        client,
        &args.network,
        &args.remove_network,
        args.address,
    )?;
    if !args.network.is_empty() || !args.remove_network.is_empty() {
        req.ipv4 = None;
    }
    let mut fields = restart_fields(vm, &req);
    let resources = (!fields.is_empty() || req.name.is_some()).then_some(&req);
    if networks.is_some() {
        fields.push("networks");
    }
    let active = matches!(vm.state, VmState::Running | VmState::Paused);
    if !active && !vm.state.can_edit_resources() {
        return Err(Error::Update(format!(
            "the VM is {}. Wait for it to finish",
            state_name(vm.state)
        )));
    }
    let restart = active && !fields.is_empty();
    if restart && !args.restart {
        return Err(Error::Update(format!(
            "changing {} requires a restart. Run again with --restart",
            fields.join(", ")
        )));
    }
    let rules = args.rules(vm);
    let listed = preflight(client, vm, &req, &rules)?;
    let path = format!("/api/vms/{}", vm.id);
    if !restart {
        return save(
            client,
            &path,
            vm,
            resources,
            networks.as_ref(),
            rules,
            &listed,
        );
    }
    let stopped: VmResponse = client
        .post_empty_at_least(&format!("{path}/stop"), VM_STOP_TIMEOUT)
        .map_err(|e| Error::Update(format!("could not stop the VM. No changes made: {e}")))?;
    if !stopped.state.can_edit_resources() {
        return Err(Error::Update("the VM did not stop. No changes made".into()));
    }
    // The writes commit independently. Even after a rejected write the
    // guest must boot again, using the last settings the service committed.
    let result = save(
        client,
        &path,
        vm,
        resources,
        networks.as_ref(),
        rules,
        &listed,
    );
    match (result, start(client, &path)) {
        (Ok(saved), Ok(mut vm)) => {
            vm.warnings = saved.warnings;
            Ok(vm)
        }
        (Err(error), Ok(_)) => Err(Error::Update(format!("{error}. The VM is running again"))),
        (Ok(_), Err(error)) => Err(Error::Update(format!(
            "changes saved. Could not restart the VM: {error}"
        ))),
        (Err(save), Err(start)) => Err(Error::Update(format!(
            "{save}. Could not restart the VM: {start}"
        ))),
    }
}

fn changes(old: &VmResponse, new: &VmResponse) -> String {
    let mut text = String::new();
    for (label, a, b) in [
        ("name", old.name.clone(), new.name.clone()),
        ("cpu", old.cpu.to_string(), new.cpu.to_string()),
        ("ram", old.ram.to_string(), new.ram.to_string()),
        ("disk-gb", old.disk_gb.to_string(), new.disk_gb.to_string()),
        (
            "address",
            old.ipv4.clone().unwrap_or_default(),
            new.ipv4.clone().unwrap_or_default(),
        ),
    ] {
        if a != b {
            let _ = writeln!(text, "{label} {a} → {b}");
        }
    }
    for rule in old.port_forwards.iter().chain(
        new.port_forwards
            .iter()
            .filter(|r| !old.port_forwards.iter().any(|o| key(o) == key(r))),
    ) {
        let guest = |vm: &VmResponse| {
            vm.port_forwards
                .iter()
                .find(|r| key(r) == key(rule))
                .map_or_else(|| "-".into(), |r| r.guest_port.to_string())
        };
        let (a, b) = (guest(old), guest(new));
        if a != b {
            let _ = writeln!(text, "port {}/{} {a} → {b}", rule.host_port, rule.protocol);
        }
    }
    text
}

pub(super) fn run(client: &ApiClient, args: Args) -> Result<(), Error> {
    let id = resolve_vm_target(client, &args.target)?;
    let old: VmResponse = client.get(&format!("/api/vms/{id}"))?;
    let new = apply(client, &old, &args)?;
    let mut text = changes(&old, &new);
    if old.networks != new.networks {
        text.push_str(&networks::describe(&new));
    }
    print_output(args.json, &new, text);
    if !args.json {
        for warning in &new.warnings {
            eprintln!("warning: {}: {warning}", new.name);
        }
        eprint!("{}", format_list_warnings(&[new]));
    }
    Ok(())
}
