//! Network attachments are read as a unit. The API accepts the entire list,
//! so never synthesize a missing card or a missing internet policy.
use super::*;
use firecrab_api_types::{UpdateVmNetworksRequest, VmNetworkLockKind, VmNetworkUpdate};
use std::{collections::HashSet, net::Ipv4Addr};

pub(super) const OLDER_SERVICE: &str = "update the Firecrab service before changing networks";

#[derive(Debug, Clone)]
pub struct Choice {
    target: String,
    address: Option<Ipv4Addr>,
    internet: Option<bool>,
}

impl std::str::FromStr for Choice {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, String> {
        let mut parts = value.split(',');
        let Some(target) = parts.next().filter(|s| !s.is_empty()) else {
            return Err("provide a network name or id".into());
        };
        let mut choice = Self {
            target: target.into(),
            address: None,
            internet: None,
        };
        for option in parts {
            match option.split_once('=') {
                Some(("address", ip)) if choice.address.is_none() => {
                    choice.address = Some(ip.parse().map_err(|_| "use an IPv4 address")?)
                }
                Some(("internet", on @ ("on" | "off"))) if choice.internet.is_none() => {
                    choice.internet = Some(on == "on")
                }
                _ => return Err("use NAME[,address=IPV4][,internet=on|off]".into()),
            }
        }
        Ok(choice)
    }
}

fn find<'a>(
    networks: &'a [MicroNetworkResponse],
    name: &str,
) -> Result<&'a MicroNetworkResponse, Error> {
    let id = name.parse::<Uuid>().ok();
    let mut matches = networks
        .iter()
        .filter(|n| id.map_or(n.name == name, |id| n.id == id));
    match (matches.next(), matches.next()) {
        (Some(n), None) => Ok(n),
        (None, _) => Err(Error::NetworkNotFound(name.into())),
        _ => Err(Error::AmbiguousNetwork(name.into())),
    }
}

pub(super) fn more(vm: &VmResponse) -> usize {
    vm.networks
        .as_ref()
        .map_or(0, |n| n.len().saturating_sub(1))
}

pub(super) fn describe(vm: &VmResponse) -> String {
    let mut text = String::new();
    if let Some(cards) = &vm.networks {
        for card in cards {
            let address = &card.ipv4;
            let internet = if card.internet { "on" } else { "off" };
            let _ = writeln!(
                text,
                "  network:   {}  {address}  internet {internet}",
                card.network_id
            );
        }
    }
    if let Some(ip) = &vm.guest_ipv4 {
        let _ = writeln!(text, "  warning:   the sandbox still uses {ip}");
    }
    text
}

pub(super) fn check_lock(vm: &VmResponse) -> Result<(), Error> {
    let Some(lock) = &vm.network_lock else {
        return Ok(());
    };
    Err(Error::Update(match lock.kind {
        VmNetworkLockKind::Stack => format!(
            "the stack {} manages this VM",
            lock.name.as_deref().unwrap_or("-")
        ),
        VmNetworkLockKind::Setup => "setup is still running".into(),
        VmNetworkLockKind::Firecrab => "Firecrab manages the networks of this VM".into(),
        VmNetworkLockKind::Unknown => "the networks of this VM are locked".into(),
    }))
}

pub(super) fn restore(vm: &VmResponse) -> UpdateVmNetworksRequest {
    let networks = vm
        .networks
        .iter()
        .flatten()
        .map(|n| VmNetworkUpdate {
            network_id: n.network_id,
            ipv4: Some(n.ipv4.clone()),
            internet: n.internet,
            security_group_id: Some(n.security_group_id),
        })
        .collect();
    UpdateVmNetworksRequest { networks }
}

pub(super) fn network_changes(
    vm: &VmResponse,
    client: &ApiClient,
    choices: &[Choice],
    remove: &[String],
    address: Option<Ipv4Addr>,
) -> Result<Option<UpdateVmNetworksRequest>, Error> {
    if address.is_some() && more(vm) > 0 {
        return Err(Error::Update(
            "use --network NAME,address=IPV4 when the VM has several networks".into(),
        ));
    }
    if choices.is_empty() && remove.is_empty() {
        return Ok(None);
    }
    check_lock(vm)?;
    let Some(cards) = vm.networks.as_ref().filter(|c| !c.is_empty()) else {
        return Err(Error::Update(OLDER_SERVICE.into()));
    };
    let max = vm
        .max_networks
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Update("the service did not report maxNetworks".into()))?
        .min(4);
    let available: Vec<MicroNetworkResponse> = client.get("/api/micro-networks")?;
    let mut seen = HashSet::new();
    let mut entries: Vec<_> = cards
        .iter()
        .map(|c| VmNetworkUpdate {
            network_id: c.network_id,
            ipv4: None,
            internet: c.internet,
            security_group_id: None,
        })
        .collect();
    for name in remove {
        let id = find(&available, name)?.id;
        let Some(index) = entries.iter().position(|n| n.network_id == id) else {
            return Err(Error::Update(format!("network {name} is not attached")));
        };
        seen.insert(id);
        entries.remove(index);
    }
    let original = cards
        .iter()
        .find(|c| c.network_id == vm.micro_network_id)
        .ok_or_else(|| Error::Update("cannot identify the first network".into()))?;
    let inherited = original.internet
        && available
            .iter()
            .any(|n| n.id == original.network_id && n.internet_enabled);
    for choice in choices {
        let network = find(&available, &choice.target)?;
        let id = network.id;
        if !seen.insert(id) {
            return Err(Error::Update(format!(
                "network {} was specified twice",
                choice.target
            )));
        }
        let old = cards.iter().find(|n| n.network_id == id);
        let ip = choice
            .address
            .filter(|ip| old.is_none_or(|n| n.ipv4 != ip.to_string()));
        if let Some(entry) = entries.iter_mut().find(|n| n.network_id == id) {
            entry.ipv4 = ip.map(|v| v.to_string());
            if let Some(on) = choice.internet {
                entry.internet = on;
            }
        } else {
            entries.push(VmNetworkUpdate {
                network_id: id,
                ipv4: ip.map(|v| v.to_string()),
                internet: choice.internet.unwrap_or(inherited),
                security_group_id: None,
            });
        }
    }
    if entries.is_empty() {
        return Err(Error::Update(
            "keep at least one network. Replace it with --network NEW --remove-network OLD".into(),
        ));
    }
    if entries.len() > usize::from(max) {
        return Err(Error::Update(format!(
            "this VM supports at most {max} networks"
        )));
    }
    if let Some(ip) = address {
        if entries.len() != 1 || entries[0].ipv4.is_some() {
            return Err(Error::Update(
                "specify the address once with --network NAME,address=IPV4".into(),
            ));
        }
        if cards[0].network_id != entries[0].network_id || cards[0].ipv4 != ip.to_string() {
            entries[0].ipv4 = Some(ip.to_string());
        }
    }
    if entries.len() == cards.len()
        && entries.iter().zip(cards).all(|(a, b)| {
            a.network_id == b.network_id && a.internet == b.internet && a.ipv4.is_none()
        })
    {
        return Ok(None);
    }
    let mut selected = HashSet::new();
    for entry in &entries {
        if let Some(ip) = &entry.ipv4 {
            let ip: Ipv4Addr = ip.parse().expect("request built from IPv4 addresses");
            let network = find(&available, &entry.network_id.to_string())?;
            super::update::in_range(network, ip)?;
            if !selected.insert(ip) {
                return Err(Error::Update(format!("address {ip} is used twice")));
            }
        }
    }
    if !selected.is_empty() {
        let vms: Vec<VmResponse> = client.get("/api/vms")?;
        for other in vms.iter().filter(|v| v.id != vm.id) {
            if let Some(ip) = addresses(other).find(|ip| selected.contains(ip)) {
                return Err(Error::Update(format!(
                    "{} already uses address {ip}",
                    other.name
                )));
            }
        }
    }
    Ok(Some(UpdateVmNetworksRequest { networks: entries }))
}

pub(super) fn addresses(vm: &VmResponse) -> impl Iterator<Item = Ipv4Addr> + '_ {
    vm.networks
        .iter()
        .flatten()
        .filter_map(|n| n.ipv4.parse().ok())
        .chain(vm.ipv4.as_deref().and_then(|ip| ip.parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_flag_rejects_ambiguous_or_unknown_options() {
        for bad in [
            "",
            "lab,internet",
            "lab,internet=true",
            "lab,address=::1",
            "lab,address=10.0.0.1,address=10.0.0.2",
            "lab,internet=on,internet=off",
            "lab,other=1",
        ] {
            assert!(bad.parse::<Choice>().is_err(), "{bad}");
        }
    }

    #[test]
    fn the_list_shows_the_primary_address_and_the_detail_lists_each_network() {
        let mut value = serde_json::to_value(super::super::tests::sample_vm()).unwrap();
        value["networks"] = serde_json::json!([
            {"networkId":Uuid::new_v4(),"ipv4":"172.31.0.8","mac":"02:fc:00:00:00:01","internet":true},
            {"networkId":Uuid::new_v4(),"ipv4":"10.19.0.9","mac":"02:fc:00:00:00:02","internet":false},
            {"networkId":Uuid::new_v4(),"ipv4":"10.20.0.5","mac":"02:fc:00:00:00:03","internet":true}
        ]);
        value["ipv4"] = "172.31.0.8".into();
        value["template"] = "Example  storage: template".into();
        let vm: VmResponse = serde_json::from_value(value).unwrap();
        assert_eq!(describe(&vm).lines().count(), 3);
        assert!(describe(&vm).contains("10.19.0.9  internet off"));
        let detail = super::super::format_detail(&vm);
        assert!(detail.contains("Example  storage: template"));
        assert_eq!(
            detail
                .lines()
                .filter(|line| line.starts_with("  network:"))
                .count(),
            3
        );
        assert!(super::super::list_details(&[vm]).contains("172.31.0.8 +2"));
    }
}
