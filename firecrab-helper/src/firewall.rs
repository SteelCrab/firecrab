//! Per-VM and global nftables rules: NAT/egress dispatch (`inet firecrab`)
//! and L2 anti-spoofing (one `netdev firecrab_l2_<vm>` table per VM, hooked
//! on that VM's TAP ingress), idempotently rendered and applied as single
//! atomic `nft -f -` transactions.

use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::process::Stdio;

use firecrab_helper_protocol::network::{
    MICRO_NETWORK_BRIDGE_PREFIX, MacAddr, MicroNetworkSpec, tap_name,
};
use rtnetlink::new_connection;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::nat;

#[cfg(test)]
#[path = "firewall/security_group_tests.rs"]
mod security_group_tests;

/// Name of the owned `inet` table (NAT/egress dispatch).
const TABLE_INET: &str = "firecrab";
/// Prefix of each VM's own `netdev` table (L2 anti-spoofing on its TAP).
/// The `netdev` family filters a TAP's frames before the bridge sees them,
/// and unlike the `bridge` family it exists on every kernel Firecrab runs
/// on, including WSL2's.
const L2_TABLE_PREFIX: &str = "firecrab_l2_";
/// The shared `bridge` table earlier helpers used for L2 anti-spoofing.
/// Deleted when found and never created again.
const LEGACY_BRIDGE_TABLE: &str = "firecrab_l2";
/// Where the kernel lists network devices; a VM's TAP appears here once created.
const SYS_CLASS_NET: &str = "/sys/class/net";
/// Base chain of the shared `inet` table that keeps packets from VMs away
/// from the host's loopback addresses (see [`host_loopback_rules`]).
const HOST_LOOPBACK_CHAIN: &str = "host_loopback";
/// Hook of [`HOST_LOOPBACK_CHAIN`]: packets the host itself receives.
const HOST_LOOPBACK_HOOK: &str = "type filter hook input priority filter; policy accept;";

/// The egress posture the helper resolves an API-supplied policy ID into.
/// The API selects the ID; the helper is the trust boundary and owns the
/// mapping from ID to concrete rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressPolicy {
    /// Outbound to non-reserved destinations is permitted.
    Internet,
    /// No outbound egress; only gateway-local services reach the VM.
    Isolated,
}

impl EgressPolicy {
    /// Resolves an API-supplied policy ID, or `None` if it's not on the
    /// allowlist (the helper never accepts a raw CIDR from the API).
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "internet" => Some(EgressPolicy::Internet),
            "isolated" => Some(EgressPolicy::Isolated),
            _ => None,
        }
    }
}

/// Everything the helper needs to render one VM's isolation + egress rules.
/// The IPv4/MAC come from the VM's active lease; the helper never trusts a
/// source address that does not match them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmPolicy {
    /// The VM this policy applies to.
    pub vm_id: Uuid,
    /// The VM's leased IPv4 address.
    pub ipv4: Ipv4Addr,
    /// The VM's leased IPv6 address, when its MicroNetwork is dual-stack.
    /// `None` keeps the VM IPv4-only: every IPv6 frame it sends is dropped
    /// at L2, exactly as before this field existed.
    pub ipv6: Option<Ipv6Addr>,
    /// The VM's Firecracker guest MAC.
    pub mac: MacAddr,
    /// Outbound (egress) posture for this VM.
    pub egress: EgressPolicy,
    /// An attached allow-only policy, including its network identity.
    pub security_group: Option<firecrab_helper_protocol::security_group::SecurityGroupPolicySpec>,
    /// Open forwarded inbound TCP 22 to this VM. Note: host-*originated*
    /// traffic traverses the output hook, which this initial scope does not
    /// filter, so the admin's direct host->VM SSH already works; this flag
    /// governs SSH forwarded in from other networks (default-deny otherwise).
    pub allow_host_ssh: bool,
    /// Inbound port forwarding rules (DNAT).
    pub port_forwards: Vec<firecrab_helper_protocol::network::PortForwardSpec>,
}

/// Failure modes shared by every firewall operation.
#[derive(Debug, Error)]
pub enum FirewallError {
    #[error("invalid security group policy: {0}")]
    InvalidPolicy(String),
    #[error(
        "failed to clear VM connection tracking (conntrack is required for security groups): {0}"
    )]
    Conntrack(String),
    /// Couldn't open the rtnetlink socket.
    #[error("failed to open rtnetlink connection")]
    Connection(#[source] std::io::Error),
    /// An rtnetlink request failed.
    #[error("rtnetlink operation failed")]
    Netlink(#[source] rtnetlink::Error),
    /// No IPv4 default route exists, so the uplink can't be detected.
    #[error("host has no IPv4 default route to detect an uplink interface")]
    NoUplink,
    /// Detected uplink name isn't safe to embed in an nftables ruleset.
    #[error("uplink interface name {0:?} is not valid for an nftables rule")]
    InvalidUplinkName(String),
    /// Couldn't spawn the `nft` binary.
    #[error("failed to spawn nft")]
    Spawn(#[source] std::io::Error),
    /// Writing the ruleset to `nft`'s stdin failed.
    #[error("failed to write ruleset to nft stdin")]
    WriteStdin(#[source] std::io::Error),
    /// Forwarding could not be restored.
    #[error("failed to restore host IP forwarding")]
    Forwarding(#[source] std::io::Error),
    /// The kernel ruleset could not be read as nft JSON.
    #[error("invalid nft ruleset snapshot: {0}")]
    InvalidSnapshot(String),
    /// `nft` rejected the ruleset.
    #[error("nft rejected the ruleset: {stderr}")]
    NftFailed {
        /// `nft`'s stderr output.
        stderr: String,
    },
    /// WSL could not reserve an explicitly forwarded localhost TCP port.
    #[error("failed to prepare WSL localhost forwarding")]
    WslForward(#[from] std::io::Error),
}

/// Single-writer actor: every `nft` write goes through one mutex, so
/// concurrent callers cannot race two transactions or act on a stale
/// "already applied" decision (lost update). The state it guards lets a
/// no-op apply short-circuit and lets `remove_vm_policy` recover the leased
/// IP it needs to delete this VM's IP-keyed map elements.
#[derive(Debug)]
pub struct FirewallActor {
    /// The one lock every `nft` write goes through.
    state: Mutex<FirewallState>,
}

/// The actor's cached view of what's currently applied to `nft`.
#[derive(Debug, Default)]
struct FirewallState {
    /// The global ruleset text last applied. Compared verbatim so both an
    /// uplink change and a MicroNetwork being added/removed re-apply, without
    /// this state needing to mirror every input that goes into rendering.
    applied_ruleset: Option<String>,
    /// Last successful transaction, read back from the kernel. Volatile
    /// handles and counter values are excluded; rule order is preserved.
    kernel_snapshot: Option<Vec<serde_json::Value>>,
    /// vm_id -> (uplink, complete policy) of every VM whose policy is
    /// currently installed. Keeping the full value lets an identical
    /// re-apply be a true no-op, while a changed lease, egress setting, or
    /// uplink can be replaced atomically. The uplink has to be part of this
    /// key too: `render_vm_policy_for_network` bakes it into the DNAT rules' `iifname`
    /// match, so an uplink change with an otherwise-identical `VmPolicy`
    /// still needs a real reapply, not a no-op.
    applied_vms: std::collections::HashMap<Uuid, (String, VmPolicy)>,
    /// Last `EnsureFirewall` network set, so `ApplyVmPolicy` can resolve
    /// the same per-network uplink without a protocol change.
    networks: Vec<MicroNetworkSpec>,
    /// Socket listeners share the policy's reconciliation and stop lifetime.
    relays: crate::wsl_forward::PortRelays,
}

impl FirewallActor {
    /// Creates an actor with nothing recorded as applied yet.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(FirewallState::default()),
        }
    }
}

impl Default for FirewallActor {
    /// Same as [`FirewallActor::new`].
    fn default() -> Self {
        Self::new()
    }
}

/// Detect the uplink and reconcile the complete Firecrab firewall snapshot.
/// Shared tables and every desired VM policy are sent to nft as one atomic
/// transaction, so policies absent from `vm_policies` disappear as orphans
/// while policies still belonging to active VMs never vanish between calls.
/// Never touches any table/chain this helper does not own.
pub async fn ensure_firewall(
    actor: &FirewallActor,
    micro_networks: &[MicroNetworkSpec],
    vm_policies: &[VmPolicy],
) -> Result<(), FirewallError> {
    let (connection, handle, _) = new_connection().map_err(FirewallError::Connection)?;
    tokio::spawn(connection);
    let default_uplink = nat::detect_uplink(&handle).await?;

    let mut state = actor.state.lock().await;
    for policy in vm_policies {
        crate::security_groups::validate(policy, micro_networks)?;
    }
    state.networks = micro_networks.to_vec();
    let base_ruleset = render_apply_ruleset(&default_uplink, micro_networks)?;
    let vm_policies = installable_policies(vm_policies, tap_exists);
    let desired_vms: std::collections::HashMap<Uuid, (String, VmPolicy)> = vm_policies
        .iter()
        .cloned()
        .map(|policy| {
            let uplink = resolved_uplink(&default_uplink, micro_networks, policy.ipv4);
            (policy.vm_id, (uplink, policy))
        })
        .collect();
    // Host INPUT/FORWARD DROP (UFW, firewalld, nftables.service, iptables)
    // swallows DHCP/DNS on a newly created bridge. The owned nft table
    // accepts nothing for the host itself (its input chain only drops
    // packets to 127.0.0.0/8), so each backend is punched here — even when
    // the Firecrab ruleset is unchanged, so a UFW reload or firewalld
    // restart is repaired on the next reconcile.
    crate::bridge::enable_ip_forward().map_err(FirewallError::Forwarding)?;
    crate::host_acl::ensure_all(&default_uplink, micro_networks).await;
    // Routing a dual-stack network's traffic needs host-wide IPv6
    // forwarding, which no IPv4-only deployment should have switched on for
    // it. Failure is reported rather than declaring a non-routing host
    // successfully recovered.
    if micro_networks.iter().any(|network| network.ipv6.is_some()) {
        let mut uplinks: Vec<&str> = vec![default_uplink.as_str()];
        uplinks.extend(
            micro_networks
                .iter()
                .filter_map(|network| network.uplink.as_deref()),
        );
        crate::bridge::enable_ipv6_forward(&uplinks).map_err(FirewallError::Forwarding)?;
    }
    if state.applied_ruleset.as_deref() == Some(base_ruleset.as_str())
        && state.applied_vms == desired_vms
        && snapshot_matches(&state).await?
    {
        return Ok(());
    }

    let relays = state.relays.prepare(&vm_policies).await?;

    let mut ruleset = render_reconciled_ruleset(
        base_ruleset.as_str(),
        &default_uplink,
        micro_networks,
        &vm_policies,
    );
    let listing = list_tables().await?;
    ruleset.push_str(&crate::security_groups::render(
        &vm_policies,
        micro_networks,
        &listing,
    ));
    ruleset.push_str(&render_stale_l2_removal(&listing, &vm_policies));
    for address in changed_connection_addresses(&state.applied_vms, &vm_policies) {
        crate::security_groups::forget_connections(address).await?;
    }
    state.kernel_snapshot = None;
    run_nft(&ruleset).await?;
    let kernel_snapshot = read_owned_snapshot().await?;
    // Best-effort iptables compat: coexist with Docker's FORWARD DROP policy.
    ensure_iptables_compat(
        &bridge_names(micro_networks),
        &egress_pairs(&default_uplink, micro_networks),
    )
    .await;
    state.applied_vms = desired_vms;
    state.applied_ruleset = Some(base_ruleset);
    state.kernel_snapshot = Some(kernel_snapshot);
    state.relays.commit(relays).await;
    Ok(())
}

/// Appends a canonical, UUID-sorted VM policy snapshot to the base ruleset.
/// The base begins by flushing the two Firecrab-owned tables, so any old
/// policy not present in this output is removed in the same nft transaction
/// that restores policies which are still desired.
fn render_reconciled_ruleset(
    base_ruleset: &str,
    default_uplink: &str,
    micro_networks: &[MicroNetworkSpec],
    vm_policies: &[VmPolicy],
) -> String {
    let mut ruleset = base_ruleset.to_owned();
    let mut sorted_policies = vm_policies.iter().collect::<Vec<_>>();
    sorted_policies.sort_by_key(|policy| policy.vm_id);
    for policy in sorted_policies {
        let uplink = resolved_uplink(default_uplink, micro_networks, policy.ipv4);
        let internet = network_internet_enabled(micro_networks, policy.ipv4);
        ruleset.push_str(&render_vm_policy_for_network(&uplink, policy, internet));
        ruleset.push('\n');
    }
    ruleset
}

/// Install (or atomically replace) one VM's isolation + egress policy.
/// Ordinarily only this VM's named chains/maps change. A duplicate request
/// with kernel drift replays the complete cached snapshot atomically.
pub async fn apply_vm_policy(actor: &FirewallActor, policy: VmPolicy) -> Result<(), FirewallError> {
    let (connection, handle, _) = new_connection().map_err(FirewallError::Connection)?;
    tokio::spawn(connection);
    let default_uplink = nat::detect_uplink(&handle).await?;

    let mut state = actor.state.lock().await;
    crate::security_groups::validate(&policy, &state.networks)?;
    let uplink = resolved_uplink(&default_uplink, &state.networks, policy.ipv4);
    let internet = network_internet_enabled(&state.networks, policy.ipv4);
    let previous = state.applied_vms.get(&policy.vm_id).cloned();

    // A duplicate request is a no-op only with kernel evidence. A drifted
    // shared table needs the whole cached desired snapshot, not an isolated
    // VM replacement whose map/chains may no longer exist.
    if previous.as_ref() == Some(&(uplink.clone(), policy.clone())) {
        if snapshot_matches(&state).await? {
            return Ok(());
        }
        let policies = installable_policies(
            &state
                .applied_vms
                .values()
                .map(|(_, policy)| policy.clone())
                .collect::<Vec<_>>(),
            tap_exists,
        );
        let base = render_apply_ruleset(&default_uplink, &state.networks)?;
        let mut ruleset =
            render_reconciled_ruleset(&base, &default_uplink, &state.networks, &policies);
        let listing = list_tables().await?;
        ruleset.push_str(&crate::security_groups::render(
            &policies,
            &state.networks,
            &listing,
        ));
        ruleset.push_str(&render_stale_l2_removal(&listing, &policies));
        let relays = state.relays.prepare(&policies).await?;
        for address in changed_connection_addresses(&state.applied_vms, &policies) {
            crate::security_groups::forget_connections(address).await?;
        }
        state.kernel_snapshot = None;
        run_nft(&ruleset).await?;
        state.kernel_snapshot = Some(read_owned_snapshot().await?);
        state.applied_ruleset = Some(base);
        state.relays.commit(relays).await;
        return Ok(());
    }

    // A different policy for the same VM (for example a renewed lease) owns
    // the same chain names but may use different map keys. Delete the old
    // objects and build the new ones in one nft transaction so other VMs are
    // never affected and there is no unprotected intermediate state.
    let mut ruleset = match &previous {
        Some((_, previous)) => render_vm_policy_replacement(&uplink, previous, &policy, internet),
        None => render_vm_policy_for_network(&uplink, &policy, internet),
    };
    state.kernel_snapshot = None;
    let policies: Vec<_> = state
        .applied_vms
        .values()
        .filter(|(_, previous)| previous.vm_id != policy.vm_id)
        .map(|(_, previous)| previous.clone())
        .chain(std::iter::once(policy.clone()))
        .collect();
    let relays = state.relays.prepare(&policies).await?;
    ruleset.push_str(&crate::security_groups::render(
        &policies,
        &state.networks,
        &list_tables().await?,
    ));
    for address in changed_connection_addresses(&state.applied_vms, &policies) {
        crate::security_groups::forget_connections(address).await?;
    }
    run_nft(&ruleset).await?;
    state.applied_vms.insert(policy.vm_id, (uplink, policy));
    state.relays.commit(relays).await;
    Ok(())
}

/// Remove one VM's policy. Idempotent: a VM with no installed policy is a
/// no-op. VM stop/delete calls this; it never touches the shared tables.
pub async fn remove_vm_policy(actor: &FirewallActor, vm_id: Uuid) -> Result<(), FirewallError> {
    let mut state = actor.state.lock().await;
    let Some((_, policy)) = state.applied_vms.get(&vm_id).cloned() else {
        return Ok(());
    };
    // A vanished TAP leaves established host sockets waiting for TCP timeouts.
    // Reset only this VM's gateway-to-guest connections so ingress can fail over.
    for (source, destination) in crate::vm_connections::targets(&policy, &state.networks) {
        if let Err(error) = crate::vm_connections::close(source, destination).await {
            tracing::warn!(%vm_id, %error, "could not close stopped VM TCP connections");
        }
    }
    let policies: Vec<_> = state
        .applied_vms
        .values()
        .filter(|(_, vm)| vm.vm_id != vm_id)
        .map(|(_, vm)| vm.clone())
        .collect();
    let mut ruleset = render_vm_policy_removal(vm_id, policy.ipv4, policy.ipv6);
    ruleset.push_str(&crate::security_groups::render(
        &policies,
        &state.networks,
        &list_tables().await?,
    ));
    for address in changed_connection_addresses(&state.applied_vms, &policies) {
        crate::security_groups::forget_connections(address).await?;
    }
    let relays = state.relays.prepare(&policies).await?;
    state.kernel_snapshot = None;
    run_nft(&ruleset).await?;
    state.applied_vms.remove(&vm_id);
    state.relays.commit(relays).await;
    Ok(())
}

/// IP-based tracked permissions must not survive a changed owner or group.
/// An empty cache after helper restart also revokes unknown earlier flows.
fn changed_connection_addresses(
    previous: &std::collections::HashMap<Uuid, (String, VmPolicy)>,
    desired: &[VmPolicy],
) -> std::collections::BTreeSet<Ipv4Addr> {
    let mut addresses = std::collections::BTreeSet::new();
    if !previous.values().any(|(_, vm)| vm.security_group.is_some())
        && !desired.iter().any(|vm| vm.security_group.is_some())
    {
        return addresses;
    }
    let by_id: std::collections::HashMap<_, _> = desired.iter().map(|vm| (vm.vm_id, vm)).collect();
    for (_, old) in previous.values() {
        if !by_id
            .get(&old.vm_id)
            .is_some_and(|vm| vm.ipv4 == old.ipv4 && vm.security_group == old.security_group)
        {
            addresses.insert(old.ipv4);
        }
    }
    for vm in desired {
        if !previous
            .get(&vm.vm_id)
            .is_some_and(|(_, old)| old.ipv4 == vm.ipv4 && old.security_group == vm.security_group)
        {
            addresses.insert(vm.ipv4);
        }
    }
    addresses
}

/// Explicit uninstall: remove both Firecrab tables. VM stop/delete must
/// never call this — only `main.rs`'s `--teardown` mode does, ahead of
/// `install.sh --uninstall` removing the binaries.
pub async fn remove_firewall(actor: &FirewallActor) -> Result<(), FirewallError> {
    let mut state = actor.state.lock().await;
    run_nft(&render_remove_ruleset(&list_tables().await?)).await?;
    state.applied_vms.clear();
    state.applied_ruleset = None;
    state.kernel_snapshot = None;
    state.networks.clear();
    let relays = state.relays.prepare(&[]).await?;
    state.relays.commit(relays).await;
    Ok(())
}

/// Adds [`HOST_LOOPBACK_CHAIN`] to the shared table when the helper starts,
/// before it answers any request: VMs that already run, and hosts where no VM
/// has a policy yet, have the rule from the first moment. Nothing else in the
/// table changes, so the policies already in the kernel stay as they are.
/// Every later `EnsureFirewall` writes the same chain again as part of the
/// recreated table ([`render_apply_ruleset`]).
pub async fn ensure_host_loopback(actor: &FirewallActor) -> Result<(), FirewallError> {
    let mut state = actor.state.lock().await;
    state.kernel_snapshot = None;
    run_nft(&render_host_loopback_install()).await
}

/// The rules of [`HOST_LOOPBACK_CHAIN`], two per bridge name pattern: a
/// packet that arrives on the default bridge or on any MicroNetwork bridge
/// never reaches 127.0.0.0/8 of the host. The one exception is an answer of
/// a connection the host itself opened through a port forward
/// (`vm_*_dnat_out`): its masquerade is undone before the input hook, so it
/// arrives with its original 127.0.0.1 destination. `route_localnet` stays
/// on for the bridges because exactly those port forwards need it. The
/// wildcard covers every MicroNetwork bridge without depending on the list
/// of networks, and the interface match keeps every interface that is not
/// ours out of this chain.
fn host_loopback_rules() -> Vec<String> {
    [
        crate::bridge::BRIDGE_NAME.to_owned(),
        format!("{MICRO_NETWORK_BRIDGE_PREFIX}*"),
    ]
    .iter()
    .flat_map(|bridge| {
        [
            format!(
                "iifname \"{bridge}\" ip daddr 127.0.0.0/8 ct direction reply ct status dnat accept"
            ),
            format!("iifname \"{bridge}\" ip daddr 127.0.0.0/8 drop"),
        ]
    })
    .collect()
}

/// [`HOST_LOOPBACK_CHAIN`] as separate statements for an existing table:
/// `add table` and `add chain` keep what is there, and `flush chain` makes a
/// repeated install leave exactly one copy of each rule.
fn render_host_loopback_install() -> String {
    let mut ruleset = format!(
        "add table inet {TABLE_INET}\n\
         add chain inet {TABLE_INET} {HOST_LOOPBACK_CHAIN} {{ {HOST_LOOPBACK_HOOK} }}\n\
         flush chain inet {TABLE_INET} {HOST_LOOPBACK_CHAIN}\n"
    );
    for rule in host_loopback_rules() {
        ruleset.push_str(&format!(
            "add rule inet {TABLE_INET} {HOST_LOOPBACK_CHAIN} {rule}\n"
        ));
    }
    ruleset
}

/// Policies whose TAP exists right now. A VM's L2 chain hooks its TAP's
/// ingress, and older kernels refuse a hook on a device that does not exist
/// yet. Leaving a TAP-less VM out is safe: it cannot send a frame, and
/// `apply_vm_policy` installs its policy right after `create_tap`. Recording
/// it here instead would turn that apply into a no-op with no L2 table.
fn installable_policies(policies: &[VmPolicy], tap_exists: impl Fn(&str) -> bool) -> Vec<VmPolicy> {
    policies
        .iter()
        .filter(|policy| tap_exists(&tap_name(policy.vm_id)))
        .cloned()
        .collect()
}

fn tap_exists(tap: &str) -> bool {
    Path::new(SYS_CLASS_NET).join(tap).exists()
}

/// The `netdev` table holding one VM's L2 anti-spoofing chain.
fn l2_table(vm_id: Uuid) -> String {
    format!("{L2_TABLE_PREFIX}{}", vm_id.simple())
}

/// Deletes the legacy shared `bridge` table and every per-VM L2 table that
/// no desired policy owns. `listing` is `nft list tables` output, one
/// `table <family> <name>` per line; names that do not look like ours are
/// never touched.
fn render_stale_l2_removal(listing: &str, desired: &[VmPolicy]) -> String {
    let keep: HashSet<String> = desired
        .iter()
        .map(|policy| l2_table(policy.vm_id))
        .collect();
    listing
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if words.next()? != "table" {
                return None;
            }
            let (family, name) = (words.next()?, words.next()?);
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            {
                return None;
            }
            let stale = match family {
                "bridge" => name == LEGACY_BRIDGE_TABLE,
                "netdev" => name.starts_with(L2_TABLE_PREFIX) && !keep.contains(name),
                _ => false,
            };
            stale.then(|| format!("delete table {family} {name}\n"))
        })
        .collect()
}

/// Every Firecrab-owned bridge: one per MicroNetwork. Names are derived from
/// the network id (hex only), never taken as text from the API.
fn bridge_names(micro_networks: &[MicroNetworkSpec]) -> Vec<String> {
    micro_networks
        .iter()
        .map(MicroNetworkSpec::bridge_name)
        .collect()
}

/// Every Firecrab-owned subnet, in the same order as [`bridge_names`].
fn subnet_cidrs(micro_networks: &[MicroNetworkSpec]) -> Vec<String> {
    micro_networks
        .iter()
        .map(MicroNetworkSpec::subnet_cidr)
        .collect()
}

/// Internet-enabled networks as `(subnet_cidr, oifname)` pairs. A missing
/// spec uplink uses `default_uplink` (`detect_uplink()` at apply time).
fn egress_pairs(
    default_uplink: &str,
    micro_networks: &[MicroNetworkSpec],
) -> Vec<(String, String)> {
    micro_networks
        .iter()
        .filter(|network| network.internet_enabled)
        .map(|network| {
            (
                network.subnet_cidr(),
                network
                    .uplink
                    .as_deref()
                    .unwrap_or(default_uplink)
                    .to_owned(),
            )
        })
        .collect()
}

/// The NIC a VM's port-forward DNAT should match: the uplink of the
/// MicroNetwork that owns its lease, or `default_uplink` when the spec
/// omitted one / the lease is not in any known subnet.
fn resolved_uplink(
    default_uplink: &str,
    micro_networks: &[MicroNetworkSpec],
    ipv4: Ipv4Addr,
) -> String {
    micro_networks
        .iter()
        .find(|network| network.contains(ipv4))
        .map(|network| {
            network
                .uplink
                .as_deref()
                .unwrap_or(default_uplink)
                .to_owned()
        })
        .unwrap_or_else(|| default_uplink.to_owned())
}

/// Whether the MicroNetwork that owns `ipv4` may accept inbound port
/// forwards. A missing lease keeps today's render (treat as online).
fn network_internet_enabled(micro_networks: &[MicroNetworkSpec], ipv4: Ipv4Addr) -> bool {
    micro_networks
        .iter()
        .find(|network| network.contains(ipv4))
        .map(|network| network.internet_enabled)
        .unwrap_or(true)
}

/// The subnets whose internet is switched off — the complement of
/// [`egress_pairs`] among the MicroNetworks.
fn offline_subnet_cidrs(micro_networks: &[MicroNetworkSpec]) -> Vec<String> {
    micro_networks
        .iter()
        .filter(|network| !network.internet_enabled)
        .map(MicroNetworkSpec::subnet_cidr)
        .collect()
}

/// Every Firecrab-owned IPv6 prefix, for the networks that have one.
fn subnet_cidrs6(micro_networks: &[MicroNetworkSpec]) -> Vec<String> {
    micro_networks
        .iter()
        .filter_map(|network| network.ipv6.as_ref())
        .map(|ipv6| ipv6.subnet_cidr())
        .collect()
}

/// The IPv6 prefixes that need NAT66, as `(prefix, oifname)` pairs. Only a
/// Unique Local prefix qualifies: a global prefix is routable as-is, so
/// translating it would hide the very addresses the network was given
/// (`public-docs/guides/networking.md`). A network with the internet switched off
/// contributes no pair either, same as [`egress_pairs`].
fn egress_pairs6(
    default_uplink: &str,
    micro_networks: &[MicroNetworkSpec],
) -> Vec<(String, String)> {
    micro_networks
        .iter()
        .filter(|network| network.internet_enabled)
        .filter_map(|network| {
            let ipv6 = network
                .ipv6
                .as_ref()
                .filter(|ipv6| ipv6.is_unique_local())?;
            Some((
                ipv6.subnet_cidr(),
                network
                    .uplink
                    .as_deref()
                    .unwrap_or(default_uplink)
                    .to_owned(),
            ))
        })
        .collect()
}

/// The IPv6 prefixes whose internet is switched off — [`offline_subnet_cidrs`]
/// for the second family.
fn offline_subnet_cidrs6(micro_networks: &[MicroNetworkSpec]) -> Vec<String> {
    micro_networks
        .iter()
        .filter(|network| !network.internet_enabled)
        .filter_map(|network| network.ipv6.as_ref())
        .map(|ipv6| ipv6.subnet_cidr())
        .collect()
}

/// Renders the whole VM-independent desired state of the owned `inet` table
/// as one nft(8) script. `add table` + `delete table` before recreating keeps
/// this idempotent without ever touching a table this helper doesn't own.
/// Deletion is required: nft's `flush table` removes rules but preserves
/// named map/set elements, which is exactly where stale VM IPv4 ownership
/// lives.
///
/// Per-VM rules live in separate named chains + verdict-map elements (see
/// [`render_vm_policy_for_network`]) so replacing one VM's policy never disturbs another.
/// The complete desired VM snapshot is appended to this recreation in the
/// same transaction by [`render_reconciled_ruleset`].
fn render_apply_ruleset(
    default_uplink: &str,
    micro_networks: &[MicroNetworkSpec],
) -> Result<String, FirewallError> {
    nat::validate_uplink(default_uplink)?;
    let egress = egress_pairs(default_uplink, micro_networks);
    for (_, oif) in &egress {
        nat::validate_uplink(oif)?;
    }
    let egress6 = egress_pairs6(default_uplink, micro_networks);
    for (_, oif) in &egress6 {
        nat::validate_uplink(oif)?;
    }
    let subnets = subnet_cidrs(micro_networks);
    let subnets6 = subnet_cidrs6(micro_networks);
    let postrouting = nat::render_postrouting_chain(&subnets, &egress, &egress6);

    // One dispatch pair per bridge: the per-VM verdict maps below are keyed
    // by leased IP (globally unique across networks, since their subnets
    // cannot overlap), so only the entry rules need to know about bridges.
    let forward_dispatch: String = micro_networks
        .iter()
        .map(|network| {
            let bridge = network.bridge_name();
            let subnet = network.subnet_cidr();
            // br_netfilter also sends switched frames through this hook.
            // Keep the same-network path before routed-network isolation.
            let local6 = network.ipv6.as_ref().map(|ipv6| {
                let subnet = ipv6.subnet_cidr();
                format!(
                    "\t\tiifname \"{bridge}\" oifname \"{bridge}\" ip6 saddr {subnet} ip6 daddr {subnet} return\n\
                     \t\tiifname \"{bridge}\" oifname \"{bridge}\" icmpv6 type {{ nd-neighbor-solicit, nd-neighbor-advert }} return\n"
                )
            }).unwrap_or_default();
            format!(
                "\t\tiifname \"{bridge}\" oifname \"{bridge}\" ip saddr {subnet} ip daddr {subnet} return\n\
                 {local6}\
                 \t\tiifname \"{bridge}\" jump firecrab_egress\n\
                 \t\toifname \"{bridge}\" jump firecrab_ingress\n"
            )
        })
        .collect();
    // Routed traffic aimed at any Firecrab subnet is denied before the
    // per-VM egress map is consulted: that is what keeps two MicroNetworks
    // from reaching each other now that the host routes all of them. Traffic
    // within one subnet is switched, not routed, and is intentionally allowed
    // so VMs in the same MicroNetwork can communicate with each other.
    // Empty MicroNetwork set: still block link-local/loopback as destinations
    // for any future per-VM policy; no trailing comma that would break nft.
    let internal_destinations = if subnets.is_empty() {
        "127.0.0.0/8, 169.254.0.0/16".to_owned()
    } else {
        format!("127.0.0.0/8, 169.254.0.0/16, {}", subnets.join(", "))
    };
    // A network with its internet switched off: every *new* forwarded flow
    // out of it is dropped, whatever the per-VM egress policy says. Placed
    // after the established/related accept so a VM that something else is
    // allowed to reach (forwarded inbound SSH) can still answer, and before
    // the per-VM map so the network-level switch wins over the VM-level one.
    // DHCP/DNS keep working — those terminate on the gateway itself and
    // never traverse the forward hook.
    let offline = offline_subnet_cidrs(micro_networks);
    let offline_drop = if offline.is_empty() {
        String::new()
    } else {
        format!("\t\tip saddr {{ {} }} drop\n", offline.join(", "))
    };
    // The same two isolation rules for the second family. Rendered only when
    // a network actually has a prefix, so an IPv4-only host keeps exactly
    // the ruleset it had before dual-stack existed: with no v6 rule to match,
    // an IPv6 packet falls through to firecrab_egress's trailing drop.
    let cross_network_drop6 = if subnets6.is_empty() {
        String::new()
    } else {
        format!("\t\tip6 daddr {{ {} }} drop\n", subnets6.join(", "))
    };
    let offline6 = offline_subnet_cidrs6(micro_networks);
    let offline_drop6 = if offline6.is_empty() {
        String::new()
    } else {
        format!("\t\tip6 saddr {{ {} }} drop\n", offline6.join(", "))
    };
    let host_loopback: String = host_loopback_rules()
        .iter()
        .map(|rule| format!("\t\t{rule}\n"))
        .collect();
    Ok(format!(
        // L3: NAT + egress/ingress dispatch keyed by the VM's leased IP. Each
        // VM's `netdev` L2 table guarantees the source IP is genuine, so
        // keying L3 policy on `ip saddr` is safe even though the routed
        // packet's iifname is the bridge, not the individual TAP.
        "add table inet {TABLE_INET}\n\
         delete table inet {TABLE_INET}\n\
         table inet {TABLE_INET} {{\n\
         \tmap vm_egress {{\n\
         \t\ttype ipv4_addr : verdict\n\
         \t}}\n\
         \tmap vm_ingress {{\n\
         \t\ttype ipv4_addr : verdict\n\
         \t}}\n\
         \tmap vm_egress6 {{\n\
         \t\ttype ipv6_addr : verdict\n\
         \t}}\n\
         \tmap vm_ingress6 {{\n\
         \t\ttype ipv6_addr : verdict\n\
         \t}}\n\
         \tchain forward_dispatch {{\n\
         \t\ttype filter hook forward priority filter; policy accept;\n\
         {forward_dispatch}\
         \t}}\n\
         \tchain firecrab_egress {{\n\
         \t\tct state established,related accept\n\
         \t\tip daddr {{ {internal_destinations} }} drop\n\
         {offline_drop}\
         \t\tip saddr vmap @vm_egress\n\
         {cross_network_drop6}\
         {offline_drop6}\
         \t\tip6 saddr vmap @vm_egress6\n\
         \t\tdrop\n\
         \t}}\n\
         \tchain firecrab_ingress {{\n\
         \t\tct state established,related accept\n\
         \t\tip daddr vmap @vm_ingress\n\
         \t\tip6 daddr vmap @vm_ingress6\n\
         \t\tdrop\n\
         \t}}\n\
         \tchain {HOST_LOOPBACK_CHAIN} {{\n\
         \t\t{HOST_LOOPBACK_HOOK}\n\
         {host_loopback}\
         \t}}\n\
         {postrouting}\
         }}\n"
    ))
}

fn render_vm_policy_for_network(uplink: &str, policy: &VmPolicy, internet_enabled: bool) -> String {
    let tap = tap_name(policy.vm_id);
    let tag = policy.vm_id.simple();
    let l2_table = l2_table(policy.vm_id);
    let ip = policy.ipv4;
    let mac = policy.mac;
    let l2 = format!("add rule netdev {l2_table} l2");
    let eg = format!("add rule inet {TABLE_INET} vm_{tag}_eg");
    let in_ = format!("add rule inet {TABLE_INET} vm_{tag}_in");

    // Internet: a bare accept (reserved-dest drops live upstream in the
    // shared firecrab_egress chain). Isolated: no rule, so control returns
    // to firecrab_egress and its trailing drop denies; gateway-local DHCP/DNS
    // still works because that is the host input hook, not our forward chain.
    let egress_rule = match policy.egress {
        EgressPolicy::Internet => format!("{eg} accept\n"),
        EgressPolicy::Isolated => String::new(),
    };
    let ingress_rule = if policy.allow_host_ssh {
        format!("{in_} tcp dport 22 ct state new,established accept\n")
    } else {
        String::new()
    };

    // Dual-stack VM: IPv6 stops being a blanket-dropped ethertype, and its
    // leased address is pinned the way `ip saddr` is. Neighbor discovery,
    // DAD, MLD, and DHCPv6 are the exceptions — they run before the guest
    // owns the address, from the unspecified (`::`) or link-local source —
    // and they stay behind the `ether saddr` pin, so a VM still cannot
    // speak for another's MAC. Guest-originated Router Advertisements are
    // not in the set. Without an IPv6 lease none of this is rendered and
    // the VM keeps the IPv4-only posture it had before.
    let (l2_v6_exceptions, l2_ethertypes, l2_v6_pin, v6_map_elements) = match policy.ipv6 {
        Some(ipv6) => (
            format!(
                "{l2} ether saddr {mac} ip6 saddr :: icmpv6 type nd-neighbor-solicit accept\n\
                 {l2} ether saddr {mac} ip6 saddr fe80::/10 icmpv6 type {{ nd-neighbor-solicit, nd-neighbor-advert, nd-router-solicit, mld-listener-report, mld2-listener-report }} accept\n\
                 {l2} ether saddr {mac} ip6 saddr fe80::/10 udp dport 547 accept\n"
            ),
            format!("{l2} ether type != {{ ip, arp, ip6 }} drop\n"),
            format!("{l2} ether type ip6 ip6 saddr != {ipv6} drop\n"),
            format!(
                "add element inet {TABLE_INET} vm_egress6 {{ {ipv6} : jump vm_{tag}_eg }}\n\
                 add element inet {TABLE_INET} vm_ingress6 {{ {ipv6} : jump vm_{tag}_in }}\n"
            ),
        ),
        None => (
            String::new(),
            format!("{l2} ether type != {{ ip, arp }} drop\n"),
            String::new(),
            String::new(),
        ),
    };

    let mut dnat_prerouting_rules = String::new();
    let mut dnat_output_rules = String::new();
    let mut dnat_forward_accept_rules = String::new();
    for pf in policy.port_forwards.iter().filter(|_| internet_enabled) {
        let proto = if pf.protocol.eq_ignore_ascii_case("udp") {
            "udp"
        } else {
            "tcp"
        };
        let hp = pf.host_port;
        let gp = pf.guest_port;
        dnat_prerouting_rules.push_str(&format!(
            "add rule inet {TABLE_INET} vm_{tag}_dnat iifname \"{uplink}\" {proto} dport {hp} dnat ip to {ip}:{gp}\n"
        ));
        // `fib daddr type local` restricts this to packets the host itself
        // originated *to one of its own addresses* (127.0.0.1, its LAN/uplink
        // IP, ...). Without it, this output-hook rule matches every locally
        // generated packet on this port, including the host's own outbound
        // connections to unrelated remote hosts on the same port — hijacking
        // them to this VM instead of letting them leave normally.
        dnat_output_rules.push_str(&format!(
            "add rule inet {TABLE_INET} vm_{tag}_dnat_out fib daddr type local {proto} dport {hp} dnat ip to {ip}:{gp}\n"
        ));
        // The prerouting DNAT above only rewrites the destination; it does
        // not itself authorize forwarding. Without an explicit accept here,
        // an externally-initiated forwarded connection's first (NEW, not yet
        // established) packet falls through to firecrab_ingress's trailing
        // drop, so external port forwarding would never actually work.
        // `ct status dnat` keeps this scoped to traffic the rules above
        // actually redirected, not just anything hitting the guest port.
        dnat_forward_accept_rules
            .push_str(&format!("{in_} {proto} dport {gp} ct status dnat accept\n"));
    }

    // `add` then `delete` makes recreating the table idempotent; its base
    // chain sees every frame the VM sends, before the bridge switches it.
    // Its first rule: no frame from the VM to 127.0.0.0/8 goes on, before
    // any accept. Here an answer to the host still has the bridge address
    // as its destination, so the exception of the shared input chain
    // ([`host_loopback_rules`]) is not needed.
    format!(
        "add table netdev {l2_table}\n\
         delete table netdev {l2_table}\n\
         add table netdev {l2_table}\n\
         add chain netdev {l2_table} l2 {{ type filter hook ingress device \"{tap}\" priority -300; policy accept; }}\n\
         {l2} ether type ip ip daddr 127.0.0.0/8 drop\n\
         {l2} ether saddr {mac} ip saddr 0.0.0.0 udp sport 68 udp dport 67 accept\n\
         {l2} ether type arp arp operation request arp saddr ip 0.0.0.0 arp saddr ether {mac} accept\n\
         {l2_v6_exceptions}\
         {l2_ethertypes}\
         {l2} ether saddr != {mac} drop\n\
         {l2} ether type arp arp saddr ether != {mac} drop\n\
         {l2} ether type arp arp saddr ip != {ip} drop\n\
         {l2} ether type ip ip saddr != {ip} drop\n\
         {l2_v6_pin}\
         {l2} accept\n\
         add chain inet {TABLE_INET} vm_{tag}_eg\n\
         flush chain inet {TABLE_INET} vm_{tag}_eg\n\
         {egress_rule}\
         add element inet {TABLE_INET} vm_egress {{ {ip} : jump vm_{tag}_eg }}\n\
         add chain inet {TABLE_INET} vm_{tag}_in\n\
         flush chain inet {TABLE_INET} vm_{tag}_in\n\
         {ingress_rule}\
         {dnat_forward_accept_rules}\
         add element inet {TABLE_INET} vm_ingress {{ {ip} : jump vm_{tag}_in }}\n\
         {v6_map_elements}\
         add chain inet {TABLE_INET} vm_{tag}_dnat {{ type nat hook prerouting priority dstnat; policy accept; }}\n\
         flush chain inet {TABLE_INET} vm_{tag}_dnat\n\
         {dnat_prerouting_rules}\
         add chain inet {TABLE_INET} vm_{tag}_dnat_out {{ type nat hook output priority -100; policy accept; }}\n\
         flush chain inet {TABLE_INET} vm_{tag}_dnat_out\n\
         {dnat_output_rules}"
    )
}

/// Replaces a previously installed policy for the same VM in one nft
/// transaction. The old map elements must be deleted before their chains;
/// then the new chain and map entries can be installed without conflicting
/// with the old names or (when the lease changed) its old IPv4 map keys.
fn render_vm_policy_replacement(
    uplink: &str,
    previous: &VmPolicy,
    policy: &VmPolicy,
    internet_enabled: bool,
) -> String {
    debug_assert_eq!(previous.vm_id, policy.vm_id);
    format!(
        "{}{}",
        render_vm_policy_removal(previous.vm_id, previous.ipv4, previous.ipv6),
        render_vm_policy_for_network(uplink, policy, internet_enabled)
    )
}

/// Removes every object [`render_vm_policy_for_network`] created for `vm_id`, and nothing
/// else. Each map element is deleted before the chain it jumps to, so nft
/// never rejects a still-referenced chain.
fn render_vm_policy_removal(vm_id: Uuid, ipv4: Ipv4Addr, ipv6: Option<Ipv6Addr>) -> String {
    let l2_table = l2_table(vm_id);
    let tag = vm_id.simple();
    // Only a policy that installed v6 elements has any to delete; asking nft
    // to remove an element that was never added fails the whole transaction.
    let v6_elements = match ipv6 {
        Some(ipv6) => format!(
            "delete element inet {TABLE_INET} vm_egress6 {{ {ipv6} }}\n\
             delete element inet {TABLE_INET} vm_ingress6 {{ {ipv6} }}\n"
        ),
        None => String::new(),
    };
    // The L2 table goes with `add` + `delete`, so this succeeds even when the
    // TAP, and with it the kernel's hook, is already gone.
    format!(
        "add table netdev {l2_table}\n\
         delete table netdev {l2_table}\n\
         delete element inet {TABLE_INET} vm_egress {{ {ipv4} }}\n\
         {v6_elements}\
         delete chain inet {TABLE_INET} vm_{tag}_eg\n\
         delete element inet {TABLE_INET} vm_ingress {{ {ipv4} }}\n\
         delete chain inet {TABLE_INET} vm_{tag}_in\n\
         add chain inet {TABLE_INET} vm_{tag}_dnat {{ type nat hook prerouting priority dstnat; policy accept; }}\n\
         delete chain inet {TABLE_INET} vm_{tag}_dnat\n\
         add chain inet {TABLE_INET} vm_{tag}_dnat_out {{ type nat hook output priority -100; policy accept; }}\n\
         delete chain inet {TABLE_INET} vm_{tag}_dnat_out\n"
    )
}

/// `add table` before `delete table` makes removal idempotent even if the
/// table was never installed, without depending on nft's newer `destroy`.
/// The L2 tables come from `listing` because each VM has its own, and the
/// legacy `bridge` table must not be named on a kernel without that family.
fn render_remove_ruleset(listing: &str) -> String {
    format!(
        "add table inet {TABLE_INET}\n\
         delete table inet {TABLE_INET}\n\
         {}{}",
        render_stale_l2_removal(listing, &[]),
        crate::security_groups::render(&[], &[], listing)
    )
}

/// Cache equality alone says nothing about a firewall reloaded by another
/// service while the API was down. Read failures propagate to reconciliation.
async fn snapshot_matches(state: &FirewallState) -> Result<bool, FirewallError> {
    let Some(expected) = &state.kernel_snapshot else {
        return Ok(false);
    };
    Ok(*expected == read_owned_snapshot().await?)
}

async fn read_owned_snapshot() -> Result<Vec<serde_json::Value>, FirewallError> {
    let output = Command::new("nft")
        .args(["--json", "list", "ruleset"])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(FirewallError::Spawn)?;
    if !output.status.success() {
        return Err(FirewallError::NftFailed {
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    owned_snapshot(&output.stdout)
}

fn owned_snapshot(bytes: &[u8]) -> Result<Vec<serde_json::Value>, FirewallError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| FirewallError::InvalidSnapshot(error.to_string()))?;
    let objects = value["nftables"]
        .as_array()
        .ok_or_else(|| FirewallError::InvalidSnapshot("missing nftables array".to_owned()))?;
    let mut snapshot = Vec::new();
    for object in objects {
        let Some((kind, data)) = object.as_object().and_then(|object| object.iter().next()) else {
            return Err(FirewallError::InvalidSnapshot(
                "invalid nft object".to_owned(),
            ));
        };
        let table = if kind == "table" {
            &data["name"]
        } else {
            &data["table"]
        };
        let owned = match (data["family"].as_str(), table.as_str()) {
            (Some("inet"), Some(TABLE_INET)) | (Some("bridge"), Some(LEGACY_BRIDGE_TABLE)) => true,
            (Some("inet" | "bridge"), Some(crate::security_groups::TABLE)) => true,
            (Some("netdev"), Some(name)) => name.starts_with(L2_TABLE_PREFIX),
            _ => false,
        };
        if owned {
            let mut object = object.clone();
            object[kind].as_object_mut().unwrap().remove("handle");
            strip_counter_values(&mut object);
            snapshot.push(object);
        }
    }
    Ok(snapshot)
}

fn strip_counter_values(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(object) => {
            if let Some(serde_json::Value::Object(counter)) = object.get_mut("counter") {
                counter.remove("packets");
                counter.remove("bytes");
            }
            for child in object.values_mut() {
                strip_counter_values(child);
            }
        }
        serde_json::Value::Array(array) => {
            for child in array {
                strip_counter_values(child);
            }
        }
        _ => {}
    }
}

/// The tables the kernel has right now, as `nft list tables` prints them.
async fn list_tables() -> Result<String, FirewallError> {
    let output = Command::new("nft")
        .args(["list", "tables"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(FirewallError::Spawn)?;
    if !output.status.success() {
        return Err(FirewallError::NftFailed {
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Best-effort: insert iptables FORWARD ACCEPT rules for every Firecrab bridge
/// and iptables NAT MASQUERADE rules for every egress subnet. This coexists
/// with Docker and other tools that configure `iptables -P FORWARD DROP`: our
/// FORWARD ACCEPT rules are checked with `-C` first (idempotent) and appended
/// only if absent. All failures are silently ignored — the nftables path is
/// canonical; this is purely a compatibility shim for iptables-managed hosts.
async fn ensure_iptables_compat(bridges: &[String], egress: &[(String, String)]) {
    for bridge in bridges {
        for dir in ["-i", "-o"] {
            let already = Command::new("iptables")
                .args(["-C", "FORWARD", dir, bridge, "-j", "ACCEPT"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .map(|s| s.success())
                .unwrap_or(false);
            if !already {
                let _ = Command::new("iptables")
                    .args(["-A", "FORWARD", dir, bridge, "-j", "ACCEPT"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
            }
        }
    }
    for (subnet, oif) in egress {
        let already = Command::new("iptables")
            .args([
                "-t",
                "nat",
                "-C",
                "POSTROUTING",
                "-s",
                subnet,
                "-o",
                oif,
                "-j",
                "MASQUERADE",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if !already {
            let _ = Command::new("iptables")
                .args([
                    "-t",
                    "nat",
                    "-A",
                    "POSTROUTING",
                    "-s",
                    subnet,
                    "-o",
                    oif,
                    "-j",
                    "MASQUERADE",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    }
}

/// Removes the iptables rules [`ensure_iptables_compat`] added for a bridge
/// that is being torn down: its FORWARD ACCEPT rules and the NAT MASQUERADE
/// rules of the `networks` (CIDRs such as `172.31.77.0/24`) it served.
/// Best-effort; silently ignores errors (rule already absent, iptables not
/// available). Also drops host INPUT holes for that bridge.
pub async fn remove_iptables_forward_for_bridge(bridge: &str, networks: &[String]) {
    for dir in ["-i", "-o"] {
        let _ = Command::new("iptables")
            .args(["-D", "FORWARD", dir, bridge, "-j", "ACCEPT"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    remove_iptables_nat_for_networks(networks).await;
    crate::host_acl::remove_bridge(bridge).await;
}

/// Deletes the iptables NAT MASQUERADE rules [`ensure_iptables_compat`] added
/// for `networks`, whichever uplink each one names. A rule is ours only when
/// its source is exactly one of these networks, so a host rule for any other
/// subnet (Docker's, say) is never touched. Best-effort, like the rest of the
/// iptables shim.
async fn remove_iptables_nat_for_networks(networks: &[String]) {
    if networks.is_empty() {
        return;
    }
    let Ok(listing) = Command::new("iptables")
        .args(["-t", "nat", "-S", "POSTROUTING"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    else {
        return;
    };
    if !listing.status.success() {
        return;
    }
    for rule in masquerade_rules_for(&String::from_utf8_lossy(&listing.stdout), networks) {
        let _ = Command::new("iptables")
            .args(["-t", "nat", "-D", "POSTROUTING"])
            .args(&rule)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

/// The argument lists (after `-A POSTROUTING`) of every MASQUERADE rule in an
/// `iptables -S POSTROUTING` listing whose source is one of `networks`.
fn masquerade_rules_for(listing: &str, networks: &[String]) -> Vec<Vec<String>> {
    listing
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if words.next()? != "-A" || words.next()? != "POSTROUTING" {
                return None;
            }
            let rule: Vec<String> = words.map(str::to_owned).collect();
            let source = rule
                .windows(2)
                .find(|pair| pair[0] == "-s")
                .map(|pair| pair[1].as_str())?;
            let masquerades = rule
                .windows(2)
                .any(|pair| pair[0] == "-j" && pair[1] == "MASQUERADE");
            (masquerades && networks.iter().any(|network| network == source)).then_some(rule)
        })
        .collect()
}

/// Applies `ruleset` as a single atomic transaction: `nft -f -` accepts the
/// whole script as one netlink batch, so a mid-script failure leaves the
/// previous ruleset untouched instead of partially applying.
async fn run_nft(ruleset: &str) -> Result<(), FirewallError> {
    let mut child = Command::new("nft")
        .arg("-f")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(FirewallError::Spawn)?;

    let mut stdin = child.stdin.take().expect("stdin was piped");
    stdin
        .write_all(ruleset.as_bytes())
        .await
        .map_err(FirewallError::WriteStdin)?;
    drop(stdin);

    let output = child
        .wait_with_output()
        .await
        .map_err(FirewallError::Spawn)?;
    if !output.status.success() {
        return Err(FirewallError::NftFailed {
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use firecrab_helper_protocol::network::{Ipv6AddressMode, MicroNetworkIpv6Spec};

    use super::*;
    use core::assert_matches;

    fn sample_network(id: u128, gateway: &str, prefix: u8) -> MicroNetworkSpec {
        MicroNetworkSpec {
            dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
            micro_network_id: Uuid::from_u128(id),
            gateway: gateway.parse().unwrap(),
            prefix,
            internet_enabled: true,
            uplink: None,
            ipv6: None,
        }
    }

    fn dual_stack_network(
        id: u128,
        gateway: &str,
        prefix: u8,
        v6_gateway: &str,
        address_mode: Ipv6AddressMode,
    ) -> MicroNetworkSpec {
        MicroNetworkSpec {
            ipv6: Some(MicroNetworkIpv6Spec {
                gateway: v6_gateway.parse().unwrap(),
                prefix: 64,
                address_mode,
            }),
            ..sample_network(id, gateway, prefix)
        }
    }

    #[test]
    fn a_dual_stack_network_gets_ip6_maps_and_nat66() {
        let network = dual_stack_network(
            0x1234,
            "172.31.0.1",
            24,
            "fd00:1234:5678:9abc::1",
            Ipv6AddressMode::Slaac,
        );
        let ruleset = render_apply_ruleset("eth0", &[network]).unwrap();

        // The v6 policy maps mirror their v4 counterparts.
        assert!(ruleset.contains("map vm_egress6"));
        assert!(ruleset.contains("map vm_ingress6"));
        assert!(ruleset.contains("type ipv6_addr : verdict"));
        assert!(ruleset.contains("ip6 saddr vmap @vm_egress6"));
        assert!(ruleset.contains("ip6 daddr vmap @vm_ingress6"));
        // A ULA prefix is not routable off-host, so it is masqueraded.
        assert!(ruleset.contains(
            "ip6 saddr fd00:1234:5678:9abc::/64 oifname \"eth0\" jump firecrab_postrouting"
        ));
    }

    #[test]
    fn a_global_prefix_egresses_without_nat66() {
        let network = dual_stack_network(
            0x1234,
            "172.31.0.1",
            24,
            "2001:db8:1::1",
            Ipv6AddressMode::Slaac,
        );
        let ruleset = render_apply_ruleset("eth0", &[network]).unwrap();

        // Publicly routable: forwarded with the VM's own source address.
        assert!(!ruleset.contains("ip6 saddr 2001:db8:1::/64 oifname"));
        // The policy path is still wired up — only the translation is absent.
        assert!(ruleset.contains("ip6 saddr vmap @vm_egress6"));
    }

    #[test]
    fn an_ipv4_only_network_renders_no_v6_nat_or_isolation_rules() {
        let ruleset =
            render_apply_ruleset("eth0", &[sample_network(0x1234, "172.31.0.1", 24)]).unwrap();
        assert!(!ruleset.contains("ip6 saddr fd"));
        assert!(!ruleset.contains("ip6 daddr {"));
    }

    #[test]
    fn traffic_routed_between_dual_stack_micro_networks_is_dropped_for_v6_too() {
        let networks = [
            dual_stack_network(
                0x1234,
                "172.31.0.1",
                24,
                "fd00:1::1",
                Ipv6AddressMode::Slaac,
            ),
            dual_stack_network(
                0x5678,
                "172.32.0.1",
                24,
                "fd00:2::1",
                Ipv6AddressMode::Dhcpv6,
            ),
        ];
        let ruleset = render_apply_ruleset("eth0", &networks).unwrap();
        assert!(ruleset.contains("ip6 daddr { fd00:1::/64, fd00:2::/64 } drop"));
    }

    #[test]
    fn a_dual_stack_network_with_the_internet_off_drops_v6_egress_too() {
        let offline = MicroNetworkSpec {
            internet_enabled: false,
            ..dual_stack_network(
                0x1234,
                "172.31.0.1",
                24,
                "fd00:1::1",
                Ipv6AddressMode::Slaac,
            )
        };
        let ruleset = render_apply_ruleset("eth0", &[offline]).unwrap();
        assert!(ruleset.contains("ip6 saddr { fd00:1::/64 } drop"));
        assert!(!ruleset.contains("ip6 saddr fd00:1::/64 oifname"));
    }

    #[test]
    fn every_micro_network_gets_its_own_dispatch_and_nat_rules() {
        let networks = [
            sample_network(0x1234, "172.31.0.1", 24),
            sample_network(0x5678, "172.32.0.1", 24),
        ];
        let ruleset = render_apply_ruleset("eth0", &networks).unwrap();

        // No dispatch for the default bridge; only the host loopback chain
        // names it.
        assert!(!ruleset.contains("iifname \"fcbr0\" jump"));
        assert!(!ruleset.contains("oifname \"fcbr0\""));

        for network in networks {
            let bridge = network.bridge_name();
            assert!(ruleset.contains(&format!("iifname \"{bridge}\" jump firecrab_egress")));
            assert!(ruleset.contains(&format!("oifname \"{bridge}\" jump firecrab_ingress")));
            assert!(ruleset.contains(&format!(
                "ip saddr {} oifname \"eth0\" jump firecrab_postrouting",
                network.subnet_cidr()
            )));
        }
        // All of them masquerade through the one shared chain, plus the
        // loopback-source rule for host-local port forwards.
        assert_eq!(ruleset.matches("masquerade").count(), 2);
    }

    #[test]
    fn loopback_masquerade_is_scoped_to_vm_subnets_only() {
        // A prior version of this rule masqueraded every 127.0.0.0/8-sourced
        // packet unconditionally, which also caught ordinary host loopback
        // traffic (e.g. systemd-resolved's 127.0.0.53 stub) and broke host
        // DNS resolution. It must stay scoped to `ip daddr <vm subnets>` so
        // it only ever touches traffic actually headed into a Firecrab VM.
        let networks = [sample_network(0x1234, "172.31.0.1", 24)];
        let ruleset = render_apply_ruleset("eth0", &networks).unwrap();
        assert!(ruleset.contains("ip saddr 127.0.0.0/8 ip daddr { 172.31.0.0/24 } masquerade"));

        let ruleset_empty = render_apply_ruleset("eth0", &[]).unwrap();
        assert!(!ruleset_empty.contains("ip saddr 127.0.0.0/8"));
    }

    #[test]
    fn traffic_routed_between_micro_networks_is_dropped() {
        let networks = [
            sample_network(0x1234, "172.31.0.1", 24),
            sample_network(0x5678, "172.32.0.1", 24),
        ];
        let ruleset = render_apply_ruleset("eth0", &networks).unwrap();
        // Every Firecrab subnet is a denied destination for routed traffic,
        // so one MicroNetwork cannot reach another even though the host has
        // a connected route to both and ip_forward is on.
        assert!(ruleset.contains(
            "ip daddr { 127.0.0.0/8, 169.254.0.0/16, 172.31.0.0/24, 172.32.0.0/24 } drop"
        ));
    }

    #[test]
    fn neighbor_discovery_stays_on_its_bridge_before_egress_dispatch() {
        let mut network = dual_stack_network(
            0x1234,
            "172.31.0.1",
            24,
            "fd00:1::1",
            Ipv6AddressMode::Slaac,
        );
        network.internet_enabled = false;
        let bridge = network.bridge_name();
        let ruleset = render_apply_ruleset("eth0", &[network]).unwrap();
        let neighbor = format!(
            "iifname \"{bridge}\" oifname \"{bridge}\" icmpv6 type {{ nd-neighbor-solicit, nd-neighbor-advert }} return"
        );
        let dispatch = format!("iifname \"{bridge}\" jump firecrab_egress");
        assert!(ruleset.find(&neighbor).unwrap() < ruleset.find(&dispatch).unwrap());
        assert!(!ruleset.contains("nd-router-advert"));
        assert!(ruleset.contains("ip6 saddr { fd00:1::/64 } drop"));
        assert!(ruleset.contains("ip6 saddr vmap @vm_egress6"));
        let ipv4_only =
            render_apply_ruleset("eth0", &[sample_network(0x5678, "172.32.0.1", 24)]).unwrap();
        assert!(!ipv4_only.contains("nd-neighbor"));
    }

    #[test]
    fn two_internet_networks_render_distinct_oifname_rules() {
        let eth0_net = MicroNetworkSpec {
            uplink: Some("eth0".to_owned()),
            ..sample_network(0x1234, "172.31.0.1", 24)
        };
        let eth1_net = MicroNetworkSpec {
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x5678, "172.32.0.1", 24)
        };
        let ruleset = render_apply_ruleset("wlan0", &[eth0_net, eth1_net]).unwrap();
        assert!(
            ruleset.contains("ip saddr 172.31.0.0/24 oifname \"eth0\" jump firecrab_postrouting")
        );
        assert!(
            ruleset.contains("ip saddr 172.32.0.0/24 oifname \"eth1\" jump firecrab_postrouting")
        );
        assert!(!ruleset.contains("oifname \"wlan0\" jump firecrab_postrouting"));
        // Shared masquerade chain plus the loopback-hairpin rule.
        assert_eq!(ruleset.matches("masquerade").count(), 2);
        assert_eq!(ruleset.matches("chain firecrab_postrouting").count(), 1);
    }

    #[test]
    fn omitted_uplink_uses_the_default_detect_uplink_value() {
        let auto = sample_network(0x1234, "172.31.0.1", 24);
        let chosen = MicroNetworkSpec {
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x5678, "172.32.0.1", 24)
        };
        let ruleset = render_apply_ruleset("wlan0", &[auto, chosen]).unwrap();
        assert!(
            ruleset.contains("ip saddr 172.31.0.0/24 oifname \"wlan0\" jump firecrab_postrouting")
        );
        assert!(
            ruleset.contains("ip saddr 172.32.0.0/24 oifname \"eth1\" jump firecrab_postrouting")
        );
    }

    #[test]
    fn a_network_with_the_internet_off_is_neither_masqueraded_nor_forwarded() {
        let offline = MicroNetworkSpec {
            internet_enabled: false,
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x1234, "172.31.0.1", 24)
        };
        let online = sample_network(0x5678, "172.32.0.1", 24);
        let ruleset = render_apply_ruleset("eth0", &[offline.clone(), online]).unwrap();

        // No NAT for it: its addresses are never translated, even if a
        // per-network uplink was stored.
        assert!(!ruleset.contains("ip saddr 172.31.0.0/24 oifname"));
        assert!(!ruleset.contains("oifname \"eth1\" jump firecrab_postrouting"));
        // And nothing new leaves it at L3 regardless of per-VM egress policy.
        assert!(ruleset.contains("ip saddr { 172.31.0.0/24 } drop"));
        // The drop lands after the established/related accept, so a VM that
        // is reachable from outside can still answer.
        let accept = ruleset.find("ct state established,related accept").unwrap();
        assert!(accept < ruleset.find("ip saddr { 172.31.0.0/24 } drop").unwrap());

        // Its bridge and DHCP range are untouched — the network still exists,
        // it just has no way out.
        assert!(ruleset.contains(&format!(
            "iifname \"{}\" jump firecrab_egress",
            offline.bridge_name()
        )));
        // The other network is unaffected.
        assert!(
            ruleset.contains("ip saddr 172.32.0.0/24 oifname \"eth0\" jump firecrab_postrouting")
        );
    }

    #[test]
    fn switching_the_internet_off_changes_the_ruleset_so_it_gets_re_applied() {
        // FirewallState compares the rendered text verbatim, so a toggle that
        // rendered identically would silently never reach nft.
        let online = sample_network(0x1234, "172.31.0.1", 24);
        let offline = MicroNetworkSpec {
            internet_enabled: false,
            ..online.clone()
        };
        assert_ne!(
            render_apply_ruleset("eth0", &[online]).unwrap(),
            render_apply_ruleset("eth0", &[offline]).unwrap()
        );
    }

    #[test]
    fn ruleset_only_declares_the_owned_inet_table() {
        let ruleset = render_apply_ruleset("eth0", &[]).unwrap();
        assert!(ruleset.contains("table inet firecrab"));
        // The bridge family is absent on some kernels (WSL2), so it is never named.
        assert!(!ruleset.contains("bridge firecrab"));
        // Never a blanket flush of the whole host ruleset.
        assert!(!ruleset.contains("flush ruleset"));
    }

    /// The rules a [`HOST_LOOPBACK_CHAIN`] needs for one bridge name pattern,
    /// in the order they must appear.
    fn expected_loopback_rules(bridge: &str) -> [String; 2] {
        [
            format!(
                "iifname \"{bridge}\" ip daddr 127.0.0.0/8 ct direction reply ct status dnat accept"
            ),
            format!("iifname \"{bridge}\" ip daddr 127.0.0.0/8 drop"),
        ]
    }

    #[test]
    fn packets_from_every_firecrab_bridge_never_reach_host_loopback() {
        let wildcard = format!("{MICRO_NETWORK_BRIDGE_PREFIX}*");
        // With no network and with one: the chain never depends on the list.
        for networks in [Vec::new(), vec![sample_network(0x1234, "172.31.0.1", 24)]] {
            let ruleset = render_apply_ruleset("eth0", &networks).unwrap();
            let chain = ruleset
                .find(&format!("\tchain {HOST_LOOPBACK_CHAIN} {{\n"))
                .expect("host loopback chain");
            let body = &ruleset[chain..];
            let body = &body[..body.find("\t}\n").unwrap()];
            assert!(body.contains("type filter hook input priority filter; policy accept;"));
            for bridge in [crate::bridge::BRIDGE_NAME, wildcard.as_str()] {
                let [answer, drop] = expected_loopback_rules(bridge);
                // Answers of a port forward the host itself opened pass
                // first; everything else to 127.0.0.0/8 is dropped.
                let answer_at = body.find(&answer).unwrap_or_else(|| panic!("{body}"));
                let drop_at = body.find(&drop).unwrap_or_else(|| panic!("{body}"));
                assert!(answer_at < drop_at, "{body}");
            }
            // Only our bridges: no rule without an interface match.
            for line in body.lines().filter(|line| line.contains("127.0.0.0/8")) {
                assert!(line.trim_start().starts_with("iifname \""), "{line}");
            }
        }
    }

    #[test]
    fn host_loopback_chain_is_added_to_the_shared_table_without_recreating_it() {
        // Written when the helper starts: VMs that already run keep their
        // policies, so the shared table and its maps must stay as they are.
        let ruleset = render_host_loopback_install();
        assert!(ruleset.starts_with(&format!("add table inet {TABLE_INET}\n")));
        assert!(!ruleset.contains("delete"), "{ruleset}");
        assert!(ruleset.contains(&format!(
            "add chain inet {TABLE_INET} {HOST_LOOPBACK_CHAIN} {{ type filter hook input priority filter; policy accept; }}\n\
             flush chain inet {TABLE_INET} {HOST_LOOPBACK_CHAIN}\n"
        )));
        let wildcard = format!("{MICRO_NETWORK_BRIDGE_PREFIX}*");
        for bridge in [crate::bridge::BRIDGE_NAME, wildcard.as_str()] {
            for rule in expected_loopback_rules(bridge) {
                assert!(
                    ruleset.contains(&format!(
                        "add rule inet {TABLE_INET} {HOST_LOOPBACK_CHAIN} {rule}\n"
                    )),
                    "{ruleset}"
                );
            }
        }
    }

    #[test]
    fn global_ruleset_dispatches_bridge_traffic_from_accept_policy_base_chains() {
        let network = sample_network(0x1234, "172.31.0.1", 24);
        let ruleset = render_apply_ruleset("eth0", std::slice::from_ref(&network)).unwrap();
        assert!(ruleset.contains("policy accept"));
        let bridge = network.bridge_name();
        assert!(ruleset.contains(&format!("iifname \"{bridge}\" jump firecrab_egress")));
        assert!(ruleset.contains(&format!("oifname \"{bridge}\" jump firecrab_ingress")));
        assert!(
            ruleset.contains("ip saddr 172.31.0.0/24 oifname \"eth0\" jump firecrab_postrouting")
        );
        assert!(ruleset.contains("masquerade"));
    }

    #[test]
    fn global_ruleset_default_denies_egress_and_ingress_and_reserved_dests() {
        let ruleset = render_apply_ruleset("eth0", &[]).unwrap();
        // firecrab_egress: reserved destinations dropped, then per-VM map,
        // then a trailing drop (default deny for anything not accepted).
        assert!(ruleset.contains("ip daddr { 127.0.0.0/8, 169.254.0.0/16 } drop"));
        assert!(ruleset.contains("ip saddr vmap @vm_egress"));
        assert!(ruleset.contains("ip daddr vmap @vm_ingress"));
        // Both dispatch chains must end in drop.
        assert_eq!(ruleset.matches("\t\tdrop\n").count(), 2);
    }

    #[test]
    fn global_ruleset_allows_east_west_within_a_micro_network() {
        let first = sample_network(0x1234, "172.31.0.1", 24);
        let second = sample_network(0x5678, "172.32.0.1", 24);
        let bridge = first.bridge_name();
        let ruleset = render_apply_ruleset("eth0", &[first, second]).unwrap();
        let local = format!(
            "iifname \"{bridge}\" oifname \"{bridge}\" ip saddr 172.31.0.0/24 ip daddr 172.31.0.0/24 return"
        );
        assert!(
            ruleset.find(&local).unwrap()
                < ruleset
                    .find(&format!("iifname \"{bridge}\" jump firecrab_egress"))
                    .unwrap()
        );
        assert!(ruleset.contains("172.31.0.0/24, 172.32.0.0/24 } drop"));
        assert!(!ruleset.contains("ip saddr 172.31.0.0/24 ip daddr 172.32.0.0/24 accept"));
    }

    #[test]
    fn global_ruleset_recreates_only_the_owned_inet_table() {
        let ruleset = render_apply_ruleset("eth0", &[]).unwrap();
        assert!(ruleset.contains("add table inet firecrab\ndelete table inet firecrab"));
        assert_eq!(ruleset.matches("delete table").count(), 1);
        assert!(!ruleset.contains("flush ruleset"));
    }

    #[test]
    fn malformed_uplink_names_are_rejected_before_touching_nft() {
        for bad in [
            "",
            "eth0\"; flush ruleset #",
            "way-too-long-interface-name",
            "eth0/foo",
            "lo",
            "fct0",
            "mnb0",
        ] {
            let result = render_apply_ruleset(bad, &[]);
            assert_matches!(result, Err(FirewallError::InvalidUplinkName(_)));
        }
        let bad_spec = MicroNetworkSpec {
            uplink: Some("eth0;id".to_owned()),
            ..sample_network(0x1234, "172.31.0.1", 24)
        };
        let result = render_apply_ruleset("eth0", &[bad_spec]);
        assert_matches!(result, Err(FirewallError::InvalidUplinkName(_)));
    }

    #[test]
    fn remove_ruleset_deletes_only_the_owned_tables_idempotently() {
        let listing = "table inet firecrab\n\
                       table bridge firecrab_l2\n\
                       table netdev firecrab_l2_00000000000000000000000000001234\n\
                       table inet filter\n";
        let ruleset = render_remove_ruleset(listing);
        assert!(ruleset.contains("add table inet firecrab\ndelete table inet firecrab"));
        assert!(ruleset.contains("delete table bridge firecrab_l2\n"));
        assert!(
            ruleset.contains("delete table netdev firecrab_l2_00000000000000000000000000001234\n")
        );
        assert!(
            !ruleset.contains("filter"),
            "foreign tables are never touched"
        );
    }

    #[test]
    fn a_kernel_without_the_bridge_family_is_never_asked_about_it() {
        // WSL2's kernel lists no bridge tables, and naming one fails the
        // whole transaction there.
        let ruleset = render_remove_ruleset("table inet firecrab\n");
        assert!(!ruleset.contains("bridge"));
    }

    #[test]
    fn stale_l2_removal_keeps_desired_vms_and_drops_the_rest() {
        let desired = sample_policy(EgressPolicy::Internet, false);
        let kept = l2_table(desired.vm_id);
        let orphan = l2_table(Uuid::from_u128(0x9999));
        let listing = format!(
            "table inet firecrab\ntable netdev {kept}\ntable netdev {orphan}\ntable bridge firecrab_l2\n"
        );
        let removal = render_stale_l2_removal(&listing, std::slice::from_ref(&desired));
        assert!(removal.contains(&format!("delete table netdev {orphan}\n")));
        assert!(removal.contains("delete table bridge firecrab_l2\n"));
        assert!(!removal.contains(&kept));
        assert!(!removal.contains("inet"));
    }

    #[test]
    fn stale_l2_removal_ignores_foreign_and_malformed_names() {
        let listing = "table netdev other_l2_1\n\
                       table bridge filter\n\
                       table netdev firecrab_l2_x;flush\n\
                       garbage line\n\
                       table\n";
        assert_eq!(render_stale_l2_removal(listing, &[]), "");
    }

    #[test]
    fn only_vms_whose_tap_exists_are_installed() {
        let with_tap = sample_policy(EgressPolicy::Internet, false);
        let without_tap = VmPolicy {
            vm_id: Uuid::from_u128(0x9999),
            ..with_tap.clone()
        };
        let present = tap_name(with_tap.vm_id);
        let installable =
            installable_policies(&[with_tap.clone(), without_tap], |tap| tap == present);
        assert_eq!(installable, [with_tap]);
    }

    #[test]
    fn a_missing_sys_class_net_entry_means_no_tap() {
        assert!(!tap_exists("fct-does-not-exist"));
    }

    fn sample_policy(egress: EgressPolicy, allow_host_ssh: bool) -> VmPolicy {
        VmPolicy {
            security_group: None,
            vm_id: Uuid::from_u128(0x1234),
            ipv4: Ipv4Addr::new(172, 30, 0, 42),
            ipv6: None,
            mac: "02:fc:aa:bb:cc:dd".parse().unwrap(),
            egress,
            allow_host_ssh,
            port_forwards: Vec::new(),
        }
    }

    #[test]
    fn l2_rules_hook_the_vms_own_tap_before_the_bridge() {
        let policy = sample_policy(EgressPolicy::Internet, false);
        let ruleset = render_vm_policy_for_network("eth0", &policy, true);
        let table = l2_table(policy.vm_id);
        let tap = tap_name(policy.vm_id);
        assert!(ruleset.contains(&format!(
            "add chain netdev {table} l2 {{ type filter hook ingress device \"{tap}\" priority -300; policy accept; }}"
        )));
        assert!(ruleset.contains(&format!("add rule netdev {table} l2 ether saddr != ")));
        assert!(!ruleset.contains("bridge"), "{ruleset}");
    }

    #[test]
    fn vm_policy_pins_l2_source_to_the_lease_and_blocks_ipv6_vlan() {
        let policy = sample_policy(EgressPolicy::Internet, false);
        let ruleset = render_vm_policy_for_network("eth0", &policy, true);
        let mac = "02:fc:aa:bb:cc:dd";
        // Spoofed source MAC / ARP sender / IPv4 source are all dropped.
        assert!(ruleset.contains(&format!("ether saddr != {mac} drop")));
        assert!(ruleset.contains(&format!("ether type arp arp saddr ether != {mac} drop")));
        assert!(ruleset.contains("ether type arp arp saddr ip != 172.30.0.42 drop"));
        assert!(ruleset.contains("ether type ip ip saddr != 172.30.0.42 drop"));
        // Non-IPv4/ARP ethertypes (IPv6, VLAN) are dropped.
        assert!(ruleset.contains("ether type != { ip, arp } drop"));
    }

    #[test]
    fn a_vm_tap_drops_frames_to_loopback_before_any_accept() {
        for policy in [
            sample_policy(EgressPolicy::Internet, false),
            sample_policy(EgressPolicy::Isolated, true),
            dual_stack_policy(),
        ] {
            let ruleset = render_vm_policy_for_network("eth0", &policy, true);
            let l2 = format!("add rule netdev {} l2", l2_table(policy.vm_id));
            let drop = ruleset
                .find(&format!("{l2} ether type ip ip daddr 127.0.0.0/8 drop\n"))
                .unwrap_or_else(|| panic!("{ruleset}"));
            let first_accept = ruleset
                .lines()
                .filter(|line| line.starts_with(&l2) && line.ends_with(" accept"))
                .map(|line| ruleset.find(line).unwrap())
                .min()
                .unwrap();
            assert!(drop < first_accept, "{ruleset}");
            assert!(drop < ruleset.find(&format!("{l2} accept\n")).unwrap());
        }
    }

    fn dual_stack_policy() -> VmPolicy {
        VmPolicy {
            ipv6: Some("fd00:1::5".parse().unwrap()),
            ..sample_policy(EgressPolicy::Internet, false)
        }
    }

    #[test]
    fn a_dual_stack_vm_policy_pins_its_v6_source_the_way_it_pins_v4() {
        let policy = dual_stack_policy();
        let tag = policy.vm_id.simple();
        let ruleset = render_vm_policy_for_network("eth0", &policy, true);

        // IPv6 frames are no longer dropped wholesale for this VM...
        assert!(ruleset.contains("ether type != { ip, arp, ip6 } drop"));
        // ...but only its own leased address may source them.
        assert!(ruleset.contains("ether type ip6 ip6 saddr != fd00:1::5 drop"));
        // Neighbor discovery, DAD, MLD, and DHCPv6 run from the
        // link-local/unspecified address, which no lease can cover; the MAC
        // pin above still applies. Guest-originated RAs stay dropped.
        assert!(ruleset.contains("ip6 saddr :: icmpv6 type nd-neighbor-solicit accept"));
        assert!(ruleset.contains("ip6 saddr fe80::/10 icmpv6 type"));
        assert!(ruleset.contains("udp dport 547 accept"));
        assert!(!ruleset.contains("nd-router-advert"));
        // L3 verdicts are reachable through the v6 maps.
        assert!(ruleset.contains(&format!(
            "add element inet firecrab vm_egress6 {{ fd00:1::5 : jump vm_{tag}_eg }}"
        )));
        assert!(ruleset.contains(&format!(
            "add element inet firecrab vm_ingress6 {{ fd00:1::5 : jump vm_{tag}_in }}"
        )));
    }

    #[test]
    fn an_ipv4_only_vm_policy_still_drops_every_v6_frame() {
        let ruleset = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, false),
            true,
        );
        assert!(ruleset.contains("ether type != { ip, arp } drop"));
        assert!(!ruleset.contains("vm_egress6"));
    }

    #[test]
    fn removing_a_dual_stack_policy_deletes_its_v6_map_elements() {
        let policy = dual_stack_policy();
        let ruleset = render_vm_policy_removal(policy.vm_id, policy.ipv4, policy.ipv6);
        assert!(ruleset.contains("delete element inet firecrab vm_egress6 { fd00:1::5 }"));
        assert!(ruleset.contains("delete element inet firecrab vm_ingress6 { fd00:1::5 }"));
    }

    #[test]
    fn removing_an_ipv4_only_policy_touches_no_v6_map() {
        let policy = sample_policy(EgressPolicy::Internet, false);
        let ruleset = render_vm_policy_removal(policy.vm_id, policy.ipv4, None);
        assert!(!ruleset.contains("vm_egress6"));
        assert!(!ruleset.contains("vm_ingress6"));
    }

    #[test]
    fn vm_policy_allows_only_the_two_dhcp_exceptions() {
        let ruleset = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, false),
            true,
        );
        // DHCP discover/request from an unconfigured client (src 0.0.0.0).
        assert!(ruleset.contains(
            "ether saddr 02:fc:aa:bb:cc:dd ip saddr 0.0.0.0 udp sport 68 udp dport 67 accept"
        ));
        // ARP address-conflict probe (sender ip 0.0.0.0), sender mac still checked.
        assert!(ruleset.contains(
            "ether type arp arp operation request arp saddr ip 0.0.0.0 arp saddr ether 02:fc:aa:bb:cc:dd accept"
        ));
    }

    #[test]
    fn internet_egress_accepts_but_isolated_falls_through_to_default_drop() {
        let internet = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, false),
            true,
        );
        let tag = Uuid::from_u128(0x1234).simple();
        assert!(internet.contains(&format!("add rule inet firecrab vm_{tag}_eg accept")));

        let isolated = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Isolated, false),
            true,
        );
        // Isolated leaves the egress chain empty (no accept rule for it).
        assert!(!isolated.contains(&format!("add rule inet firecrab vm_{tag}_eg accept")));
        // But the chain and its dispatch element still exist.
        assert!(isolated.contains(&format!("add chain inet firecrab vm_{tag}_eg")));
        assert!(isolated.contains("add element inet firecrab vm_egress { 172.30.0.42 : jump"));
    }

    #[test]
    fn host_ssh_is_allowed_only_when_requested() {
        let tag = Uuid::from_u128(0x1234).simple();
        let with_ssh = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, true),
            true,
        );
        assert!(with_ssh.contains(&format!(
            "add rule inet firecrab vm_{tag}_in tcp dport 22 ct state new,established accept"
        )));

        let without = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, false),
            true,
        );
        assert!(!without.contains("tcp dport 22"));
    }

    #[test]
    fn port_forwarding_renders_dnat_rules() {
        let tag = Uuid::from_u128(0x1234).simple();
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy.port_forwards = vec![
            firecrab_helper_protocol::network::PortForwardSpec {
                host_port: 8080,
                guest_port: 80,
                protocol: "tcp".to_owned(),
            },
            firecrab_helper_protocol::network::PortForwardSpec {
                host_port: 5353,
                guest_port: 53,
                protocol: "udp".to_owned(),
            },
        ];
        let ruleset = render_vm_policy_for_network("eth0", &policy, true);
        assert!(ruleset.contains(&format!(
            "add chain inet firecrab vm_{tag}_dnat {{ type nat hook prerouting priority dstnat; policy accept; }}"
        )));
        assert!(ruleset.contains(&format!(
            "add chain inet firecrab vm_{tag}_dnat_out {{ type nat hook output priority -100; policy accept; }}"
        )));
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_dnat iifname \"eth0\" tcp dport 8080 dnat ip to 172.30.0.42:80"
        )));
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_dnat_out fib daddr type local tcp dport 8080 dnat ip to 172.30.0.42:80"
        )));
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_dnat iifname \"eth0\" udp dport 5353 dnat ip to 172.30.0.42:53"
        )));
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_dnat_out fib daddr type local udp dport 5353 dnat ip to 172.30.0.42:53"
        )));
        // Forwarded traffic is only useful once it's actually allowed through
        // the per-VM ingress chain; without this, external clients hitting
        // the forwarded port would be dropped by firecrab_ingress.
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_in tcp dport 80 ct status dnat accept"
        )));
        assert!(ruleset.contains(&format!(
            "add rule inet firecrab vm_{tag}_in udp dport 53 ct status dnat accept"
        )));
    }

    #[test]
    fn dnat_output_rule_only_matches_the_hosts_own_addresses() {
        // Without `fib daddr type local`, this output-hook rule would
        // redirect *every* locally generated packet on the host port,
        // including the host's own unrelated outbound connections to a
        // remote host that happens to use the same destination port.
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy.port_forwards = vec![firecrab_helper_protocol::network::PortForwardSpec {
            host_port: 8080,
            guest_port: 80,
            protocol: "tcp".to_owned(),
        }];
        let ruleset = render_vm_policy_for_network("eth0", &policy, true);
        assert!(
            ruleset.contains("vm_")
                && ruleset.contains("_dnat_out fib daddr type local tcp dport 8080")
        );
    }

    #[test]
    fn port_forward_dnat_follows_the_vms_network_uplink() {
        let network = MicroNetworkSpec {
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x1234, "172.31.0.1", 24)
        };
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy.ipv4 = Ipv4Addr::new(172, 31, 0, 42);
        policy.port_forwards = vec![firecrab_helper_protocol::network::PortForwardSpec {
            host_port: 8080,
            guest_port: 80,
            protocol: "tcp".to_owned(),
        }];
        let base = render_apply_ruleset("eth0", std::slice::from_ref(&network)).unwrap();
        let ruleset = render_reconciled_ruleset(
            &base,
            "eth0",
            std::slice::from_ref(&network),
            std::slice::from_ref(&policy),
        );
        assert!(ruleset.contains("iifname \"eth1\" tcp dport 8080"));
        assert!(!ruleset.contains("iifname \"eth0\" tcp dport 8080"));
    }

    #[test]
    fn port_forwards_are_omitted_when_the_network_internet_is_off() {
        let offline = MicroNetworkSpec {
            internet_enabled: false,
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x1234, "172.31.0.1", 24)
        };
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy.ipv4 = Ipv4Addr::new(172, 31, 0, 42);
        policy.port_forwards = vec![firecrab_helper_protocol::network::PortForwardSpec {
            host_port: 8080,
            guest_port: 80,
            protocol: "tcp".to_owned(),
        }];
        let base = render_apply_ruleset("eth0", std::slice::from_ref(&offline)).unwrap();
        let ruleset = render_reconciled_ruleset(
            &base,
            "eth0",
            std::slice::from_ref(&offline),
            std::slice::from_ref(&policy),
        );
        assert!(!ruleset.contains("dnat ip to 172.31.0.42:80"), "{ruleset}");
        assert!(
            !ruleset.contains("tcp dport 80 ct status dnat accept"),
            "{ruleset}"
        );
        assert!(
            ruleset.contains("ip saddr { 172.31.0.0/24 } drop"),
            "{ruleset}"
        );
    }

    #[test]
    fn port_forward_prerouting_dnat_is_scoped_to_the_uplink() {
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy.port_forwards = vec![firecrab_helper_protocol::network::PortForwardSpec {
            host_port: 8080,
            guest_port: 80,
            protocol: "tcp".to_owned(),
        }];
        let ruleset = render_vm_policy_for_network("wan0", &policy, true);
        // Prerouting DNAT only matches traffic arriving on the uplink, so
        // routed traffic between VMs (or any other host-forwarded traffic)
        // hitting the same destination port cannot be hijacked to this VM.
        assert!(
            ruleset.contains("vm_") && ruleset.contains("_dnat iifname \"wan0\" tcp dport 8080")
        );
    }

    #[test]
    fn vm_policy_objects_are_namespaced_so_replacing_one_vm_cannot_touch_another() {
        let a = render_vm_policy_for_network(
            "eth0",
            &sample_policy(EgressPolicy::Internet, false),
            true,
        );
        let tag_a = Uuid::from_u128(0x1234).simple();
        let tag_b = Uuid::from_u128(0x9999).simple();
        // A's rendered ruleset only ever names A's objects.
        assert!(a.contains(&format!("firecrab_l2_{tag_a}")));
        assert!(!a.contains(&format!("{tag_b}")));
        // Per-VM apply recreates A's own L2 table and flushes only A's
        // named inet chains, never a shared table.
        assert!(!a.contains("flush table"));
        assert!(a.contains(&format!(
            "add table netdev firecrab_l2_{tag_a}\ndelete table netdev firecrab_l2_{tag_a}\n"
        )));
        assert!(a.contains(&format!("flush chain inet firecrab vm_{tag_a}_eg")));
    }

    #[test]
    fn reconciled_ruleset_keeps_desired_vms_and_drops_orphans() {
        let desired = sample_policy(EgressPolicy::Internet, false);
        let orphan = VmPolicy {
            vm_id: Uuid::from_u128(0x9999),
            ipv4: Ipv4Addr::new(172, 30, 0, 40),
            ..desired.clone()
        };
        let base = render_apply_ruleset("eth0", &[]).unwrap();
        let ruleset = render_reconciled_ruleset(&base, "eth0", &[], std::slice::from_ref(&desired));

        assert!(ruleset.contains("delete table inet firecrab"));
        assert!(ruleset.contains(&format!("vm_{}", desired.vm_id.simple())));
        assert!(ruleset.contains(&desired.ipv4.to_string()));
        assert!(!ruleset.contains(&format!("vm_{}", orphan.vm_id.simple())));
        assert!(!ruleset.contains(&orphan.ipv4.to_string()));
    }

    #[test]
    fn replacement_removes_the_old_policy_before_adding_the_new_one() {
        let previous = sample_policy(EgressPolicy::Internet, false);
        let replacement = VmPolicy {
            ipv4: Ipv4Addr::new(172, 30, 0, 43),
            egress: EgressPolicy::Isolated,
            allow_host_ssh: true,
            ..previous.clone()
        };
        let ruleset = render_vm_policy_replacement("eth0", &previous, &replacement, true);

        let old_element = ruleset
            .find("delete element inet firecrab vm_egress { 172.30.0.42 }")
            .expect("the old IP map key is removed");
        let new_chain = ruleset
            .find("add chain netdev firecrab_l2_")
            .expect("the replacement starts by adding new chains");
        let new_element = ruleset
            .find("add element inet firecrab vm_egress { 172.30.0.43 : jump")
            .expect("the new IP map key is installed");

        assert!(old_element < new_chain);
        assert!(new_chain < new_element);
    }

    #[test]
    fn removal_deletes_map_elements_before_their_chains() {
        let vm = Uuid::from_u128(0x1234);
        let ruleset = render_vm_policy_removal(vm, Ipv4Addr::new(172, 30, 0, 42), None);
        let tag = vm.simple();
        // The TAP may already be gone, so the L2 table is removed idempotently.
        assert!(ruleset.starts_with(&format!(
            "add table netdev firecrab_l2_{tag}\ndelete table netdev firecrab_l2_{tag}\n"
        )));

        let eg_elem = ruleset
            .find("delete element inet firecrab vm_egress")
            .unwrap();
        let eg_chain = ruleset
            .find(&format!("delete chain inet firecrab vm_{tag}_eg"))
            .unwrap();
        assert!(
            eg_elem < eg_chain,
            "egress element must be deleted before its chain"
        );
    }

    #[test]
    fn unknown_egress_policy_id_is_rejected() {
        assert_eq!(
            EgressPolicy::from_id("internet"),
            Some(EgressPolicy::Internet)
        );
        assert_eq!(
            EgressPolicy::from_id("isolated"),
            Some(EgressPolicy::Isolated)
        );
        assert_eq!(EgressPolicy::from_id("0.0.0.0/0"), None);
        assert_eq!(EgressPolicy::from_id("wide-open"), None);
    }

    #[test]
    fn resolved_uplink_uses_the_matching_network_or_falls_back() {
        let auto = sample_network(0x1234, "172.31.0.1", 24);
        let pinned = MicroNetworkSpec {
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x5678, "172.32.0.1", 24)
        };
        let networks = [auto, pinned];
        assert_eq!(
            resolved_uplink("wlan0", &networks, Ipv4Addr::new(172, 31, 0, 42)),
            "wlan0"
        );
        assert_eq!(
            resolved_uplink("wlan0", &networks, Ipv4Addr::new(172, 32, 0, 9)),
            "eth1"
        );
        assert_eq!(
            resolved_uplink("wlan0", &networks, Ipv4Addr::new(10, 0, 0, 1)),
            "wlan0"
        );
    }

    #[test]
    fn reconciled_ruleset_uses_the_vms_network_uplink() {
        let network = MicroNetworkSpec {
            uplink: Some("eth1".to_owned()),
            ..sample_network(0x1234, "172.30.0.1", 24)
        };
        let mut policy = sample_policy(EgressPolicy::Internet, false);
        policy
            .port_forwards
            .push(firecrab_helper_protocol::network::PortForwardSpec {
                host_port: 18080,
                guest_port: 80,
                protocol: "tcp".to_owned(),
            });
        let base = render_apply_ruleset("eth0", std::slice::from_ref(&network)).unwrap();
        let ruleset = render_reconciled_ruleset(&base, "eth0", &[network], &[policy]);
        assert!(
            ruleset.contains("iifname \"eth1\" tcp dport 18080"),
            "{ruleset}"
        );
        assert!(
            !ruleset.contains("iifname \"eth0\" tcp dport 18080"),
            "{ruleset}"
        );
    }

    const NAT_LISTING: &str = "-P POSTROUTING ACCEPT\n\
        -A POSTROUTING -s 172.31.77.0/24 -o eth0 -j MASQUERADE\n\
        -A POSTROUTING -s 172.31.78.0/24 -o eth0 -j MASQUERADE\n\
        -A POSTROUTING -s 172.17.0.0/16 ! -o docker0 -j MASQUERADE\n\
        -A POSTROUTING -s 172.31.77.0/24 -o eth1 -j MASQUERADE\n\
        -A POSTROUTING -s 172.31.79.0/24 -o eth0 -j RETURN\n";

    #[test]
    fn masquerade_cleanup_matches_only_the_given_networks_and_the_masquerade_target() {
        let rules = masquerade_rules_for(NAT_LISTING, &["172.31.77.0/24".to_owned()]);
        // Both uplinks of the one network, nothing else: not another subnet,
        // not Docker's rule, not a different target.
        assert_eq!(
            rules,
            vec![
                vec!["-s", "172.31.77.0/24", "-o", "eth0", "-j", "MASQUERADE"],
                vec!["-s", "172.31.77.0/24", "-o", "eth1", "-j", "MASQUERADE"],
            ]
        );
    }

    #[test]
    fn masquerade_cleanup_takes_every_network_it_is_given() {
        let networks = ["172.31.77.0/24".to_owned(), "172.31.78.0/24".to_owned()];
        assert_eq!(masquerade_rules_for(NAT_LISTING, &networks).len(), 3);
    }

    #[test]
    fn masquerade_cleanup_does_not_match_a_longer_or_shorter_prefix() {
        assert!(masquerade_rules_for(NAT_LISTING, &["172.31.77.0/16".to_owned()]).is_empty());
        assert!(masquerade_rules_for(NAT_LISTING, &["172.31.77.0/25".to_owned()]).is_empty());
        assert!(masquerade_rules_for(NAT_LISTING, &[]).is_empty());
        assert!(masquerade_rules_for("", &["172.31.77.0/24".to_owned()]).is_empty());
    }

    #[tokio::test]
    async fn desired_cache_without_a_kernel_snapshot_cannot_skip_verification() {
        let actor = FirewallActor::new();
        let state = actor.state.lock().await;
        assert!(!snapshot_matches(&state).await.unwrap());
    }

    fn snapshot_fixture() -> serde_json::Value {
        serde_json::json!({"nftables": [
            {"metainfo": {"version": "1.1.0"}},
            {"table": {"family": "inet", "name": "firecrab", "handle": 1}},
            {"chain": {"family": "inet", "table": "firecrab", "name": "forward", "policy": "drop", "handle": 2}},
            {"rule": {"family": "inet", "table": "firecrab", "chain": "forward", "handle": 3,
                "expr": [{"counter": {"packets": 5, "bytes": 100}}, {"drop": null}]}},
            {"map": {"family": "inet", "table": "firecrab", "name": "vm_egress", "elem": [["172.30.0.2", {"jump": {"target": "vm_eg"}}]]}},
            {"table": {"family": "inet", "name": "host_admin", "handle": 4}}
        ]})
    }

    #[test]
    fn firewall_snapshot_ignores_counters_handles_and_unrelated_host_rules() {
        let original = snapshot_fixture();
        let mut changed = original.clone();
        changed["nftables"][0]["metainfo"]["version"] = "different".into();
        changed["nftables"][1]["table"]["handle"] = 99.into();
        changed["nftables"][3]["rule"]["expr"][0]["counter"]["packets"] = 900.into();
        changed["nftables"][3]["rule"]["expr"][0]["counter"]["bytes"] = 9000.into();
        changed["nftables"][5]["table"]["name"] = "another_admin_table".into();
        assert_eq!(
            owned_snapshot(&serde_json::to_vec(&original).unwrap()).unwrap(),
            owned_snapshot(&serde_json::to_vec(&changed).unwrap()).unwrap()
        );
    }

    #[test]
    fn firewall_snapshot_detects_rule_map_chain_and_table_drift() {
        let original = snapshot_fixture();
        let expected = owned_snapshot(&serde_json::to_vec(&original).unwrap()).unwrap();
        for index in 1..=4 {
            let mut changed = original.clone();
            changed["nftables"].as_array_mut().unwrap().remove(index);
            assert_ne!(
                expected,
                owned_snapshot(&serde_json::to_vec(&changed).unwrap()).unwrap()
            );
        }
        let mut changed = original;
        changed["nftables"][3]["rule"]["expr"][1] = serde_json::json!({"accept": null});
        assert_ne!(
            expected,
            owned_snapshot(&serde_json::to_vec(&changed).unwrap()).unwrap()
        );
        assert!(owned_snapshot(br#"{}"#).is_err());
        assert!(owned_snapshot(b"not json").is_err());
    }

    #[test]
    fn firewall_snapshot_keeps_the_host_loopback_chain() {
        // A changed or missing loopback rule must count as drift, so the
        // next reconcile writes the shared table again.
        let original = serde_json::json!({"nftables": [
            {"table": {"family": "inet", "name": TABLE_INET, "handle": 1}},
            {"chain": {"family": "inet", "table": TABLE_INET, "name": HOST_LOOPBACK_CHAIN,
                "type": "filter", "hook": "input", "prio": 0, "policy": "accept", "handle": 2}},
            {"rule": {"family": "inet", "table": TABLE_INET, "chain": HOST_LOOPBACK_CHAIN,
                "handle": 3, "expr": [{"drop": null}]}}
        ]});
        let expected = owned_snapshot(&serde_json::to_vec(&original).unwrap()).unwrap();
        assert_eq!(expected.len(), 3);
        for index in 1..=2 {
            let mut changed = original.clone();
            changed["nftables"].as_array_mut().unwrap().remove(index);
            assert_ne!(
                expected,
                owned_snapshot(&serde_json::to_vec(&changed).unwrap()).unwrap()
            );
        }
    }

    #[test]
    fn adding_a_micro_network_changes_the_rendered_ruleset() {
        // What `ensure_firewall`'s short-circuit compares is this text, so a
        // network set that renders differently is exactly what makes it
        // re-apply rather than skip.
        let without = render_apply_ruleset("eth0", &[]).unwrap();
        let with =
            render_apply_ruleset("eth0", &[sample_network(0x1234, "172.31.0.1", 24)]).unwrap();
        assert_ne!(without, with);
    }

    #[tokio::test]
    async fn remove_vm_policy_is_a_no_op_when_nothing_was_applied() {
        // No applied_vms entry -> returns Ok without ever invoking nft.
        let actor = FirewallActor::new();
        assert!(
            remove_vm_policy(&actor, Uuid::from_u128(0x1234))
                .await
                .is_ok()
        );
    }
}
