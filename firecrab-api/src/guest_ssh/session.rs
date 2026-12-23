//! The `ssh` command line for one guest, authenticated in both directions.

use std::io;
use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

use super::VmSshPaths;

/// `ssh root@{ipv4}` with the VM's operator key, trusting only the host key
/// Firecrab installed. `scratch` receives the `known_hosts` file. `remote`
/// runs as one shell string; `None` forwards stdio to the guest's code port.
pub(crate) fn root_command(
    keys: &VmSshPaths,
    ipv4: Ipv4Addr,
    scratch: &Path,
    remote: Option<&str>,
) -> io::Result<Command> {
    let executable = std::fs::metadata("/usr/bin/ssh")?;
    let private = std::fs::symlink_metadata(&keys.operator_private)?;
    if !executable.is_file()
        || executable.permissions().mode() & 0o111 == 0
        || !private.is_file()
        || private.permissions().mode() & 0o077 != 0
    {
        return Err(io::Error::other(
            "guest SSH needs /usr/bin/ssh and an operator key that only its owner can read",
        ));
    }
    let key = std::fs::read_to_string(&keys.host_public)?;
    let fields: Vec<_> = key.split_whitespace().take(2).collect();
    if fields.len() != 2
        || fields[0] != "ssh-ed25519"
        || !fields[1]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
    {
        return Err(io::Error::other("Expected VM host key is invalid"));
    }
    let known = scratch.join("known_hosts");
    std::fs::write(&known, format!("{ipv4} {} {}\n", fields[0], fields[1]))?;
    std::fs::set_permissions(&known, std::fs::Permissions::from_mode(0o600))?;
    let mut cmd = Command::new("/usr/bin/ssh");
    cmd.env_clear().env("PATH", "/usr/bin:/bin");
    if remote.is_none() {
        cmd.args(["-W", "127.0.0.1:17777"]);
    }
    cmd.args([
        "-F",
        "/dev/null",
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "IdentitiesOnly=yes",
        "-o",
        "IdentityAgent=none",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "GlobalKnownHostsFile=/dev/null",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "ServerAliveInterval=5",
        "-o",
        "ServerAliveCountMax=2",
        "-o",
        "LogLevel=ERROR",
    ])
    .arg("-o")
    .arg(format!("UserKnownHostsFile={}", known.display()))
    .arg("-i")
    .arg(&keys.operator_private)
    .arg(format!("root@{ipv4}"));
    if let Some(remote) = remote {
        cmd.arg(remote);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifacts::VmArtifactPaths;

    #[test]
    fn the_command_line_is_fixed() {
        let directory = tempfile::tempdir().unwrap();
        let keys = VmSshPaths::from_artifacts(&VmArtifactPaths::for_vm(
            directory.path(),
            uuid::Uuid::new_v4(),
        ));
        std::fs::create_dir_all(&keys.dir).unwrap();
        std::fs::write(&keys.operator_private, "private").unwrap();
        std::fs::set_permissions(
            &keys.operator_private,
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        std::fs::write(&keys.host_public, "ssh-ed25519 AAAA+/= guest\n").unwrap();
        let ipv4 = Ipv4Addr::new(172, 30, 0, 5);
        let known = keys.dir.join("known_hosts");
        let options = format!(
            "-F /dev/null -T -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none \
             -o ClearAllForwardings=yes -o StrictHostKeyChecking=yes \
             -o GlobalKnownHostsFile=/dev/null -o ForwardAgent=no -o ConnectTimeout=5 \
             -o ServerAliveInterval=5 -o ServerAliveCountMax=2 -o LogLevel=ERROR \
             -o UserKnownHostsFile={} -i {} root@172.30.0.5",
            known.display(),
            keys.operator_private.display()
        );
        let line = |remote| {
            let command = root_command(&keys, ipv4, &keys.dir, remote).unwrap();
            let command = command.as_std();
            assert_eq!(command.get_program(), "/usr/bin/ssh");
            command
                .get_args()
                .map(|arg| arg.to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };

        assert_eq!(line(Some("/bin/sh -s")), format!("{options} /bin/sh -s"));
        assert_eq!(line(None), format!("-W 127.0.0.1:17777 {options}"));
        assert_eq!(
            std::fs::read_to_string(&known).unwrap(),
            "172.30.0.5 ssh-ed25519 AAAA+/=\n"
        );
    }
}
