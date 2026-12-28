use std::time::Duration;

use super::*;
use crate::persistence::vm_networks::{Card, CardEdit};

pub(crate) fn checked_lease(state: &AppState, card: Card) -> Result<(Lease, SubnetSpec), String> {
    let lease = state.store.card_lease(card).map_err(|e| e.to_string())?;
    let subnet = state
        .store
        .micro_network(card.network_id)
        .map_err(|e| e.to_string())?
        .and_then(|network| SubnetSpec::from_micro_network(&network))
        .ok_or("Missing network or invalid subnet")?;
    if subnet.host_address(&lease.ipv4.to_string()).is_err()
        || subnet.ipv6_for(lease.ipv4, lease.mac) != lease.ipv6
    {
        return Err("Lease and network do not match".into());
    }
    Ok((lease, subnet))
}

pub(super) fn start_plan(
    state: &AppState,
    vm: &VmRecord,
    request: Uuid,
) -> Result<Vec<CardEdit>, AppError> {
    let cards = state
        .store
        .cards(vm)
        .map_err(|_| AppError::internal(request))?;
    if cards.len() == 1 {
        return Ok(Vec::new());
    }
    let mut edits = Vec::new();
    for card in cards {
        let (_, subnet) = checked_lease(state, card).map_err(|_| {
            AppError::conflict(
                "lease_mismatch",
                "A card does not have a valid lease on its network",
                request,
            )
        })?;
        crate::network_policy::validate_selection(
            state,
            card.group,
            Some(card.network_id),
            request,
        )?;
        edits.push(CardEdit {
            card,
            subnet,
            ipv4: None,
        });
    }
    if networks::primary(state, &edits, request)?.id == vm.id {
        edits.clear();
    }
    Ok(edits)
}

fn policy(state: &AppState, vm: Uuid, card: Card, lease: Lease) -> Result<VmPolicySpec, String> {
    let port_forwards = if card.id == vm {
        state
            .store
            .list_vm_port_forwards(vm)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|pf| firecrab_helper_protocol::network::PortForwardSpec {
                host_port: pf.host_port,
                guest_port: pf.guest_port,
                protocol: pf.protocol.to_string(),
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(VmPolicySpec {
        vm_id: card.id,
        ipv4: lease.ipv4,
        ipv6: lease.ipv6,
        mac: lease.mac,
        egress_policy: card.egress.id().to_owned(),
        allow_host_ssh: false,
        port_forwards,
        security_group: crate::network_policy::resolve(
            &state.store,
            card.group,
            Some(card.network_id),
        )?,
    })
}

pub(super) fn policies(state: &AppState) -> Result<Vec<VmPolicySpec>, String> {
    let vms = state.store.load_all().map_err(|e| e.to_string())?;
    let mut policies = Vec::new();
    for vm in vms.into_values() {
        let cards = match state.store.card_rows(&vm) {
            Ok(cards) => cards,
            Err(error) => {
                tracing::error!(vm_id=%vm.id,%error,"cannot read extra network cards");
                vec![Ok(Card::primary(&vm))]
            }
        };
        if !(vm.state.has_live_runtime()
            || (cards.iter().flatten().any(|card| card.group.is_some())
                && crate::network_policy::vm_is_active(state, &vm).map_err(|e| e.to_string())?))
        {
            continue;
        }
        for card in cards {
            let card = match card {
                Ok(card) => card,
                Err(error) => {
                    tracing::error!(vm_id=%vm.id,%error,"cannot read network card");
                    continue;
                }
            };
            match checked_lease(state, card)
                .and_then(|(lease, _)| policy(state, vm.id, card, lease))
            {
                Ok(spec) => policies.push(spec),
                Err(error) => {
                    tracing::error!(vm_id=%vm.id,card_id=%card.id,%error,"cannot restore network card policy")
                }
            }
        }
    }
    policies.sort_by_key(|p| p.vm_id);
    Ok(policies)
}

pub(super) async fn attach(state: &AppState, vm: &VmRecord) -> Result<Vec<VmNetwork>, String> {
    let mut cards = state.store.cards(vm).map_err(|e| e.to_string())?;
    cards.sort_by_key(|c| c.id != vm.id);
    for card in &cards {
        checked_lease(state, *card)?;
    }
    crate::handlers::micro_networks::ensure_all_networks_locked(state).await?;
    let mut interfaces = Vec::new();
    for card in cards {
        interfaces.push(attach_card(state, vm.id, card).await?);
    }
    Ok(interfaces)
}

async fn attach_card(state: &AppState, vm: Uuid, card: Card) -> Result<VmNetwork, String> {
    let mut conflicts = HashSet::new();
    loop {
        let (lease, subnet) = checked_lease(state, card)?;
        let spec = policy(state, vm, card, lease)?;
        let tap_name = state
            .network
            .create_tap(card.id, card.network_id)
            .await
            .map_err(|e| format!("tap creation failed: {e}"))?;
        let result = state
            .network
            .apply_vm_policy(
                &lease,
                card.egress,
                false,
                spec.port_forwards,
                spec.security_group,
            )
            .await;
        let Err(error) = result else {
            return Ok(VmNetwork {
                tap_name,
                guest_mac: lease.mac,
                ipv4: lease.ipv4,
                prefix: subnet.prefix,
                ipv6: lease.ipv6,
            });
        };
        let detail = error.to_string();
        if !is_firewall_ip_conflict(&detail)
            || !conflicts.insert(lease.ipv4)
            || conflicts.len() > MAX_FIREWALL_IP_CONFLICT_RECOVERIES
        {
            return Err(format!(
                "firewall policy application failed: {}",
                describe_policy_apply_error(lease.ipv4, &detail)
            ));
        }
        remove_card(state, card.id).await;
        // A tunnel connection can hold this lock for minutes while all VM starts wait.
        let pipe = tokio::time::timeout(
            Duration::from_secs(5),
            crate::handlers::pipe::MUTATIONS.lock(),
        )
        .await;
        if pipe.is_ok() {
            let addresses = networks::addresses(&lease).collect::<Vec<_>>();
            if let Err(error) =
                networks::check_references(state, &addresses, RequestId(Uuid::new_v4())).await
            {
                if error.code() == "address_in_route" {
                    return Err(error.description());
                }
                tracing::warn!(
                    card_id=%card.id, failure_code=error.code(),
                    "reference check failed during address conflict recovery"
                );
            }
        } else {
            tracing::warn!(
                card_id=%card.id,
                "Pipe is busy, skipping reference check during address conflict recovery"
            );
        }
        let store = state.store.clone();
        let unavailable = conflicts.clone();
        tokio::task::spawn_blocking(move || store.rotate_lease(card.id, subnet, &unavailable))
            .await
            .map_err(|e| format!("lease rotation task failed: {e}"))?
            .map_err(|e| format!("could not rotate conflicted IPv4 lease: {e}"))?;
        drop(pipe);
        state
            .vm_notices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(vm)
            .or_default()
            .network_warning = Some(VmNetworkWarning::AddressTaken);
        sync_dhcp_leases(state).await?;
    }
}

async fn remove_card(state: &AppState, id: Uuid) {
    if let Err(error) = state.network.remove_vm_policy(id).await {
        tracing::warn!(card_id=%id,%error,"failed to remove firewall policy");
    }
    if let Err(error) = state.network.delete_tap(id).await {
        tracing::warn!(card_id=%id,%error,"failed to delete TAP");
    }
}

pub(super) async fn remove(state: &AppState, vm_id: Uuid) {
    let ids = state.store.card_ids(vm_id).unwrap_or_else(|error| {
        tracing::error!(%vm_id,%error,"cannot read extra network card IDs");
        vec![vm_id]
    });
    for id in ids {
        remove_card(state, id).await;
    }
}
