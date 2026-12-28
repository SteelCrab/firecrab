use std::net::IpAddr;

use super::*;
use crate::handlers::pipe;
use crate::persistence::vm_networks::{Card, CardEdit};
use firecrab_api_types::{VmNetworkLock, VmNetworkLockKind, VmNetworkResponse, VmNetworkUpdate};
use firecrab_helper_protocol::pipe::{Operation, QuickTunnelTarget};

pub(super) const MAX: u8 = 4;

pub(super) fn response(
    state: &AppState,
    vm: &VmRecord,
    primary: Option<&Lease>,
) -> Option<Vec<VmNetworkResponse>> {
    state
        .store
        .cards(vm)
        .ok()?
        .into_iter()
        .map(|card| {
            let lease = if card.id == vm.id {
                *primary?
            } else {
                state.store.card_lease(card).ok()?
            };
            Some(VmNetworkResponse {
                network_id: card.network_id,
                ipv4: lease.ipv4.to_string(),
                ipv6: lease.ipv6.map(|ip| ip.to_string()),
                mac: lease.mac.to_string(),
                internet: card.egress == EgressPolicy::Internet,
                security_group_id: card.group,
            })
        })
        .collect()
}

pub(super) fn setup_busy(state: &AppState, id: Uuid) -> Result<bool, PersistenceError> {
    Ok(state
        .store
        .setup_for_vm(id)?
        .is_some_and(|job| state.workspace_setups.is_busy(&job)))
}

pub(super) fn lock(
    state: &AppState,
    vm: &VmRecord,
) -> Result<Option<VmNetworkLock>, PersistenceError> {
    let (kind, name) = if !state.store.is_user_vm(vm)? || state.store.vm_has_service_owner(vm.id)? {
        (VmNetworkLockKind::Firecrab, None)
    } else if let Some(name) = state.store.vm_stack_name(vm.id)? {
        (VmNetworkLockKind::Stack, Some(name))
    } else if setup_busy(state, vm.id)? {
        (VmNetworkLockKind::Setup, None)
    } else {
        return Ok(None);
    };
    Ok(Some(VmNetworkLock { kind, name }))
}

pub(super) fn setup_running(request: Uuid) -> AppError {
    AppError::conflict(
        "setup_running",
        "Wait for workspace setup to finish before editing this VM",
        request,
    )
}

pub(super) fn stack_managed(name: String, request: Uuid) -> AppError {
    AppError::conflict("stack_managed", "Change this VM through its stack", request)
        .with_field("stack", name)
}

fn editable(state: &AppState, vm: &VmRecord, request: Uuid) -> Result<(), AppError> {
    if let Some(lock) = lock(state, vm).map_err(|_| AppError::internal(request))? {
        return Err(match lock.kind {
            VmNetworkLockKind::Stack => stack_managed(lock.name.unwrap_or_default(), request),
            VmNetworkLockKind::Setup => setup_running(request),
            _ => AppError::conflict(
                "vm_managed",
                "Change this VM through its owning service or pool",
                request,
            ),
        });
    }
    if crate::network_policy::vm_is_active(state, vm).map_err(|_| AppError::internal(request))? {
        return Err(AppError::conflict(
            "network_in_use",
            "Stop the VM and wait for its previous runtime to exit before changing its network or address",
            request,
        ));
    }
    Ok(())
}

fn field(name: &str, message: impl Into<String>, request: Uuid) -> AppError {
    AppError::validation(BTreeMap::from([(name.to_owned(), message.into())]), request)
}

pub(super) fn legacy(vm: &VmRecord, req: &UpdateVmResourcesRequest) -> Vec<VmNetworkUpdate> {
    vec![VmNetworkUpdate {
        network_id: req.micro_network_id.unwrap_or(vm.micro_network_id),
        internet: req.egress_policy == EgressPolicy::Internet,
        ipv4: req.ipv4.clone(),
        security_group_id: req.security_group_id,
    }]
}

#[derive(Default)]
pub(super) struct Plan {
    pub cards: Vec<CardEdit>,
    pub departing: Vec<IpAddr>,
}

pub(super) fn addresses(lease: &Lease) -> impl Iterator<Item = IpAddr> {
    std::iter::once(IpAddr::V4(lease.ipv4)).chain(lease.ipv6.map(IpAddr::V6))
}

fn same(update: &VmNetworkUpdate, card: &Card, lease: &Lease) -> bool {
    card.network_id == update.network_id
        && update.internet == (card.egress == EgressPolicy::Internet)
        && update
            .security_group_id
            .is_none_or(|group| group == card.group)
        && update
            .ipv4
            .as_ref()
            .is_none_or(|ip| ip == &lease.ipv4.to_string())
}

pub(super) fn prepare(
    state: &AppState,
    vm: &VmRecord,
    updates: &[VmNetworkUpdate],
    legacy: bool,
    request: Uuid,
) -> Result<Plan, AppError> {
    let fail = || AppError::internal(request);
    let mut seen = HashSet::new();
    if !(1..=usize::from(MAX)).contains(&updates.len())
        || updates.iter().any(|item| !seen.insert(item.network_id))
    {
        return Err(field(
            "networks",
            "Choose one to four different networks",
            request,
        ));
    }
    let cards = state.store.cards(vm).map_err(|_| fail())?;
    if legacy && cards.len() > 1 {
        return Err(AppError::conflict(
            "multiple_networks",
            "This VM has several networks. Use PUT /api/vms/{id}/networks to change its address or network",
            request,
        ));
    }
    let old = cards
        .iter()
        .map(|card| state.store.card_lease(*card).map(|lease| (*card, lease)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| fail())?;
    if updates.len() == old.len() && updates.iter().zip(&old).all(|(u, (c, l))| same(u, c, l)) {
        return Ok(Plan::default());
    }
    editable(state, vm, request)?;
    let networks = state.store.list_micro_networks().map_err(|_| fail())?;
    let mut plan = Plan::default();
    for update in updates {
        let network = networks
            .iter()
            .find(|n| n.id == update.network_id)
            .ok_or_else(|| field("microNetworkId", "MicroNetwork does not exist", request))?;
        let subnet = SubnetSpec::from_micro_network(network).ok_or_else(fail)?;
        let previous = cards
            .iter()
            .find(|card| card.network_id == update.network_id);
        let card = Card {
            id: previous.map_or_else(Uuid::new_v4, |c| c.id),
            network_id: network.id,
            egress: if update.internet {
                EgressPolicy::Internet
            } else {
                EgressPolicy::Isolated
            },
            group: update
                .security_group_id
                .unwrap_or_else(|| previous.and_then(|c| c.group)),
        };
        plan.cards.push(CardEdit {
            card,
            subnet,
            ipv4: None,
        });
    }
    for (edit, update) in plan.cards.iter_mut().zip(updates) {
        if let Some(value) = &update.ipv4 {
            let ip = edit
                .subnet
                .host_address(value)
                .map_err(|e| field("ipv4", e.to_string(), request))?;
            if state
                .store
                .address_in_use(ip, edit.card.id)
                .map_err(|_| fail())?
            {
                return Err(ipam_error(IpamError::AddressTaken, request));
            }
            edit.ipv4 = Some(ip);
        }
    }
    let mut additions = updates
        .iter()
        .filter(|item| !cards.iter().any(|c| c.network_id == item.network_id));
    for (card, lease) in old {
        if let Some(edit) = plan.cards.iter().find(|edit| edit.card.id == card.id) {
            if edit.ipv4.is_none_or(|ip| ip == lease.ipv4) {
                continue;
            }
        } else {
            let replacement = additions.next();
            if let Some(group) = card.group
                && replacement.is_some_and(|u| u.security_group_id != Some(None))
            {
                let name = state
                    .store
                    .security_group(group)
                    .map_err(|_| fail())?
                    .map_or_else(|| group.to_string(), |g| g.name);
                return Err(AppError::conflict(
                    "security_group_in_use",
                    "Detach the security group before moving this card",
                    request,
                )
                .with_field("securityGroupId", name));
            }
        }
        plan.departing.extend(addresses(&lease));
    }
    // Keep the VM's MAC allocation identity when moving its only card.
    if cards.len() == 1 && plan.cards.len() == 1 {
        plan.cards[0].card.id = vm.id;
    }
    for edit in &plan.cards {
        crate::network_policy::validate_selection(
            state,
            edit.card.group,
            Some(edit.card.network_id),
            request,
        )?;
    }
    Ok(plan)
}

pub(super) fn primary(
    state: &AppState,
    cards: &[CardEdit],
    request: Uuid,
) -> Result<Card, AppError> {
    for edit in cards {
        if edit.card.egress == EgressPolicy::Internet
            && state
                .store
                .micro_network(edit.card.network_id)
                .map_err(|_| AppError::internal(request))?
                .is_some_and(|n| n.internet_enabled)
        {
            return Ok(edit.card);
        }
    }
    cards
        .first()
        .map(|edit| edit.card)
        .ok_or_else(|| AppError::internal(request))
}

pub(super) fn ipam_error(error: IpamError, request: Uuid) -> AppError {
    match error {
        IpamError::AddressTaken => AppError::conflict(
            "address_taken",
            "Another VM already uses this address",
            request,
        ),
        IpamError::PoolExhausted { .. } | IpamError::MacPoolExhausted => {
            field("microNetworkId", error.to_string(), request)
        }
        _ => AppError::internal(request),
    }
}

pub(super) async fn check_references(
    state: &AppState,
    departing: &[IpAddr],
    request: RequestId,
) -> Result<Vec<String>, AppError> {
    let Json(snapshot) = pipe::call(&state.network, Operation::Inspect, request).await?;
    if let Some(config) = snapshot.config {
        let check = |name: &str, upstreams: &[std::net::SocketAddr]| {
            if let Some(upstream) = upstreams
                .iter()
                .find(|a| departing.contains(&a.ip().to_canonical()))
            {
                return Err(AppError::conflict(
                    "address_in_route",
                    "Change the route or tunnel before releasing this address",
                    request.0,
                )
                .with_field("route", format!("{name} uses {upstream}")));
            }
            Ok(())
        };
        for route in config.routes {
            check(&route.host, &route.upstreams)?;
        }
        if let Some(tunnel) = config.quick_tunnel {
            check("Quick Tunnel", &tunnel.upstreams)?;
        }
        for tunnel in config.quick_tunnels {
            if let QuickTunnelTarget::Apps { upstreams } = tunnel.target {
                check(&tunnel.name, &upstreams)?;
            }
        }
    }
    let mut warnings = Vec::new();
    for group in state
        .store
        .list_security_groups()
        .map_err(|_| AppError::internal(request.0))?
    {
        for (i, rule) in group.rules.iter().enumerate() {
            if departing.iter().any(|ip| {
                let prefix = if ip.is_ipv4() { 32 } else { 128 };
                rule.peer_cidr == format!("{ip}/{prefix}")
            }) {
                warnings.push(format!(
                    "Security group {} rule {} still refers to {}",
                    group.name,
                    i + 1,
                    rule.peer_cidr
                ));
            }
        }
    }
    Ok(warnings)
}
