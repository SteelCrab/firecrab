use super::*;
use crate::firecracker::VmNetwork;

const TABLE: &str = "/etc/firecrab/static-cards";
const NM: &str = "/etc/NetworkManager/conf.d/99-firecrab-static.conf";
const DHCPCD: &str = "/etc/dhcpcd.conf";
const DENY: &[u8] = b"# Firecrab static cards\ndenyinterfaces eth1 eth2 eth3\n";

pub(crate) fn install(rootfs: &Path, extra: &[VmNetwork]) -> Result<(), RootfsError> {
    let listing = run_debugfs(rootfs, "ls -p /var/lib/NetworkManager")?;
    for line in String::from_utf8_lossy(&listing.stdout).lines() {
        let Some(name) = line.split('/').nth(5) else {
            continue;
        };
        // Guest directory entries must never become debugfs commands.
        if name.ends_with(".lease")
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            remove_from_image(rootfs, &format!("/var/lib/NetworkManager/{name}"));
        }
    }
    if extra.is_empty() && !guest_path_exists(rootfs, TABLE) {
        return Ok(());
    }
    if !extra.is_empty() {
        write_table(rootfs, extra)?;
    }
    if guest_path_exists(rootfs, "/etc/NetworkManager") {
        if extra.is_empty() {
            remove_from_image(rootfs, NM);
        } else {
            ensure_guest_dir(rootfs, "/etc/NetworkManager/conf.d")?;
            let macs = extra
                .iter()
                .map(|nic| format!("mac:{}", nic.guest_mac))
                .collect::<Vec<_>>()
                .join(";");
            write_into_image(
                rootfs,
                NM,
                format!("[keyfile]\nunmanaged-devices={macs}\n").as_bytes(),
                GuestMode::Public,
            )?;
        }
    }
    configure_dhcpcd(rootfs, !extra.is_empty())?;
    if extra.is_empty() {
        remove_from_image(rootfs, TABLE);
        if guest_path_exists(rootfs, TABLE) {
            return Err(RootfsError::Specialize {
                path: rootfs.to_owned(),
                detail: "cannot clear static network cards".into(),
            });
        }
    }
    Ok(())
}

fn write_table(rootfs: &Path, extra: &[VmNetwork]) -> Result<(), RootfsError> {
    ensure_guest_dir(rootfs, "/etc/firecrab")?;
    let mut table = String::new();
    for card in extra {
        let ipv6 = card
            .ipv6
            .map_or_else(|| "-".to_owned(), |ip| format!("{ip}/64"));
        table.push_str(&format!(
            "{} {}/{} {ipv6}\n",
            card.guest_mac, card.ipv4, card.prefix
        ));
    }
    write_into_image(rootfs, TABLE, table.as_bytes(), GuestMode::Public)
}

fn configure_dhcpcd(rootfs: &Path, enabled: bool) -> Result<(), RootfsError> {
    let old = read_guest_file(rootfs, DHCPCD)?;
    if matches!(old, OldFile::Missing)
        && enabled
        && (guest_path_exists(rootfs, "/sbin/dhcpcd")
            || guest_path_exists(rootfs, "/usr/sbin/dhcpcd"))
    {
        return write_into_image(rootfs, DHCPCD, DENY, GuestMode::Public);
    }
    if let OldFile::Saved(file) = old {
        if !enabled && file.content == DENY {
            remove_from_image(rootfs, DHCPCD);
            return Ok(());
        }
        let original = file.content.strip_prefix(DENY).unwrap_or(&file.content);
        let content = if !enabled {
            original.to_vec()
        } else {
            [DENY, original].concat()
        };
        if content != file.content {
            replace_in_image(
                rootfs,
                DHCPCD,
                &content,
                GuestMode::Public,
                OldFile::Saved(file),
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{debugfs_cat, real_rootfs_with_guest_dirs};
    use super::*;

    #[test]
    fn removing_the_last_extra_card_restores_the_network_managers_and_preserves_user_settings() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("disk");
        real_rootfs_with_guest_dirs(&disk);
        ensure_guest_dir(&disk, "/var/lib/NetworkManager").unwrap();
        ensure_guest_dir(&disk, "/etc/NetworkManager").unwrap();
        let lease = "/var/lib/NetworkManager/internal-1234-eth0.lease";
        for file in [lease, "/var/lib/NetworkManager/state", DHCPCD] {
            write_into_image(&disk, file, b"hostname alpine\n", GuestMode::Public).unwrap();
        }
        let card = VmNetwork {
            guest_mac: "02:fc:00:11:22:33".parse().unwrap(),
            tap_name: String::new(),
            ipv4: "10.2.0.3".parse().unwrap(),
            prefix: 24,
            ipv6: None,
        };
        for _ in 0..2 {
            install(&disk, std::slice::from_ref(&card)).unwrap();
        }
        assert_eq!(
            debugfs_cat(&disk, TABLE),
            "02:fc:00:11:22:33 10.2.0.3/24 -\n"
        );
        assert_eq!(
            debugfs_cat(&disk, DHCPCD).matches("denyinterfaces").count(),
            1
        );
        assert!(debugfs_cat(&disk, NM).contains("unmanaged-devices=mac:02:fc:00:11:22:33"));
        assert!(!guest_path_exists(&disk, lease));
        assert!(guest_path_exists(&disk, "/var/lib/NetworkManager/state"));
        install(&disk, &[]).unwrap();
        assert!(!guest_path_exists(&disk, TABLE));
        assert!(!guest_path_exists(&disk, NM));
        assert_eq!(debugfs_cat(&disk, DHCPCD), "hostname alpine\n");
    }

    #[test]
    fn a_guest_using_dhcpcd_defaults_ignores_extra_cards_and_reverts_to_defaults_on_removal() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("disk");
        real_rootfs_with_guest_dirs(&disk);
        ensure_guest_dir(&disk, "/sbin").unwrap();
        write_into_image(&disk, "/sbin/dhcpcd", b"dhcpcd", GuestMode::Public).unwrap();
        let card = VmNetwork {
            guest_mac: "02:fc:00:11:22:33".parse().unwrap(),
            tap_name: String::new(),
            ipv4: "10.2.0.3".parse().unwrap(),
            prefix: 24,
            ipv6: Some("fd00::fc:ff:fe11:2233".parse().unwrap()),
        };
        install(&disk, &[card]).unwrap();
        assert!(debugfs_cat(&disk, DHCPCD).contains("denyinterfaces eth1"));
        assert!(debugfs_cat(&disk, TABLE).contains("fd00::fc:ff:fe11:2233/64"));
        install(&disk, &[]).unwrap();
        assert!(!guest_path_exists(&disk, DHCPCD));
    }

    #[test]
    fn every_guest_configures_cards_before_reporting_readiness_without_changing_routes_or_dns() {
        for script in [
            network_ready_script(),
            network_ready_openrc(),
            crate::oci::provision::boot_script(),
            crate::oci::provision::boot_script_for(false),
        ] {
            assert!(script.find(TABLE).unwrap() < script.find("FIRECRAB_NETWORK_READY").unwrap());
            let status = Command::new("sh")
                .args(["-n", "-c", &script])
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert!(STATIC_CARDS.contains("accept_ra_defrtr"));
        assert!(!STATIC_CARDS.contains("route "));
        assert!(!STATIC_CARDS.contains("resolv.conf"));
        assert!(!STATIC_CARDS.contains("sleep"));
    }
}
