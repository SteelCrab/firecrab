use super::*;
use core::assert_matches;

use std::collections::BTreeMap;
use std::io::Cursor;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use tar::{Builder, EntryType, Header};
use tempfile::{TempDir, tempdir};

fn header(entry_type: EntryType, size: u64, mode: u32) -> Header {
    let mut header = Header::new_gnu();
    header.set_entry_type(entry_type);
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_size(size);
    header
}

fn append_entry(
    builder: &mut Builder<Vec<u8>>,
    path: &str,
    entry_type: EntryType,
    target: Option<&str>,
    data: &[u8],
    mode: u32,
) {
    let mut header = header(entry_type, data.len() as u64, mode);
    if let Some(target) = target {
        header
            .set_link_name_literal(target.as_bytes())
            .expect("set fixture link target");
    }
    builder
        .append_data(&mut header, path, Cursor::new(data))
        .expect("append fixture tar entry");
}

fn finish(builder: Builder<Vec<u8>>) -> Vec<u8> {
    builder.into_inner().expect("finish fixture tar")
}

fn layer(directory: &TempDir, name: &str, bytes: &[u8]) -> DecompressedLayer {
    let compressed_bytes = format!("compressed provision fixture {name}").into_bytes();
    let compressed_digest = Sha256Digest::of_bytes(&compressed_bytes);
    let compressed_path = directory.path().join(format!("{name}.blob"));
    std::fs::write(&compressed_path, &compressed_bytes).expect("write compressed fixture");
    let path = directory.path().join(format!("{name}.tar"));
    std::fs::write(&path, bytes).expect("write tar fixture");
    DecompressedLayer {
        source: CachedBlob {
            descriptor: Descriptor {
                media_type: OCI_LAYER_MEDIA_TYPE.to_owned(),
                digest: compressed_digest,
                size: compressed_bytes.len() as u64,
            },
            path: compressed_path,
        },
        diff_id: Sha256Digest::of_bytes(bytes),
        path,
        size: bytes.len() as u64,
    }
}

/// Merges one fixture layer and returns the published tree.
async fn merged(directory: &TempDir, name: &str, tar: &[u8]) -> MergedRootfs {
    let layers = validate_decompressed_layers(vec![layer(directory, name, tar)])
        .await
        .expect("validate provision fixture");
    let destination = directory.path().join(format!("{name}-rootfs"));
    merge_validated_layers(&layers, &destination)
        .await
        .expect("merge provision fixture")
}

/// Builds a 64-bit little-endian ELF image with the given program headers.
///
/// Real busybox is 1 MiB of machine code; every rule this stage enforces lives
/// in the header, so a hand-built one exercises the verifier exactly.
fn elf(machine: u16, e_type: u16, program_headers: &[[u8; 56]], trailer: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0_u8; 64];
    bytes[..4].copy_from_slice(b"\x7fELF");
    bytes[4] = 2; // ELFCLASS64
    bytes[5] = 1; // ELFDATA2LSB
    bytes[6] = 1; // EI_VERSION
    bytes[16..18].copy_from_slice(&e_type.to_le_bytes());
    bytes[18..20].copy_from_slice(&machine.to_le_bytes());
    bytes[32..40].copy_from_slice(&64_u64.to_le_bytes()); // e_phoff
    bytes[52..54].copy_from_slice(&64_u16.to_le_bytes()); // e_ehsize
    bytes[54..56].copy_from_slice(&56_u16.to_le_bytes()); // e_phentsize
    bytes[56..58].copy_from_slice(&(program_headers.len() as u16).to_le_bytes());
    for entry in program_headers {
        bytes.extend_from_slice(entry);
    }
    bytes.extend_from_slice(trailer);
    bytes
}

/// One program header entry.
fn program_header(p_type: u32, p_offset: u64, p_filesz: u64) -> [u8; 56] {
    let mut entry = [0_u8; 56];
    entry[..4].copy_from_slice(&p_type.to_le_bytes());
    entry[8..16].copy_from_slice(&p_offset.to_le_bytes());
    entry[32..40].copy_from_slice(&p_filesz.to_le_bytes());
    entry
}

/// A static program for this host, carrying the applet names the guest calls.
fn static_program() -> Vec<u8> {
    let mut applets = vec![0_u8];
    for applet in [
        "sh", "ip", "udhcpc", "awk", "mount", "sleep", "cut", "blkid", "reboot", "umount",
        "swapoff", "readlink", "setsid", "sync", "timeout", "nslookup", "mkdir", "touch",
    ] {
        applets.extend_from_slice(applet.as_bytes());
        applets.push(0);
    }
    let machine = match Architecture::HOST {
        Architecture::X86_64 => 62,
        Architecture::Aarch64 => 183,
    };
    elf(machine, 2, &[program_header(1, 0, 0)], &applets)
}

/// Writes a program to disk and verifies it the way the pull path would.
async fn toolbox(directory: &TempDir, name: &str, bytes: &[u8]) -> ToolboxProgram {
    let path = directory.path().join(name);
    std::fs::write(&path, bytes).expect("write toolbox fixture");
    busybox::inspect_toolbox(&path, Architecture::HOST)
        .await
        .expect("verify toolbox fixture")
}

/// Records every path in a tree with its type, mode, and contents.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, String> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("read snapshot directory") {
            let entry = entry.expect("read snapshot entry");
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).expect("stat snapshot entry");
            let relative = path
                .strip_prefix(root)
                .expect("snapshot is rooted")
                .to_owned();
            let kind = if metadata.file_type().is_symlink() {
                format!(
                    "symlink:{}",
                    std::fs::read_link(&path)
                        .expect("read snapshot link")
                        .display()
                )
            } else if metadata.is_dir() {
                pending.push(path.clone());
                format!("dir:{:o}", metadata.permissions().mode() & 0o7777)
            } else {
                format!(
                    "file:{:o}:{}",
                    metadata.permissions().mode() & 0o7777,
                    Sha256Digest::of_bytes(&std::fs::read(&path).expect("read snapshot file"))
                )
            };
            entries.insert(relative, kind);
        }
    }
    entries
}

fn read_guest(tree: &Path, guest_path: &str) -> Vec<u8> {
    std::fs::read(tree.join(guest_path.trim_start_matches('/')))
        .unwrap_or_else(|error| panic!("read {guest_path}: {error}"))
}

fn guest_mode(tree: &Path, guest_path: &str) -> u32 {
    std::fs::metadata(tree.join(guest_path.trim_start_matches('/')))
        .unwrap_or_else(|error| panic!("stat {guest_path}: {error}"))
        .permissions()
        .mode()
        & 0o7777
}

/// A minimal container tree: an application and nothing an init needs.
fn application_layer() -> Vec<u8> {
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "app/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "app/server",
        EntryType::Regular,
        None,
        b"binary",
        0o755,
    );
    finish(builder)
}

#[tokio::test]
async fn busybox_guests_keep_clean_shutdown_commands_after_systemd_is_installed() {
    let directory = tempdir().unwrap();
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "busybox-root", &application_layer()).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .unwrap();
    for name in ["reboot", "poweroff", "halt"] {
        let path = format!("/usr/local/sbin/{name}");
        assert_eq!(guest_mode(&tree, &path), 0o755);
        assert_eq!(
            read_guest(&tree, &path),
            b"#!/etc/firecrab/busybox sh\nexec /etc/firecrab/busybox reboot\n"
        );
    }
}

#[tokio::test]
async fn local_shutdown_commands_and_dangling_links_survive_import() {
    let directory = tempdir().unwrap();
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "custom-root", &application_layer()).await;
    let tree = merged.path().to_owned();
    let bin = tree.join("opt/tools");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(tree.join("usr/local")).unwrap();
    std::os::unix::fs::symlink("/opt/tools", tree.join("usr/local/sbin")).unwrap();
    std::fs::write(bin.join("halt"), b"custom").unwrap();
    std::os::unix::fs::symlink("missing", bin.join("poweroff")).unwrap();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .unwrap();
    assert_eq!(std::fs::read(bin.join("halt")).unwrap(), b"custom");
    assert_eq!(
        std::fs::read_link(bin.join("poweroff")).unwrap(),
        Path::new("missing")
    );
    assert!(bin.join("reboot").is_file());
}

#[tokio::test]
async fn injecting_a_guest_installs_an_init_the_stock_kernel_command_line_finds() {
    let directory = tempdir().expect("create fixture directory");
    let program = static_program();
    let toolbox = toolbox(&directory, "busybox", &program).await;
    let merged = merged(&directory, "plain", &application_layer()).await;
    let tree = merged.path().to_owned();

    let provisioned = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject a guest runtime");

    assert_eq!(provisioned.path(), tree);
    assert_eq!(provisioned.toolbox_digest(), toolbox.digest());
    // The kernel execs /sbin/init when the command line carries no init=.
    assert_eq!(
        std::fs::read_link(tree.join("sbin/init")).expect("read /sbin/init"),
        Path::new(provision::GUEST_TOOLBOX)
    );
    assert_eq!(read_guest(&tree, provision::GUEST_TOOLBOX), program);
    assert_eq!(guest_mode(&tree, provision::GUEST_TOOLBOX), 0o755);
    assert_eq!(guest_mode(&tree, "/etc/firecrab/rc.boot"), 0o755);
    assert_eq!(guest_mode(&tree, "/etc/firecrab/rc.console"), 0o755);
    assert_eq!(guest_mode(&tree, "/etc/inittab"), 0o644);
    assert_eq!(
        read_guest(&tree, "/etc/motd"),
        crate::rootfs::FIRECRAB_MOTD.as_bytes()
    );

    let inittab = String::from_utf8(read_guest(&tree, "/etc/inittab")).expect("inittab is text");
    assert!(inittab.contains(&format!(
        "::sysinit:{} sh /etc/firecrab/rc.boot",
        provision::GUEST_TOOLBOX
    )));
    assert!(inittab.contains(&format!(
        "::respawn:-{} sh /etc/firecrab/rc.console",
        provision::GUEST_TOOLBOX
    )));

    // The host fails the VM start unless one of these reaches the console.
    let boot = String::from_utf8(read_guest(&tree, "/etc/firecrab/rc.boot")).expect("script");
    assert!(boot.contains("FIRECRAB_NETWORK_READY $ipv4"));
    assert!(boot.find("systemd-tmpfiles --create").unwrap() < boot.find("for service in").unwrap());
    assert!(boot.contains("FIRECRAB_NETWORK_FAILED no-ipv4-address"));
    assert!(boot.contains("FIRECRAB_NETWORK_FAILED dns-unreachable"));
    assert!(
        boot.contains("$BB hostname -F /etc/hostname"),
        "busybox init must apply specialize_guest's hostname: {boot}"
    );
    assert!(
        boot.contains("/proc/sys/kernel/hostname"),
        "hostname must also be written through proc: {boot}"
    );
    assert!(
        boot.contains("apt-get install -y -qq fastfetch"),
        "boot should try to install fastfetch after the network is ready: {boot}"
    );
    assert!(
        boot.contains("iputils-ping") && boot.contains("base-packages.ok"),
        "first boot should install a small package set: {boot}"
    );
    assert!(
        boot.contains("openssh-server")
            || boot.contains("apk add --no-cache") && boot.contains("openssh"),
        "first boot should install openssh: {boot}"
    );
    assert!(
        boot.contains("/run/firecrab/$name.pid"),
        "each services.d entry must get its own pid file: {boot}"
    );
    assert!(
        boot.contains("C.UTF-8") && boot.contains("stty iutf8"),
        "boot must enable UTF-8 on the serial tty: {boot}"
    );
    assert_eq!(
        std::fs::read_link(tree.join("bin/ping")).expect("busybox ping on PATH"),
        Path::new(provision::GUEST_TOOLBOX)
    );
    assert!(!tree.join("bin/sudo").exists());
    assert!(!tree.join("usr/local/bin/systemctl").exists());
    assert!(!tree.join("bin/systemctl").exists());

    let console =
        String::from_utf8(read_guest(&tree, "/etc/firecrab/rc.console")).expect("console");
    assert!(
        console.contains("$BB cat /etc/motd"),
        "console must print MOTD: {console}"
    );
    assert!(
        console.contains("/usr/bin/fastfetch"),
        "console must run fastfetch when present: {console}"
    );
    assert!(
        console.contains("exec $BB sh"),
        "console must drop into ash: {console}"
    );

    // One source of truth for the FIRECRAB_USAGE format the host parses.
    assert_eq!(
        read_guest(&tree, crate::guest_agent::BIN_PATH),
        crate::guest_agent::AGENT_SCRIPT.as_bytes()
    );

    for mount_point in ["proc", "sys", "dev", "run", "tmp"] {
        assert!(
            tree.join(mount_point).is_dir(),
            "{mount_point} is a directory"
        );
    }
    assert_eq!(guest_mode(&tree, "/tmp"), 0o1777);
    assert!(tree.join("etc/firecrab/services.d").is_dir());
    let sshd = read_guest(&tree, crate::guest_ssh::GUEST_SSHD_SERVICE);
    let sshd = String::from_utf8(sshd).expect("sshd service utf8");
    assert!(sshd.contains("PermitRootLogin=prohibit-password"), "{sshd}");
    assert_eq!(
        guest_mode(&tree, crate::guest_ssh::GUEST_SSHD_SERVICE) & 0o111,
        0o111
    );
    // The image's own files are left exactly as they were.
    assert_eq!(read_guest(&tree, "/app/server"), b"binary");
    assert!(
        snapshot(&tree)
            .keys()
            .all(|path| !path.to_string_lossy().contains(".firecrab-")),
        "successful provisioning must not leave displaced image backups"
    );
}

#[tokio::test]
async fn an_image_that_already_ships_ping_keeps_its_own_binary() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/bin/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    append_entry(
        &mut builder,
        "usr/bin/ping",
        EntryType::Regular,
        None,
        b"real-ping",
        0o755,
    );
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "has-ping", &finish(builder)).await;
    let tree = merged.path().to_owned();

    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject");

    assert_eq!(read_guest(&tree, "/usr/bin/ping"), b"real-ping");
    assert!(
        tree.join("usr/bin/ping").is_file(),
        "the image ping must stay a regular file"
    );
}

#[test]
fn applet_on_path_checks_usual_directories() {
    let present = |path: &str| path == "/usr/bin/ping";
    assert!(provision::applet_on_path(present, "ping"));
    assert!(!provision::applet_on_path(present, "wget"));
    assert_eq!(provision::applet_link_path(true, "ping"), "/usr/bin/ping");
    assert_eq!(provision::applet_link_path(false, "ping"), "/bin/ping");
}

/// Debian bookworm has a glibc loader but no fastfetch package. The host
/// program must land at `/usr/bin/fastfetch` so the console does not wait
/// for a guest `apt-get install` that will never succeed.
#[tokio::test]
async fn a_glibc_tree_receives_the_injected_fastfetch() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "app/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "app/server",
        EntryType::Regular,
        None,
        b"binary",
        0o755,
    );
    append_entry(
        &mut builder,
        "lib64/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    append_entry(
        &mut builder,
        "lib64/ld-linux-x86-64.so.2",
        EntryType::Regular,
        None,
        b"ldso",
        0o755,
    );
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "glibc", &finish(builder)).await;
    let tree = merged.path().to_owned();
    let program_path = directory.path().join("fastfetch");
    let program_bytes = static_program();
    std::fs::write(&program_path, &program_bytes).expect("write fastfetch fixture");
    let program = fastfetch::inspect_fastfetch(&program_path, Architecture::HOST, None)
        .await
        .expect("fixture is a host ELF");

    provision::inject_guest_runtime(merged, &toolbox, Some(&program))
        .await
        .expect("inject");

    assert_eq!(
        read_guest(&tree, fastfetch::GUEST_PATH),
        program_bytes.as_slice()
    );
    assert_eq!(guest_mode(&tree, fastfetch::GUEST_PATH), 0o755);
}

#[tokio::test]
async fn a_musl_tree_does_not_receive_glibc_fastfetch() {
    let directory = tempdir().expect("create fixture directory");
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "musl", &application_layer()).await;
    let tree = merged.path().to_owned();
    let program_path = directory.path().join("fastfetch");
    std::fs::write(&program_path, static_program()).expect("write fastfetch fixture");
    let program = fastfetch::inspect_fastfetch(&program_path, Architecture::HOST, None)
        .await
        .expect("fixture is a host ELF");

    provision::inject_guest_runtime(merged, &toolbox, Some(&program))
        .await
        .expect("inject");

    assert!(
        !tree.join("usr/bin/fastfetch").exists(),
        "a musl tree must not get a glibc binary that would fail at exec"
    );
}

#[tokio::test]
async fn an_image_with_agetty_and_bash_uses_the_serial_getty() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/sbin/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    append_entry(
        &mut builder,
        "usr/sbin/agetty",
        EntryType::Regular,
        None,
        b"agetty",
        0o755,
    );
    append_entry(&mut builder, "bin/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "bin/bash",
        EntryType::Regular,
        None,
        b"bash",
        0o755,
    );
    append_entry(
        &mut builder,
        "etc/passwd",
        EntryType::Regular,
        None,
        b"root:x:0:0:root:/root:/bin/sh\ndaemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n",
        0o644,
    );
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "getty", &finish(builder)).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject");

    let inittab = String::from_utf8(read_guest(&tree, "/etc/inittab")).expect("inittab");
    // #223: routed through the agetty wrapper (session-ended banner on
    // respawn), not a bare `respawn:/usr/sbin/agetty` line.
    assert!(
        inittab.contains(&format!(
            "ttyS0::respawn:{} sh {}",
            provision::GUEST_TOOLBOX,
            provision::GUEST_AGETTY_WRAPPER
        )),
        "{inittab}"
    );
    assert!(
        !inittab.contains("rc.console"),
        "agetty replaces the ash wrapper: {inittab}"
    );
    let wrapper =
        String::from_utf8(read_guest(&tree, provision::GUEST_AGETTY_WRAPPER)).expect("wrapper");
    assert!(
        wrapper.contains(
            "exec /usr/sbin/agetty --autologin root --login-program \"$login_program\" --noclear --keep-baud 115200,57600,38400,9600 ttyS0 linux"
        ),
        "{wrapper}"
    );
    assert!(
        wrapper.contains("session ended"),
        "wrapper must print a session-boundary banner on respawn: {wrapper}"
    );
    let passwd = String::from_utf8(read_guest(&tree, "/etc/passwd")).expect("passwd");
    assert!(
        passwd
            .lines()
            .any(|line| line.starts_with("root:") && line.ends_with(":/bin/bash")),
        "root shell must be bash: {passwd}"
    );
    assert!(
        passwd.contains("daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin"),
        "other passwd lines must stay: {passwd}"
    );
    let securetty = String::from_utf8(read_guest(&tree, "/etc/securetty")).expect("securetty");
    assert!(
        securetty.lines().any(|line| line.trim() == "ttyS0"),
        "{securetty}"
    );
}

#[tokio::test]
async fn the_injected_toolbox_is_named_busybox_so_the_multiplexer_runs() {
    let directory = tempdir().expect("create fixture directory");
    let program = static_program();
    let toolbox = toolbox(&directory, "busybox", &program).await;
    let merged = merged(&directory, "mux", &application_layer()).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject a guest runtime");

    // busybox treats argv[0]'s basename as the applet. A program named
    // firecrab-busybox prints "applet not found" and never runs DHCP.
    let init = std::fs::read_link(tree.join("sbin/init")).expect("read /sbin/init");
    assert_eq!(
        init.file_name().and_then(|name| name.to_str()),
        Some("busybox")
    );
    let toolbox_guest = if init.is_absolute() {
        init.to_string_lossy().into_owned()
    } else {
        format!("/sbin/{}", init.display())
    };
    assert_eq!(read_guest(&tree, &toolbox_guest), program);

    let inittab = String::from_utf8(read_guest(&tree, "/etc/inittab")).expect("inittab");
    assert!(
        inittab.contains(&format!(
            "::sysinit:{toolbox_guest} sh /etc/firecrab/rc.boot"
        )),
        "inittab must invoke the multiplexer by path: {inittab}"
    );

    let boot = String::from_utf8(read_guest(&tree, "/etc/firecrab/rc.boot")).expect("boot");
    assert!(
        boot.starts_with(&format!("#!{toolbox_guest} sh\n")),
        "boot shebang must name the multiplexer: {boot}"
    );

    let dhcp = String::from_utf8(read_guest(&tree, "/etc/firecrab/dhcp.script")).expect("dhcp");
    assert!(
        dhcp.starts_with(&format!("#!{toolbox_guest} sh\n")),
        "dhcp shebang must name the multiplexer: {dhcp}"
    );
    assert!(
        dhcp.contains(r#"$BB ip addr add "$ip/${mask:-24}" dev "$interface""#),
        "dhcp script must keep busybox parameter expansion: {dhcp}"
    );
}

#[tokio::test]
async fn the_boot_script_brings_the_link_up_before_running_the_dhcp_client() {
    let directory = tempdir().expect("create fixture directory");
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "order", &application_layer()).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject a guest runtime");

    let boot = String::from_utf8(read_guest(&tree, "/etc/firecrab/rc.boot")).expect("script");
    let link_up = boot
        .find("ip link set eth0 up")
        .expect("link is brought up");
    let dhcp = boot.find("udhcpc -i eth0").expect("dhcp client runs");
    // A bare udhcpc on a down link sends zero packets and hangs forever.
    assert!(link_up < dhcp, "the link must come up before udhcpc");
}

#[test]
fn the_boot_script_exposes_dev_fd_for_process_substitution() {
    let boot = provision::boot_script();
    assert!(
        boot.contains("ln -sf /proc/self/fd /dev/fd"),
        "official image entrypoints open /dev/fd/N: {boot}"
    );
    let proc_mount = boot.find("mount -t proc").expect("proc is mounted");
    let fd = boot.find("/dev/fd").expect("fd links");
    let services = boot.find("services").expect("services start");
    assert!(
        proc_mount < fd && fd < services,
        "/proc must exist before /dev/fd, and services must start after"
    );
}

#[test]
fn every_init_checks_for_cgroup_v2_before_starting_services() {
    for fallback in [true, false] {
        let boot = provision::boot_script_for(fallback);
        let early_mounts_end = boot.find("\nfi\n").unwrap();
        let mount = boot
            .find("mount -t cgroup2 -o nosuid,nodev,noexec cgroup2 /sys/fs/cgroup")
            .expect("cgroup v2 mount");
        let services = boot.find("for service in").unwrap();
        assert!(early_mounts_end < mount && mount < services, "{boot}");
    }
}

#[test]
fn cgroup_v2_only_mounts_on_supported_kernels_with_an_unused_mount_point() {
    let directory = tempdir().unwrap();
    let script = provision::MOUNT_CGROUP.replace("/proc/", "./");
    let toolbox = r#"
BB=toolbox
toolbox() {
    case "$1" in
        grep|awk) "$@" ;;
        mount) echo "$*"; return 1 ;;
        *) exit 99 ;;
    esac
}
"#;
    let supported = "nodev\tcgroup\nnodev\tcgroup2\n";
    for (filesystems, mounts, should_mount) in [
        (supported, "sysfs /sys sysfs rw 0 0\n", true),
        (supported, "cgroup2 /sys/fs/cgroup cgroup2 rw 0 0\n", false),
        (supported, "tmpfs /sys/fs/cgroup tmpfs ro 0 0\n", false),
        (supported, "tmpfs /sys/fs/cgroup-other tmpfs rw 0 0\n", true),
        ("nodev\tcgroup\n", "", false),
    ] {
        std::fs::write(directory.path().join("filesystems"), filesystems).unwrap();
        std::fs::write(directory.path().join("mounts"), mounts).unwrap();
        let output = std::process::Command::new("sh")
            .current_dir(directory.path())
            .args(["-c", &format!("{toolbox}\n{script}")])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(
            !output.stdout.is_empty(),
            should_mount,
            "{filesystems} {mounts}"
        );
    }
}

/// Not every native init mounts it, so the mount cannot depend on the init.
#[test]
fn every_init_gets_shared_memory() {
    for fallback in [true, false] {
        let boot = provision::boot_script_for(fallback);
        let mount = boot
            .find("mount -t tmpfs -o nosuid,nodev,mode=1777 tmpfs /dev/shm")
            .expect("shared memory is mounted");
        let early_mounts_end = boot.find("\nfi\n").expect("early mounts");
        let services = boot.find("for service in").expect("services start");
        assert!(early_mounts_end < mount && mount < services, "{boot}");
    }
}

/// What the name check of `rc.boot` did in a guest whose lookups fail.
struct BootWithoutDns {
    console: String,
    lookups: usize,
    limited: bool,
    sleeps: usize,
    continued: bool,
}

/// `sockets` are the guest's `/proc/net` files, by name. `tcp-later` takes the
/// place of `tcp` at the fourth sleep, which is after the last lookup.
fn boot_without_dns(offline_ok: bool, sockets: &[(&str, &str)]) -> BootWithoutDns {
    boot_with_late_dns(offline_ok, true, 0, sockets)
}

/// Lookup number `answered` succeeds; 0 is none. `sshd` tells whether `rc.boot`
/// found an SSH server to start.
fn boot_with_late_dns(
    offline_ok: bool,
    sshd: bool,
    answered: usize,
    sockets: &[(&str, &str)],
) -> BootWithoutDns {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
    if offline_ok {
        std::fs::write(path("offline-ok"), "1\n").unwrap();
    }
    for (name, lines) in sockets {
        std::fs::write(path(name), format!("{SOCKETS_HEADER}{lines}")).unwrap();
    }
    std::fs::write(
        path("bb"),
        r#"#!/bin/sh
case "$1" in
  timeout) echo "$2" >> "$QA_LIMITS"; [ "$2" = 2 ] || exit 99; shift 2; exec "$@" ;;
  nslookup) echo "$2" >> "$QA_LOOKUPS"; [ "$(wc -l < "$QA_LOOKUPS")" -eq "$QA_ANSWERED" ] ;;
  sleep)
    echo "$2" >> "$QA_SLEEPS"
    [ "$(wc -l < "$QA_SLEEPS")" -ne 4 ] || [ ! -f "$QA_TCP-later" ] || cp "$QA_TCP-later" "$QA_TCP" ;;
  cat|grep) exec "$@" ;;
  *) exit 98 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(path("bb"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = provision::NETWORK_VERDICT
        .replace("/etc/firecrab/offline-ok", &path("offline-ok"))
        .replace("/etc/firecrab/dns-probe", &path("dns-probe"))
        .replace("/proc/net/", &path(""))
        .replace("/dev/console", &path("console"));
    let output = std::process::Command::new("sh")
        .args(["-c", &format!("{script}\n: > \"$QA_CONTINUED\"\n")])
        .env("BB", path("bb"))
        .env("ipv4", "172.30.0.5")
        .env("prestarted_sshd_pid", if sshd { "41" } else { "" })
        .env("QA_ANSWERED", answered.to_string())
        .env("QA_LIMITS", path("limits"))
        .env("QA_LOOKUPS", path("lookups"))
        .env("QA_SLEEPS", path("sleeps"))
        .env("QA_TCP", path("tcp"))
        .env("QA_CONTINUED", path("continued"))
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let lookups = std::fs::read_to_string(path("lookups")).unwrap();
    assert!(
        lookups.lines().all(|name| name == "example.com"),
        "{lookups}"
    );
    BootWithoutDns {
        console: std::fs::read_to_string(path("console")).unwrap(),
        lookups: lookups.lines().count(),
        limited: root.join("limits").exists(),
        sleeps: std::fs::read_to_string(path("sleeps"))
            .unwrap()
            .lines()
            .count(),
        continued: root.join("continued").exists(),
    }
}

const SOCKETS_HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
const SSH_LISTENS: &str = "   0: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5012 1 0000000000000000 100 0 0 10 0\n";
const SSH_LISTENS_ON_IPV6: &str = "   0: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5014 1 0000000000000000 100 0 0 10 0\n";

#[test]
fn an_offline_user_vm_keeps_booting() {
    for sockets in [
        [("tcp", SSH_LISTENS)].as_slice(),
        // What `ssh.socket` of a systemd image looks like.
        &[("tcp", ""), ("tcp6", SSH_LISTENS_ON_IPV6)],
    ] {
        let boot = boot_without_dns(true, sockets);
        assert_eq!(
            boot.console, "FIRECRAB_NETWORK_OFFLINE 172.30.0.5 dns-unreachable\n",
            "{sockets:?}"
        );
        assert_eq!(boot.lookups, 3);
        assert_eq!(boot.sleeps, 2, "only between the lookups");
        assert!(boot.continued);
    }
}

/// sshd creates host keys before it listens, and a DNS server that refuses at
/// once leaves it only two seconds.
#[test]
fn an_offline_boot_gives_sshd_a_moment_to_listen() {
    let boot = boot_without_dns(true, &[("tcp", ""), ("tcp-later", SSH_LISTENS)]);
    assert_eq!(
        boot.console,
        "FIRECRAB_NETWORK_OFFLINE 172.30.0.5 dns-unreachable\n"
    );
    assert_eq!(boot.lookups, 3);
    assert_eq!(boot.sleeps, 4);
    assert!(boot.continued);
}

/// Nobody could log in to such a VM, and `vm stop` could not ask it to stop.
#[test]
fn an_offline_user_vm_without_a_listener_for_ssh_stops_booting() {
    for sockets in [
        "",
        // Connected, no longer listening.
        "   0: 05001EAC:0016 01001EAC:C350 01 00000000:00000000 02:000A7214 00000000     0        0 5020 2 0000000000000000 20 4 30 10 -1\n",
        // Port 0x0116.
        "   0: 00000000:0116 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5021 1 0000000000000000 100 0 0 10 0\n",
    ] {
        let boot = boot_without_dns(true, &[("tcp", sockets)]);
        assert_eq!(
            boot.console, "FIRECRAB_NETWORK_FAILED dns-unreachable\n",
            "{sockets}"
        );
        assert_eq!(boot.lookups, 3);
        assert!(!boot.continued);
    }
}

/// Its first boot has to download sshd, so a slow DNS server gets the full time.
#[test]
fn an_image_without_sshd_waits_for_dns_as_long_as_before() {
    let boot = boot_with_late_dns(true, false, 5, &[]);
    assert_eq!(boot.console, "FIRECRAB_NETWORK_READY 172.30.0.5\n");
    assert_eq!((boot.lookups, boot.sleeps), (5, 4));
    assert!(boot.continued && !boot.limited);

    let boot = boot_with_late_dns(true, false, 0, &[]);
    assert_eq!(boot.console, "FIRECRAB_NETWORK_FAILED dns-unreachable\n");
    assert_eq!((boot.lookups, boot.sleeps), (15, 15), "no wait for sshd");
    assert!(!boot.continued && !boot.limited);
}

#[test]
fn other_vms_still_stop_booting_without_dns() {
    let boot = boot_without_dns(false, &[("tcp", SSH_LISTENS)]);
    assert_eq!(boot.console, "FIRECRAB_NETWORK_FAILED dns-unreachable\n");
    assert_eq!(boot.lookups, 15);
    assert_eq!(boot.sleeps, 15);
    assert!(!boot.continued);
}

#[test]
fn sshd_starts_after_the_address_and_before_the_name_check() {
    let boot = provision::boot_script();
    // The last match: the link check above prints the same failure.
    let at = |text: &str| boot.rfind(text).unwrap_or_else(|| panic!("no {text:?}"));
    assert!(
        at("no-ipv4-address\" >/dev/console\n  exit 0\nfi\n") < at("prestarted_sshd_pid=$!")
            && at("prestarted_sshd_pid=$!") < at("nslookup")
    );
    // The host needs a verdict even if preparing runtime directories fails.
    assert!(at("FIRECRAB_NETWORK_OFFLINE") < boot.find("systemd-tmpfiles").unwrap());
}

/// Runs `hosts-file.sh` on `hosts` the way `rc.boot` does. `prelude` can
/// replace a command with a shell function.
fn run_hosts_file_on(hosts: &Path, prelude: &str) {
    let script = provision::HOSTS_FILE.replace("/etc/hosts", hosts.to_str().unwrap());
    let output = std::process::Command::new("sh")
        .args([
            "-c",
            &format!("BB=\nipv4=172.30.0.5\nhostname() {{ echo fc-abc; }}\n{prelude}\n{script}"),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
}

fn run_hosts_file(before: &str) -> String {
    let directory = tempdir().unwrap();
    let hosts = directory.path().join("hosts");
    std::fs::write(&hosts, before).unwrap();
    run_hosts_file_on(&hosts, "");
    assert!(!directory.path().join("hosts.firecrab").exists());
    std::fs::read_to_string(&hosts).unwrap()
}

#[test]
fn the_hosts_file_names_the_vm_and_keeps_the_users_lines() {
    for (before, after) in [
        (
            "",
            "127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n172.30.0.5\tfc-abc # firecrab\n",
        ),
        (
            "127.0.0.1 localhost\n10.0.0.9 db.local\n172.30.0.9\tfc-old # firecrab\n",
            "127.0.0.1 localhost\n10.0.0.9 db.local\n172.30.0.5\tfc-abc # firecrab\n",
        ),
    ] {
        assert_eq!(run_hosts_file(before), after, "{before:?}");
    }
}

#[test]
fn a_missing_hosts_file_is_created() {
    let directory = tempdir().unwrap();
    let hosts = directory.path().join("hosts");

    run_hosts_file_on(&hosts, "");

    assert_eq!(
        std::fs::read_to_string(&hosts).unwrap(),
        "127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n172.30.0.5\tfc-abc # firecrab\n"
    );
}

#[test]
fn an_up_to_date_hosts_file_is_not_written_again() {
    let directory = tempdir().unwrap();
    let hosts = directory.path().join("hosts");
    std::fs::write(&hosts, "").unwrap();
    run_hosts_file_on(&hosts, "");
    let first = std::fs::metadata(&hosts).unwrap().ino();
    let written = std::fs::read_to_string(&hosts).unwrap();

    run_hosts_file_on(&hosts, "");

    assert_eq!(std::fs::metadata(&hosts).unwrap().ino(), first);
    assert_eq!(std::fs::read_to_string(&hosts).unwrap(), written);
    assert!(!directory.path().join("hosts.firecrab").exists());
}

/// A full disk cuts the new file short. Without its managed line it would
/// still differ from the old file, and replacing the old file would drop it.
#[test]
fn a_hosts_file_that_did_not_fit_is_left_alone() {
    let directory = tempdir().unwrap();
    let hosts = directory.path().join("hosts");
    let before = "127.0.0.1 localhost\n10.0.0.9 db.local\n172.30.0.9\tfc-old # firecrab\n";
    std::fs::write(&hosts, before).unwrap();

    run_hosts_file_on(
        &hosts,
        "printf() { case \"$*\" in *'# firecrab'*) return 1 ;; esac; command printf \"$@\"; }",
    );

    assert_eq!(std::fs::read_to_string(&hosts).unwrap(), before);
    assert!(!directory.path().join("hosts.firecrab").exists());
}

/// The first `sudo` over SSH must not wait for DNS to give up on the name.
#[test]
fn the_boot_script_names_the_vm_before_sshd_starts() {
    for fallback in [true, false] {
        let script = provision::boot_script_for(fallback);
        let hosts = script.find("/etc/hosts.firecrab").expect("names the VM");
        let no_address = script
            .rfind("no-ipv4-address\" >/dev/console\n  exit 0\nfi\n")
            .unwrap();
        assert!(
            no_address < hosts && hosts < script.find("prestarted_sshd_pid=\"\"").unwrap(),
            "{script}"
        );
    }
}

#[test]
fn interrupted_runtime_setup_does_not_block_package_repair() {
    check_image_services_start(true, true);
}

#[test]
fn image_services_start_while_optional_package_install_waits() {
    check_image_services_start(false, false);
}

#[test]
fn preinstalled_ssh_starts_without_waiting_for_optional_packages() {
    check_image_services_start(true, false);
}

#[test]
fn failed_runtime_rules_block_applications_but_allow_ssh() {
    check_image_services_start(false, true);
}

fn check_image_services_start(preinstalled: bool, fail_runtime: bool) {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let services = root.join("services");
    std::fs::create_dir(&services).unwrap();
    let app = services.join("app");
    std::fs::write(&app, "#!/bin/sh\n: > \"$QA_APP_READY\"\n").unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    let other = services.join("database");
    std::fs::write(&other, "#!/bin/sh\n: > \"$QA_OTHER_READY\"\n").unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ssh = services.join("sshd");
    std::fs::write(
        &ssh,
        r#"#!/bin/sh
[ "$QA_PREINSTALLED_SSH" = true ] || [ -f "$QA_PACKAGES_DONE" ] || exit 92
echo started >> "$QA_SSH_STARTS"
: > "$QA_SSH_READY"
sleep 1
"#,
    )
    .unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let toolbox = root.join("bb");
    // The guest has BusyBox's setsid applet; macOS has no standalone setsid.
    // This fixture checks startup ordering and PID reuse, not session creation.
    std::fs::write(
        &toolbox,
        "#!/bin/sh\n[ \"$1\" != grep ] || exit 0\n[ \"$1\" != setsid ] || shift\nexec \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&toolbox, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fastfetch = root.join("fastfetch");
    std::fs::write(&fastfetch, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fastfetch, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ssh_binary = root.join("sshd-binary");
    if preinstalled {
        std::fs::write(&ssh_binary, "fixture").unwrap();
        std::fs::set_permissions(&ssh_binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let boot = provision::boot_script();
    let worker = &boot[boot.find("# Preinstalled SSH must").unwrap()..];
    let runtime = if fail_runtime {
        provision::PREPARE_RUNTIME.replace("systemd-tmpfiles", "false")
    } else {
        ":".to_owned()
    };
    let script = worker
        .replace(provision::NETWORK_VERDICT, ":")
        .replace(provision::PREPARE_RUNTIME, &runtime)
        .replace(
            provision::BASE_PACKAGE_INSTALL,
            r#"
attempt=0
while [ "$attempt" -lt 200 ]; do
  if [ "$QA_FAIL_RUNTIME" = true ]; then break; fi
  if [ -f "$QA_APP_READY" ]; then
    : > "$QA_PACKAGE_SAW_APP"
    break
  fi
  sleep 0.01
  attempt=$((attempt + 1))
done
if [ "$QA_PREINSTALLED_SSH" = true ]; then
  attempt=0
  while [ ! -f "$QA_SSH_READY" ] && [ "$attempt" -lt 200 ]; do
    sleep 0.01
    attempt=$((attempt + 1))
  done
  [ -f "$QA_SSH_READY" ] || exit 91
  : > "$QA_PACKAGE_SAW_SSH"
else
  [ ! -f "$QA_SSH_READY" ] || exit 91
fi
if [ "$QA_PREINSTALLED_SSH" != true ]; then
  : > "$QA_BINARY"
  chmod 755 "$QA_BINARY"
fi
: > "$QA_PACKAGES_DONE"
"#,
        )
        .replace("/etc/firecrab/services.d", services.to_str().unwrap())
        .replace("/run/firecrab", root.join("run").to_str().unwrap())
        .replace("/usr/bin/fastfetch", fastfetch.to_str().unwrap())
        .replace("/usr/sbin/sshd", ssh_binary.to_str().unwrap())
        .replace(
            ">/dev/console",
            &format!(">>{}", root.join("console").display()),
        );
    // The boot shell exits before its background package worker. Wait for that
    // worker here so its observations and exit status cannot race the assertions.
    let script = script
        .strip_suffix("exit 0\n")
        .expect("boot shell exits after starting the package worker");
    let script = format!("{script}wait \"$!\"\n");
    let ready = root.join("app-ready");
    let observed = root.join("package-saw-app");
    let ssh_ready = root.join("ssh-ready");
    let ssh_starts = root.join("ssh-starts");
    let output = std::process::Command::new("sh")
        .args(["-c", &script])
        .env("BB", &toolbox)
        .env("QA_FAIL_RUNTIME", fail_runtime.to_string())
        .env("QA_OTHER_READY", root.join("other-ready"))
        .env("QA_BINARY", &ssh_binary)
        .env("QA_APP_READY", &ready)
        .env("QA_PACKAGE_SAW_APP", &observed)
        .env("QA_PACKAGES_DONE", root.join("packages-done"))
        .env("QA_SSH_READY", &ssh_ready)
        .env("QA_SSH_STARTS", &ssh_starts)
        .env("QA_PACKAGE_SAW_SSH", root.join("package-saw-ssh"))
        .env("QA_PREINSTALLED_SSH", preinstalled.to_string())
        .output()
        .unwrap();
    let console = std::fs::read_to_string(root.join("console")).unwrap_or_default();
    assert!(
        output.status.success(),
        "{output:?}\nguest console:\n{console}"
    );
    assert!(
        root.join("packages-done").exists(),
        "The package worker must finish its startup observations"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let reported = || {
        std::fs::read_to_string(root.join("console"))
            .is_ok_and(|s| s.lines().any(|line| line == "FIRECRAB_STAGE ready"))
    };
    while (!reported()
        || !ssh_ready.exists()
        || (!fail_runtime && !root.join("other-ready").exists()))
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(observed.exists(), !fail_runtime, "{console}");
    assert_eq!(
        root.join("other-ready").exists(),
        !fail_runtime,
        "{console}"
    );
    if fail_runtime {
        assert!(
            console.contains("FIRECRAB_RUNTIME_FAILED tmpfiles")
                || String::from_utf8_lossy(&output.stderr)
                    .contains("FIRECRAB_RUNTIME_FAILED tmpfiles")
        );
        assert!(!ready.exists());
    }
    assert!(
        ssh_ready.exists(),
        "SSH must start when its binary is available"
    );
    assert_eq!(
        std::fs::read_to_string(ssh_starts).unwrap(),
        "started\n",
        "The package worker must not start a second live SSH service"
    );
    assert_eq!(root.join("package-saw-ssh").exists(), preinstalled);
    let console = std::fs::read_to_string(root.join("console")).unwrap();
    let stages: Vec<_> = console
        .lines()
        .filter_map(|line| line.strip_prefix("FIRECRAB_STAGE "))
        .collect();
    assert_eq!(stages, ["ssh:start", "ready"]);
}

#[tokio::test]
async fn inittab_commands_avoid_the_metacharacters_busybox_init_reroutes() {
    let directory = tempdir().expect("create fixture directory");
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "inittab", &application_layer()).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject a guest runtime");

    let inittab = String::from_utf8(read_guest(&tree, "/etc/inittab")).expect("inittab is text");
    for line in inittab.lines().filter(|line| !line.starts_with('#')) {
        let command = line.splitn(4, ':').nth(3).unwrap_or_default();
        // busybox init runs a command containing any of these through
        // `/bin/sh -c`, which a distroless image does not ship.
        assert!(
            !command.contains([
                '~', '`', '!', '$', '^', '&', '*', '(', ')', '=', '|', '\\', '{', '}', '[', ']',
                ';', '"', '\'', '<', '>', '?'
            ]),
            "inittab command must not need a shell: {command:?}"
        );
    }
}

#[test]
fn the_init_runs_the_shutdown_worker_and_reboots() {
    let text = provision::inittab(None);
    assert!(text.contains("::shutdown:/etc/firecrab/busybox sh /etc/firecrab/rc.shutdown\n"));
    assert!(text.contains("::ctrlaltdel:/etc/firecrab/busybox reboot\n"));
    assert!(!text.contains("poweroff"));
}

/// A place to run the shutdown scripts without a guest. The real ones end
/// every process they may signal and then reboot, so nothing in here may reach
/// the machine that runs the tests.
struct ShutdownSandbox {
    directory: TempDir,
}

impl ShutdownSandbox {
    /// `init` is the program of PID 1, `None` when it is the toolbox itself.
    fn new(init: Option<&str>) -> Self {
        let sandbox = Self {
            directory: tempdir().expect("create shutdown sandbox"),
        };
        let init = init.map_or_else(|| sandbox.path("busybox"), PathBuf::from);
        sandbox.program(
            "busybox",
            &format!(
                "PATH=/usr/bin:/bin\necho \"$*\" >>'{}'\n\
                 case $1 in readlink) echo '{}' ;; mkdir | touch | awk) exec \"$@\" ;;\n\
                 timeout) PATH='{}'; shift 4; exec \"$@\" ;; esac\n",
                sandbox.path("log").display(),
                init.display(),
                // Only the stub of `with_systemd`, never the host's systemctl.
                sandbox.directory.path().display()
            ),
        );
        sandbox
    }

    /// A guest whose systemd answers a request with exit status `status`.
    fn with_systemd(status: i32) -> Self {
        let sandbox = Self::new(Some("/usr/lib/systemd/systemd"));
        sandbox.program(
            "systemctl",
            &format!(
                "echo \"systemctl $*\" >>'{}'\nexit {status}\n",
                sandbox.path("log").display()
            ),
        );
        sandbox
    }

    fn program(&self, name: &str, body: &str) {
        let path = self.path(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).expect("write fake program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("make the fake program executable");
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path("log")).unwrap_or_default()
    }

    /// Index of the first log line that is exactly `line`.
    fn at(&self, line: &str) -> usize {
        let log = self.log();
        log.lines()
            .position(|logged| logged == line)
            .unwrap_or_else(|| panic!("{line:?} is missing: {log}"))
    }

    fn console(&self) -> String {
        std::fs::read_to_string(self.path("console")).unwrap_or_default()
    }

    /// `script` with every guest path inside the sandbox and every signal
    /// written to the log instead of sent.
    fn harmless(&self, script: &str) -> String {
        let log = self.path("log");
        let mut script = script.to_owned();
        for (guest, name) in [
            (provision::GUEST_TOOLBOX, "busybox"),
            (provision::GUEST_SHUTDOWN_WORKER, "rc.shutdown"),
            ("/run/firecrab", "run/firecrab"),
            ("/proc", "proc"),
            ("/dev/console", "console"),
        ] {
            script = script.replace(guest, self.path(name).to_str().expect("UTF-8 path"));
        }
        for signal in ["TERM -1", "KILL -1", "CONT -1", "TERM 1"] {
            script = script.replace(
                &format!("kill -{signal}"),
                &format!("echo {signal} >>'{}'", log.display()),
            );
        }
        assert!(!script.contains("/etc/firecrab/"), "{script}");
        assert!(!script.contains("kill -"), "{script}");
        // By name only, so that PATH decides which one runs.
        assert!(!script.contains("/systemctl"), "{script}");
        script
    }

    /// Runs `script` with `input` on stdin. Without a PATH, a call that misses
    /// the fake toolbox finds no program instead of the host's own `reboot`.
    fn run(&self, script: &str, input: &str) -> std::process::Output {
        use std::io::Write as _;
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &self.harmless(script)])
            .env("PATH", "/nonexistent")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("run a shutdown script");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(input.as_bytes())
            .expect("answer the script");
        child.wait_with_output().expect("wait for the script")
    }
}

fn appears_within(limit: std::time::Duration, seen: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while !seen() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

#[test]
fn the_shutdown_worker_ends_processes_before_it_makes_the_root_read_only() {
    let sandbox = ShutdownSandbox::new(Some("/sbin/init"));
    // A process that ignores every signal must not hold up the stop forever.
    std::fs::create_dir_all(sandbox.path("proc/42")).unwrap();
    std::fs::write(sandbox.path("proc/42/exe"), b"").unwrap();
    std::fs::write(
        sandbox.path("proc/mounts"),
        "/dev/root / ext4 rw 0 0\nproc /proc proc rw 0 0\n\
         /dev/vdb /data ext4 rw 0 0\n/dev/vdc /data/my\\040files ext4 rw 0 0\n\
         /dev/vdd /camera exfat rw 0 0\n/dev/vde /windows ntfs3 rw 0 0\n",
    )
    .unwrap();

    let output = sandbox.run(provision::SHUTDOWN_WORKER, "");

    assert!(output.status.success(), "{output:?}");
    let log = sandbox.log();
    let at = |line| sandbox.at(line);
    let console = sandbox.console();
    assert!(
        at("TERM -1") < at("KILL -1")
            && at("KILL -1") < at("mount -o remount,ro /")
            && at("mount -o remount,ro /") < at("reboot -f")
    );
    assert_eq!(console, "FIRECRAB_SHUTDOWN root-ro ok\n");
    // 3 s after TERM and 1 s after KILL.
    let waits = |from, to| {
        let between = log.lines().take(to).skip(from);
        between.filter(|line| *line == "sleep 0.1").count()
    };
    assert_eq!(waits(at("TERM -1"), at("KILL -1")), 30);
    assert_eq!(waits(at("KILL -1"), at("reboot -f")), 10);
    // Data volumes go first, the innermost mount before the one that holds it.
    assert!(
        at("KILL -1") < at("umount /data/my files")
            && at("umount /data/my files") < at("umount /data")
            && at("umount /data") < at("mount -o remount,ro /"),
        "{log}"
    );
    for volume in ["umount /camera", "umount /windows"] {
        assert!(at(volume) < at("mount -o remount,ro /"), "{log}");
    }
}

#[test]
fn the_shutdown_worker_leaves_the_stop_to_a_systemd_that_accepts_it() {
    let sandbox = ShutdownSandbox::with_systemd(0);

    let output = sandbox.run(provision::SHUTDOWN_WORKER, "");

    assert!(output.status.success(), "{output:?}");
    let log = sandbox.log();
    let at = |line| sandbox.at(line);
    assert!(
        at("timeout -s KILL 3 systemctl --no-block reboot") < at("sleep 5")
            && at("sleep 5") < at("KILL -1")
            && at("KILL -1") < at("sync"),
        "{log}"
    );
    assert!(!log.contains("TERM -1"), "{log}");
    assert!(!log.contains("reboot -f"), "{log}");
}

/// The host cuts the power when the guest does not end by itself, so a systemd
/// that refuses must not leave the guest's files unwritten.
#[test]
fn the_shutdown_worker_stops_the_guest_itself_when_systemd_refuses() {
    let sandbox = ShutdownSandbox::with_systemd(1);

    let output = sandbox.run(provision::SHUTDOWN_WORKER, "");

    assert!(output.status.success(), "{output:?}");
    let at = |line| sandbox.at(line);
    assert!(
        at("timeout -s KILL 3 systemctl --no-block reboot") < at("systemctl --no-block reboot")
            && at("systemctl --no-block reboot") < at("TERM -1")
            && at("TERM -1") < at("KILL -1")
            && at("KILL -1") < at("sync")
            && at("sync") < at("mount -o remount,ro /")
            && at("mount -o remount,ro /") < at("reboot -f"),
        "{}",
        sandbox.log()
    );
    assert_eq!(sandbox.console(), "FIRECRAB_SHUTDOWN root-ro ok\n");
}

#[test]
fn the_shutdown_entry_starts_after_the_host_says_go() {
    let sandbox = ShutdownSandbox::new(Some("/sbin/openrc-init"));

    let output = sandbox.run(provision::SHUTDOWN_ENTRY, "go\n");

    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout, "firecrab_stopping_v1\n");
    assert!(sandbox.path("run/firecrab/stopping").exists());
    // It is started in the background, so it is logged a little later.
    assert!(
        appears_within(std::time::Duration::from_secs(2), || sandbox
            .log()
            .contains("rc.shutdown")),
        "{}",
        sandbox.log()
    );
    assert!(!sandbox.log().contains("TERM 1"), "{}", sandbox.log());
}

/// After `go` the host waits for the guest to end, whatever `/run` looks like.
#[test]
fn the_shutdown_entry_starts_even_when_it_cannot_leave_its_mark() {
    let sandbox = ShutdownSandbox::new(Some("/sbin/openrc-init"));
    std::fs::create_dir(sandbox.path("run")).unwrap();
    std::fs::write(sandbox.path("run/firecrab"), b"in the way").unwrap();

    let output = sandbox.run(provision::SHUTDOWN_ENTRY, "go\n");

    assert!(output.status.success(), "{output:?}");
    assert!(
        appears_within(std::time::Duration::from_secs(2), || sandbox
            .log()
            .contains("rc.shutdown")),
        "{}",
        sandbox.log()
    );
}

/// Firecrab's own init has to stop respawning first, so it runs the worker.
#[test]
fn the_shutdown_entry_leaves_the_worker_to_firecrabs_own_init() {
    let sandbox = ShutdownSandbox::new(None);

    let output = sandbox.run(provision::SHUTDOWN_ENTRY, "go\n");

    assert!(output.status.success(), "{output:?}");
    let log = sandbox.log();
    assert!(log.lines().any(|line| line == "TERM 1"), "{log}");
    assert!(!log.contains("rc.shutdown"), "{log}");
}

#[test]
fn the_shutdown_entry_does_nothing_without_go() {
    // No input is what a lost connection looks like.
    for input in ["", "no\n"] {
        let sandbox = ShutdownSandbox::new(Some("/sbin/openrc-init"));

        let status = sandbox.run(provision::SHUTDOWN_ENTRY, input).status;

        let log = sandbox.log();
        assert_eq!(status.code(), Some(1), "{input:?}");
        assert!(
            !sandbox.path("run/firecrab/stopping").exists() && !log.contains("rc.shutdown"),
            "{input:?}: {log}"
        );
        assert_eq!(log, "", "{input:?}");
    }
}

#[tokio::test]
async fn usr_merged_images_are_provisioned_through_their_symlinked_sbin() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/sbin/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    // Ubuntu, Debian 12+, and Fedora all ship this. Refusing it would reject
    // the majority of real images outright.
    append_entry(
        &mut builder,
        "sbin",
        EntryType::Symlink,
        Some("usr/sbin"),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "usrmerge", &tar).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("a usr-merged image must be provisionable");

    assert!(
        std::fs::symlink_metadata(tree.join("sbin"))
            .expect("stat sbin")
            .file_type()
            .is_symlink(),
        "the image's own /sbin link is preserved"
    );
    assert!(tree.join("etc/firecrab/busybox").is_file());
    assert_eq!(
        std::fs::read_link(tree.join("usr/sbin/init")).expect("read init link"),
        Path::new(provision::GUEST_TOOLBOX)
    );
}

#[tokio::test]
async fn a_read_only_usr_sbin_preserves_native_systemd() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/sbin/",
        EntryType::Directory,
        None,
        &[],
        0o555,
    );
    append_entry(
        &mut builder,
        "usr/lib/systemd/systemd",
        EntryType::Regular,
        None,
        b"systemd",
        0o755,
    );
    append_entry(
        &mut builder,
        "usr/sbin/init",
        EntryType::Symlink,
        Some("../lib/systemd/systemd"),
        &[],
        0o777,
    );
    append_entry(
        &mut builder,
        "sbin",
        EntryType::Symlink,
        Some("usr/sbin"),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "ol9-sbin", &tar).await;
    let tree = merged.path().to_owned();
    assert_eq!(guest_mode(&tree, "/usr/sbin"), 0o555);

    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("Oracle Linux /usr/sbin 0555 must not block init replacement");

    assert_eq!(
        std::fs::read_link(tree.join("usr/sbin/init")).expect("read init link"),
        Path::new("../lib/systemd/systemd")
    );
    assert!(
        tree.join("usr/lib/systemd/systemd").is_file(),
        "the image's systemd must not be followed and overwritten"
    );
    assert_eq!(
        guest_mode(&tree, "/usr/sbin"),
        0o555,
        "injection must put the image's /usr/sbin mode back"
    );
}

#[tokio::test]
async fn a_read_only_usr_sbin_without_init_can_still_receive_the_toolbox_link() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/sbin/",
        EntryType::Directory,
        None,
        &[],
        0o555,
    );
    append_entry(
        &mut builder,
        "sbin",
        EntryType::Symlink,
        Some("usr/sbin"),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "rl9-sbin", &tar).await;
    let tree = merged.path().to_owned();
    assert_eq!(guest_mode(&tree, "/usr/sbin"), 0o555);
    assert!(!tree.join("usr/sbin/init").exists());

    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("Rocky /usr/sbin 0555 must not block creating /sbin/init");

    assert_eq!(
        std::fs::read_link(tree.join("usr/sbin/init")).expect("created init link"),
        Path::new(provision::GUEST_TOOLBOX)
    );
    assert_eq!(guest_mode(&tree, "/usr/sbin"), 0o555);
}

#[tokio::test]
async fn a_late_failure_restores_a_read_only_usr_sbin_and_its_init() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/sbin/",
        EntryType::Directory,
        None,
        &[],
        0o555,
    );
    append_entry(
        &mut builder,
        "usr/sbin/init",
        EntryType::Symlink,
        Some("../lib/systemd/systemd"),
        &[],
        0o777,
    );
    append_entry(
        &mut builder,
        "sbin",
        EntryType::Symlink,
        Some("usr/sbin"),
        &[],
        0o777,
    );
    append_entry(
        &mut builder,
        "usr/local",
        EntryType::Regular,
        None,
        b"not a directory",
        0o644,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "ol9-late", &tar).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a blocked /usr/local must fail after unlocking /usr/sbin");
    assert_matches!(
        error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::NonDirectoryAncestor { .. },
            ..
        }
    );
    assert_eq!(snapshot(&tree), before);
    assert_eq!(guest_mode(&tree, "/usr/sbin"), 0o555);
    assert_eq!(
        std::fs::read_link(tree.join("usr/sbin/init")).expect("read restored init"),
        Path::new("../lib/systemd/systemd")
    );
}

#[tokio::test]
async fn an_image_supplied_init_is_replaced_without_touching_its_target() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "lib/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "lib/systemd",
        EntryType::Regular,
        None,
        b"systemd",
        0o755,
    );
    append_entry(
        &mut builder,
        "sbin/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    append_entry(
        &mut builder,
        "sbin/init",
        EntryType::Symlink,
        Some("/lib/systemd"),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "systemd", &tar).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject over an image-supplied init");

    assert_eq!(
        std::fs::read_link(tree.join("sbin/init")).expect("read init link"),
        Path::new(provision::GUEST_TOOLBOX)
    );
    // The final component is never followed, so the link was replaced rather
    // than written through onto systemd's own program.
    assert_eq!(read_guest(&tree, "/lib/systemd"), b"systemd");
}

#[tokio::test]
async fn a_symlinked_ancestor_pointing_outside_the_tree_is_clamped_to_it() {
    let directory = tempdir().expect("create fixture directory");
    let outside = directory.path().join("outside");
    std::fs::create_dir(&outside).expect("create outside directory");
    std::fs::write(outside.join("inittab"), b"untouched").expect("write outside sentinel");

    let mut builder = Builder::new(Vec::new());
    append_entry(
        &mut builder,
        "etc",
        EntryType::Symlink,
        Some(&outside.to_string_lossy()),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "escape", &tar).await;
    let tree = merged.path().to_owned();
    provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("an escaping ancestor is re-rooted, not refused");

    // The absolute target was re-rooted at the tree, so the host file outside
    // it never saw a write.
    assert_eq!(
        std::fs::read(outside.join("inittab")).unwrap(),
        b"untouched"
    );
    let inside = tree.join(outside.strip_prefix("/").expect("absolute outside path"));
    assert!(inside.join("inittab").is_file(), "the write landed in-tree");
}

#[tokio::test]
async fn a_non_directory_ancestor_refuses_the_injection_and_restores_the_tree() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(
        &mut builder,
        "etc",
        EntryType::Regular,
        None,
        b"not a directory",
        0o644,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "blocked", &tar).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a file where /etc belongs must fail the injection");
    assert_matches!(
        error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::NonDirectoryAncestor { .. },
            ..
        }
    );
    // A failed injection is not allowed to damage the caller's merged tree.
    assert_eq!(snapshot(&tree), before);
}

#[tokio::test]
async fn a_symlink_cycle_is_refused_before_any_guest_file_is_written() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(
        &mut builder,
        "etc",
        EntryType::Symlink,
        Some("etc2"),
        &[],
        0o777,
    );
    append_entry(
        &mut builder,
        "etc2",
        EntryType::Symlink,
        Some("etc"),
        &[],
        0o777,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "cycle", &tar).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a symlink cycle must fail the injection");
    assert_matches!(error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::SymlinkLoop { limit },
            ..
        } if limit == 40);
    assert_eq!(snapshot(&tree), before);
}

#[tokio::test]
async fn guest_injection_refusals_render_operator_readable_messages() {
    let rendered = [
        ResolveError::GuestPathUnusable {
            path: "/sbin/init".to_owned(),
            reason: GuestPathViolation::SymlinkLoop { limit: 40 },
        },
        ResolveError::GuestInjectionIo {
            operation: "create guest file",
            path: PathBuf::from("/trees/rootfs/etc/inittab"),
            source: io::Error::other("disk is full"),
        },
        ResolveError::GuestInjectionCancelled {
            path: PathBuf::from("/trees/rootfs"),
        },
    ]
    .map(|error| error.to_string());

    assert!(rendered[0].contains("40 symbolic links"));
    assert!(rendered[1].contains("disk is full"));
    assert!(rendered[2].contains("cancelled"));
}

#[tokio::test]
async fn a_late_failure_restores_an_image_supplied_init() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(
        &mut builder,
        "sbin/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    append_entry(
        &mut builder,
        "sbin/init",
        EntryType::Regular,
        None,
        b"the image's own init",
        0o755,
    );
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    // The metrics agent is installed last, so a blocked /usr/local fails the
    // injection only after the init has already been displaced.
    append_entry(
        &mut builder,
        "usr/local",
        EntryType::Regular,
        None,
        b"not a directory",
        0o644,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "late", &tar).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a blocked /usr/local must fail the injection");
    assert_matches!(
        error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::NonDirectoryAncestor { .. },
            ..
        }
    );
    // Everything is put back, including the init that had been moved aside.
    assert_eq!(snapshot(&tree), before);
    assert_eq!(read_guest(&tree, "/sbin/init"), b"the image's own init");
}

#[tokio::test]
async fn a_late_failure_restores_passwd_and_securetty_edits() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "bin/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "bin/bash",
        EntryType::Regular,
        None,
        b"bash",
        0o755,
    );
    append_entry(&mut builder, "etc/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "etc/passwd",
        EntryType::Regular,
        None,
        b"root:x:0:0:root:/root:/bin/sh\n",
        0o640,
    );
    append_entry(
        &mut builder,
        "etc/securetty",
        EntryType::Regular,
        None,
        b"console\n",
        0o600,
    );
    append_entry(&mut builder, "usr/", EntryType::Directory, None, &[], 0o755);
    append_entry(
        &mut builder,
        "usr/local",
        EntryType::Regular,
        None,
        b"not a directory",
        0o644,
    );
    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "late-passwd", &finish(builder)).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a blocked /usr/local must fail after passwd edits");
    assert_matches!(
        error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::NonDirectoryAncestor { .. },
            ..
        }
    );
    assert_eq!(snapshot(&tree), before);
    assert_eq!(
        read_guest(&tree, "/etc/passwd"),
        b"root:x:0:0:root:/root:/bin/sh\n"
    );
    assert_eq!(read_guest(&tree, "/etc/securetty"), b"console\n");
    assert_eq!(guest_mode(&tree, "/etc/passwd"), 0o640);
    assert_eq!(guest_mode(&tree, "/etc/securetty"), 0o600);
}

#[tokio::test]
async fn a_directory_occupying_a_guest_file_path_is_refused() {
    let directory = tempdir().expect("create fixture directory");
    let mut builder = Builder::new(Vec::new());
    append_entry(&mut builder, "etc/", EntryType::Directory, None, &[], 0o755);
    // Deleting an image's directory tree to make room is not this stage's call.
    append_entry(
        &mut builder,
        "etc/inittab/",
        EntryType::Directory,
        None,
        &[],
        0o755,
    );
    let tar = finish(builder);

    let toolbox = toolbox(&directory, "busybox", &static_program()).await;
    let merged = merged(&directory, "dirpath", &tar).await;
    let tree = merged.path().to_owned();
    let before = snapshot(&tree);

    let error = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect_err("a directory where /etc/inittab belongs must fail");
    assert_matches!(
        error,
        ResolveError::GuestPathUnusable {
            reason: GuestPathViolation::NonDirectoryAncestor { .. },
            ..
        }
    );
    assert_eq!(snapshot(&tree), before);
}

#[tokio::test]
async fn a_provisioned_tree_records_the_program_it_will_boot() {
    let directory = tempdir().expect("create fixture directory");
    let program = static_program();
    let toolbox = toolbox(&directory, "busybox", &program).await;

    let merged = merged(&directory, "recorded", &application_layer()).await;
    let provisioned = provision::inject_with_toolbox(merged, &toolbox)
        .await
        .expect("inject a guest runtime");

    assert_eq!(
        provisioned.toolbox_digest(),
        &Sha256Digest::of_bytes(&program)
    );
}

/// `debugfs`-audited: apt-get and zypper images ship no `systemd-udevd`
/// (issue #225), while dnf-based Rocky already carries it and apk-based
/// Alpine isn't systemd at all. Pull `udev` in only where it's confirmed
/// missing and a real, separate package.
#[test]
fn base_package_install_pulls_in_udev_where_systemd_ships_without_it() {
    let script = provision::BASE_PACKAGE_INSTALL;

    // Each branch's command may wrap onto a continuation line (apt-get's
    // `\`), so join unindented and compare each `elif` block, not one line.
    let joined = script.replace("\\\n", " ");
    let block_with = |needle: &str| {
        joined
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no line contains {needle:?} in:\n{joined}"))
    };

    assert!(
        block_with("PACKAGES=").contains("udev"),
        "Debian/Ubuntu ship no systemd-udevd on a minimal OCI base — #225"
    );
    assert!(
        block_with("zypper --non-interactive install").contains("udev"),
        "openSUSE ships no systemd-udevd on a minimal OCI base — #225"
    );

    // Rocky/RHEL already carries systemd-udev; Alpine isn't systemd; Arch
    // folds udev into the `systemd` package itself — adding a separate
    // `udev` package there would 404 and break the whole install chain.
    for needle in ["dnf install", "microdnf -y install", "yum install"] {
        assert!(
            !block_with(needle).contains("udev"),
            "{needle} line must stay untouched — dnf-family already ships systemd-udev"
        );
    }
    assert!(
        !block_with("add --no-cache iputils").contains("udev"),
        "Alpine is not systemd"
    );
    assert!(
        !block_with("pacman -Sy").contains("udev"),
        "Arch folds udev into the systemd package; a separate `udev` package does not exist"
    );
}

/// The fake timeout refuses to interrupt a dpkg transaction.
fn apt_fixture() -> TempDir {
    let directory = tempdir().unwrap();
    let root = directory.path();
    for (name, body) in [
        ("dpkg", "echo recover >> log; exit 1"),
        (
            "timeout",
            r#"
echo "timeout $*" >> log
case " $* " in
  *" --download-only "*|*" update "*) shift; exec "$@" ;;
  *) exit 99 ;;
esac
"#,
        ),
        (
            "apt-cache",
            r#"
echo "cache $*" >> log
[ "$1" = gencaches ] && [ "$FAILURE" != update-once ]
"#,
        ),
        (
            "apt-get",
            r#"
echo "apt $*" >> log
case " $* " in
  *" --download-only "*) stage=download ;;
  *" --no-download "*) stage=configure ;;
  *" update "*) stage=update ;;
  *" clean "*) : > cleaned; exit 0 ;;
  *) exit 98 ;;
esac
[ "$FAILURE" != "$stage" ] || exit 1
case "$stage:$FAILURE" in
  update:update-once) [ ! -e lists/archive_Packages ] || exit 1 ;;
  update:busy-retry) grep -q '^sleep 2$' log || exit 1 ;;
  update:offline) grep -q '^sleep 40$' log || exit 1 ;;
  download:download-once) [ "$(grep -c '^recover$' log)" -eq 2 ] || exit 1 ;;
  configure:configure-once) [ -f cleaned ] || exit 1 ;;
esac
[ "$stage" != configure ] || { touch installed; chmod 755 installed; }
"#,
        ),
        (
            "bb",
            r#"
case "$1" in
  pidof)
    [ "$*" = "pidof apt apt-get dpkg unattended-upgr" ] || exit 1
    case "$FAILURE" in
      busy) exit 0 ;;
      busy-retry) grep -q '^apt update ' log && ! grep -q '^sleep 2$' log ;;
      *) exit 1 ;;
    esac ;;
  sleep) echo "$*" >> log ;;
  rm) echo "$*" >> log; [ "$2" = -f ] && [ "$3" = lists/archive_Packages ] && unlink "$3" ;;
  sync) echo "sync $(cat stamp 2>/dev/null)" >> log ;;
  *) exit 97 ;;
esac
"#,
        ),
    ] {
        let path = root.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let lists = root.join("lists");
    std::fs::create_dir_all(lists.join("partial")).unwrap();
    std::fs::create_dir(lists.join("auxfiles")).unwrap();
    for name in [
        "archive_Packages",
        "lock",
        "partial/current",
        "auxfiles/current",
    ] {
        std::fs::write(lists.join(name), b"index").unwrap();
    }
    directory
}

fn zypper_fixture() -> TempDir {
    let directory = tempdir().unwrap();
    for (name, body) in [
        (
            "zypper",
            r#"
echo "zypper $*" >> log
case " $* " in
  *" clean --all "*) touch cleaned; exit 0 ;;
  *" install "*) ;;
  *) exit 98 ;;
esac
case "$FAILURE" in
  damaged) [ -e cleaned ] || exit 106 ;;
  skipped) touch installed; exit 106 ;;
  missing) exit 106 ;;
  offline) exit 4 ;;
esac
touch installed
"#,
        ),
        ("rpm", "[ -e installed ]"),
        ("bb", r#"[ "$1" = sync ] || exit 97"#),
    ] {
        let path = directory.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    directory
}

#[test]
fn zypper_fetches_its_metadata_again_after_a_failed_install() {
    for (failure, installs, complete) in [
        ("", 1, true),
        ("damaged", 2, true),
        ("skipped", 2, true),
        ("missing", 2, false),
        ("offline", 2, false),
    ] {
        let directory = zypper_fixture();
        let root = directory.path();
        let commands = run_apt(root, failure);
        let lines: Vec<_> = commands.lines().collect();
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains(" install "))
                .count(),
            installs,
            "{failure}: {commands}"
        );
        if installs == 2 {
            assert_eq!(lines[1], "zypper --non-interactive clean --all");
        }
        assert_eq!(root.join("stamp").exists(), complete, "{failure}");
        let console = std::fs::read_to_string(root.join("console")).unwrap();
        assert_eq!(console.contains("FIRECRAB_PACKAGES_FAILED"), !complete);
    }
}

fn run_apt(root: &Path, failure: &str) -> String {
    let script = provision::BASE_PACKAGE_INSTALL
        .replace("/usr/bin/", "./")
        .replace("/var/lib/apt/lists", "lists")
        .replace("/usr/sbin/sshd", "installed")
        .replace("/etc/firecrab/base-packages.ok", "stamp")
        .replace(">/dev/console", ">>console");
    let output = std::process::Command::new("sh")
        .current_dir(root)
        .args(["-c", &script])
        .env("BB", "./bb")
        .env("FAILURE", failure)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    std::fs::read_to_string(root.join("log")).unwrap_or_default()
}

#[test]
fn a_running_apt_keeps_its_lists_and_defers_configuration_to_the_next_boot() {
    let directory = apt_fixture();
    let root = directory.path();
    let log = run_apt(root, "busy");
    assert_eq!(log, "sleep 2\n".repeat(300));
    let console = std::fs::read_to_string(root.join("console")).unwrap();
    assert_eq!(console.lines().count(), 1);
    assert!(console.contains("FIRECRAB_PACKAGES_FAILED"));
    assert!(!root.join("stamp").exists());
    assert!(root.join("lists/archive_Packages").exists());
    run_apt(root, "");
    assert!(root.join("installed").exists());
}

#[test]
fn an_apt_index_retry_waits_for_another_package_manager_before_checking_lists() {
    let directory = apt_fixture();
    let log = run_apt(directory.path(), "busy-retry");
    assert!(
        log.contains("sleep 10\nsleep 2\ncache gencaches\n"),
        "{log}"
    );
    assert!(directory.path().join("stamp").exists());
}

#[test]
fn only_unreadable_indexes_are_replaced_after_update_failure() {
    for failure in ["update-once", "offline", "update"] {
        let directory = apt_fixture();
        let root = directory.path();
        let commands = run_apt(root, failure);
        let damaged = failure == "update-once";
        let removed: Vec<_> = commands.lines().filter(|s| s.starts_with("rm ")).collect();
        assert_eq!(
            removed,
            &["rm -f lists/archive_Packages"][..usize::from(damaged)]
        );
        assert_eq!(
            commands.matches("cache gencaches\n").count(),
            if damaged { 1 } else { 3 }
        );
        assert_eq!(root.join("lists/archive_Packages").exists(), !damaged);
        for name in ["lock", "partial/current", "auxfiles/current"] {
            assert_eq!(
                std::fs::read(root.join("lists").join(name)).unwrap(),
                b"index"
            );
        }
        assert_eq!(root.join("stamp").exists(), failure != "update");
    }
}

#[test]
fn a_linked_lists_directory_is_never_emptied() {
    let directory = apt_fixture();
    let root = directory.path();
    std::fs::rename(root.join("lists"), root.join("other")).unwrap();
    std::os::unix::fs::symlink("other", root.join("lists")).unwrap();
    run_apt(root, "update-once");
    assert!(root.join("other/archive_Packages").exists());
    assert!(!root.join("stamp").exists());
}

#[test]
fn a_failed_download_keeps_the_packages_that_finished() {
    let directory = apt_fixture();
    let root = directory.path();
    let commands = run_apt(root, "download-once");
    assert!(!commands.contains("apt clean"));
    assert_eq!(commands.matches("recover\n").count(), 2);
    assert!(root.join("installed").exists());
}

#[test]
fn only_an_empty_old_stamp_with_missing_ssh_restarts_package_installation() {
    let directory = apt_fixture();
    let root = directory.path();
    std::fs::write(root.join("stamp"), b"").unwrap();
    let log = run_apt(root, "");
    assert!(root.join("installed").exists());
    assert_eq!(std::fs::read(root.join("stamp")).unwrap(), b"synced\n");
    std::fs::write(root.join("stamp"), b"").unwrap();
    assert_eq!(run_apt(root, ""), log);
}

#[test]
fn removing_ssh_after_a_synced_install_is_respected() {
    let directory = apt_fixture();
    let root = directory.path();
    std::fs::write(root.join("stamp"), b"synced\n").unwrap();
    assert!(run_apt(root, "").is_empty());
    assert!(!root.join("installed").exists());
}

#[test]
fn apt_install_bounds_downloads_but_finishes_interrupted_configuration() {
    for failure in [
        "",
        "update",
        "offline",
        "update-once",
        "download",
        "configure",
        "download-once",
        "configure-once",
    ] {
        let directory = apt_fixture();
        let root = directory.path();
        let commands = run_apt(root, failure);
        assert!(commands.starts_with("recover\n"), "{commands}");
        let retries = failure.starts_with("download") || failure.starts_with("configure");
        let success = matches!(failure, "" | "offline") || failure.ends_with("-once");
        let updates = match failure {
            "offline" | "update" => 4,
            "update-once" => 2,
            _ => 1,
        };
        let downloads = if failure == "update" {
            0
        } else if retries {
            2
        } else {
            1
        };
        assert_eq!(
            commands.matches("timeout 600 ").count(),
            updates + downloads,
            "{commands}"
        );
        assert_eq!(
            commands.matches("recover\n").count(),
            1 + usize::from(retries)
        );
        assert_eq!(
            commands.matches("apt clean\nrecover\n").count(),
            usize::from(failure.starts_with("configure"))
        );
        let sleeps: Vec<_> = commands
            .lines()
            .filter_map(|s| s.strip_prefix("sleep "))
            .collect();
        assert_eq!(sleeps, &["10", "20", "40"][..updates - 1]);
        for option in [
            "Acquire::ForceIPv4=true",
            "APT::Update::Error-Mode=any",
            "Acquire::Languages=none",
        ] {
            assert!(commands.contains(option), "{commands}");
        }
        assert_eq!(root.join("installed").exists(), success, "{commands}");
        assert_eq!(root.join("stamp").exists(), success, "{commands}");
        assert_eq!(
            commands.ends_with("sync \nsync synced\n"),
            success,
            "{commands}"
        );
        let console = std::fs::read_to_string(root.join("console")).unwrap_or_default();
        assert_eq!(
            console
                .matches("FIRECRAB_APT_FAILED stage=update exit=1")
                .count(),
            updates - usize::from(failure != "update")
        );
        let stages: Vec<_> = console
            .lines()
            .filter_map(|s| s.strip_prefix("FIRECRAB_STAGE "))
            .collect();
        assert_eq!(
            stages.iter().filter(|s| **s == "packages:update").count(),
            updates
        );
        assert_eq!(console.contains("FIRECRAB_PACKAGES_FAILED"), !success);
        if success {
            assert!(stages.ends_with(&["packages:download", "packages:install"]));
            assert!(commands.contains("--fix-broken --no-install-recommends --no-download"));
            assert_eq!(run_apt(root, failure), commands);
        } else {
            assert!(console.contains(&format!("FIRECRAB_APT_FAILED stage={failure} exit=1")));
            if failure != "configure" {
                assert!(!commands.contains("--no-download"), "{commands}");
            }
        }
    }
}

#[test]
fn pacman_drops_a_stale_database_lock_before_first_boot_installation() {
    check_pacman_lock(false);
}

#[test]
fn a_running_pacman_keeps_its_database_lock() {
    check_pacman_lock(true);
}

fn check_pacman_lock(busy: bool) {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let lock = root.join("db.lck");
    std::fs::write(&lock, b"").unwrap();
    for (name, body) in [
        ("pacman", r#": > called; test ! -e db.lck"#),
        (
            "bb",
            r#"
case "$1" in
  pidof) [ "$*" = "pidof pacman" ] && [ "$BUSY" = true ] ;;
  sleep) echo "$*" >> log ;;
  rm) test "$3" = db.lck && unlink db.lck ;;
  sync) exit 0 ;;
  *) exit 1 ;;
esac
"#,
        ),
    ] {
        let path = root.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let script = provision::BASE_PACKAGE_INSTALL
        .replace("/usr/bin/", "./")
        .replace("/sbin/apk", "./apk")
        .replace("/var/lib/pacman/db.lck", "db.lck")
        .replace("/etc/firecrab/base-packages.ok", "stamp")
        .replace(">/dev/console", ">>console");
    let status = std::process::Command::new("sh")
        .current_dir(root)
        .args(["-c", &script])
        .env("BB", "./bb")
        .env("BUSY", busy.to_string())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(lock.exists(), busy);
    assert_eq!(root.join("called").exists(), !busy);
    assert_eq!(root.join("stamp").exists(), !busy);
    if busy {
        assert_eq!(
            std::fs::read_to_string(root.join("log")).unwrap(),
            "sleep 2\n".repeat(300)
        );
        let console = std::fs::read_to_string(root.join("console")).unwrap();
        assert_eq!(console.lines().count(), 1);
        assert!(console.contains("FIRECRAB_PACKAGES_FAILED"));
    }
}

#[test]
fn dnf_recovers_metadata_once_and_never_stamps_a_failed_install() {
    for failure in ["none", "first", "always", "clean"] {
        let directory = tempdir().unwrap();
        let root = directory.path();
        for (name, body) in [
            ("bb", r#"test "$1" = sync"#),
            (
                "dnf",
                r#"
echo "$*" >> "$TEST_LOG"
case "$1" in
  clean) [ "$FAILURE" != clean ] ;;
  install)
    n=$(/bin/cat "$TEST_COUNT" 2>/dev/null || echo 0)
    n=$((n+1)); echo "$n" > "$TEST_COUNT"
    [ "$FAILURE" != always ] && { [ "$FAILURE" = none ] || [ "$n" -gt 1 ]; }
    ;;
  *) exit 99 ;;
esac
"#,
            ),
        ] {
            let path = root.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let has_curl = failure != "always";
        if has_curl {
            std::fs::copy(root.join("bb"), root.join("curl")).unwrap();
        }
        let stamp = root.join("stamp");
        let script = provision::BASE_PACKAGE_INSTALL
            .replace(
                "/usr/bin/apt-get",
                root.join("missing-apt").to_str().unwrap(),
            )
            .replace("/usr/bin/dnf", root.join("dnf").to_str().unwrap())
            .replace("/etc/firecrab/base-packages.ok", stamp.to_str().unwrap())
            .replace(
                ">/dev/console",
                &format!(">>{}", root.join("console").display()),
            );
        let output = std::process::Command::new("/bin/sh")
            .env("PATH", root)
            .args(["-c", &script])
            .env("BB", root.join("bb"))
            .env("TEST_LOG", root.join("log"))
            .env("TEST_COUNT", root.join("count"))
            .env("FAILURE", failure)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let log = std::fs::read_to_string(root.join("log")).unwrap();
        for install in log.lines().filter(|line| line.starts_with("install ")) {
            let names: Vec<_> = install.split_ascii_whitespace().collect();
            assert_eq!(names.contains(&"curl"), !has_curl, "{install}");
            assert!(names.contains(&"openssh-server"));
        }
        assert_eq!(stamp.exists(), matches!(failure, "none" | "first"), "{log}");
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with("install "))
                .count(),
            if matches!(failure, "none" | "clean") {
                1
            } else {
                2
            },
            "{log}"
        );
        if failure != "none" {
            assert!(log.contains("clean metadata"), "{log}");
            let console = std::fs::read_to_string(root.join("console")).unwrap();
            assert!(console.contains("FIRECRAB_DNF_RETRY"), "{console}");
            assert_eq!(
                console.contains("FIRECRAB_PACKAGES_FAILED"),
                matches!(failure, "always" | "clean")
            );
        }
        if matches!(failure, "first" | "always") {
            assert!(log.contains("--setopt=zchunk=False"), "{log}");
        }
    }
}

#[test]
fn apk_retries_transient_failures_without_stamping_permanent_failures() {
    for location in ["sbin/apk", "usr/bin/apk"] {
        for failure in ["none", "first", "always"] {
            let directory = tempdir().unwrap();
            let root = directory.path();
            for (name, body) in [
                ("bb", "[ \"$1\" != sleep ] || exit 0; exec \"$@\""),
                (
                    location,
                    r#"
n=$(cat "$TEST_COUNT" 2>/dev/null || echo 0)
n=$((n+1)); echo "$n" > "$TEST_COUNT"
if [ "$FAILURE" = always ] || { [ "$FAILURE" = first ] && [ "$n" -eq 1 ]; }; then
  exit 7
fi
"#,
                ),
            ] {
                let path = root.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let stamp = root.join("stamp");
            let count = root.join("count");
            let console = root.join("console");
            let mut script = provision::BASE_PACKAGE_INSTALL.to_owned();
            for name in ["apt-get", "dnf", "microdnf", "yum"] {
                script = script.replace(
                    &format!("/usr/bin/{name}"),
                    root.join(format!("missing-{name}")).to_str().unwrap(),
                );
            }
            script = script
                .replace("/sbin/apk", root.join("sbin/apk").to_str().unwrap())
                .replace("/usr/bin/apk", root.join("usr/bin/apk").to_str().unwrap())
                .replace("/etc/firecrab/base-packages.ok", stamp.to_str().unwrap())
                .replace(">/dev/console", &format!(">>{}", console.display()));
            let run = || {
                std::process::Command::new("sh")
                    .args(["-c", &script])
                    .env("BB", root.join("bb"))
                    .env("TEST_COUNT", &count)
                    .env("FAILURE", failure)
                    .output()
                    .unwrap()
            };
            let output = run();
            assert!(output.status.success(), "{output:?}");
            let attempts = std::fs::read_to_string(&count).unwrap();
            assert_eq!(
                attempts.trim(),
                match failure {
                    "none" => "1",
                    "first" => "2",
                    _ => "3",
                },
                "{location}: {failure}"
            );
            assert_eq!(stamp.exists(), failure != "always", "{location}: {failure}");
            if failure != "none" {
                let log = std::fs::read_to_string(&console).unwrap();
                assert!(
                    log.contains("FIRECRAB_APK_FAILED attempt=1 exit=7"),
                    "{log}"
                );
                assert_eq!(
                    log.contains("FIRECRAB_PACKAGES_FAILED"),
                    failure == "always"
                );
            }
            if failure != "always" {
                assert!(run().status.success());
                assert_eq!(std::fs::read_to_string(&count).unwrap(), attempts);
            }
        }
    }
}

/// #223: `exit` must look like it did something. Both console entry points
/// gate the banner on a tmpfs marker (`/run` is wiped every real reboot),
/// so it only fires on an actual respawn, never on the guest's first attach.
#[test]
fn console_and_agetty_wrapper_gate_the_session_banner_on_a_tmpfs_marker() {
    for script in [
        provision::console_script(),
        provision::agetty_wrapper_script("/usr/sbin/agetty"),
    ] {
        let marker_check = script
            .find("if [ -f /run/firecrab-console-active ]")
            .unwrap_or_else(|| panic!("no first-attach guard in:\n{script}"));
        let banner = script
            .find("session ended")
            .unwrap_or_else(|| panic!("no session-ended banner in:\n{script}"));
        let touch = script
            .find("touch /run/firecrab-console-active")
            .unwrap_or_else(|| panic!("marker is never (re)created in:\n{script}"));
        assert!(
            marker_check < banner,
            "banner must be inside the marker-file guard, not unconditional: {script}"
        );
        assert!(
            touch > banner,
            "marker must be (re)touched after printing, so the very next \
             respawn also sees it: {script}"
        );
    }
}

/// #303: a respawned console tells the host the previous login session ended.
/// The marker comes before the human banner: the host closes attached viewers
/// at the marker, so they never see a "starting a new one" line meant for the
/// next session.
#[test]
fn every_console_entry_point_emits_the_session_ended_marker_before_the_banner() {
    for script in [
        provision::console_script(),
        provision::agetty_wrapper_script("/usr/sbin/agetty"),
        provision::serial_console_script(),
    ] {
        let guard = script
            .find("if [ -f /run/firecrab-console-active ]")
            .unwrap_or_else(|| panic!("no first-attach guard in:\n{script}"));
        let marker = script
            .find(crate::console_session::session_ended_marker_printf!())
            .unwrap_or_else(|| panic!("no session-ended marker in:\n{script}"));
        let banner = script
            .find("session ended")
            .unwrap_or_else(|| panic!("no session-ended banner in:\n{script}"));
        assert!(guard < marker, "marker must be guarded: {script}");
        assert!(marker < banner, "marker must precede the banner: {script}");
    }
}

#[test]
fn serial_consoles_fall_back_without_login_and_select_an_existing_login_program() {
    for native in [false, true] {
        for login in [None, Some("login_bin"), Some("login_usr")] {
            let directory = tempdir().unwrap();
            let root = directory.path();
            for (name, body) in [
                ("busybox", "exec \"$@\""),
                ("agetty", "printf 'GETTY %s\\n' \"$*\""),
                ("console", "echo CONSOLE_READY"),
            ] {
                let path = root.join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            if let Some(name) = login {
                let path = root.join(name);
                std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let mut script = if native {
                provision::serial_console_script()
            } else {
                provision::agetty_wrapper_script("/usr/sbin/agetty")
            };
            script = script.replace("exec </dev/ttyS0 >/dev/ttyS0 2>&1\n", "");
            for (guest, name) in [
                ("/usr/bin/login", "login_usr"),
                ("/bin/login", "login_bin"),
                ("/usr/sbin/agetty", "agetty"),
                ("/sbin/agetty", "agetty"),
                (provision::GUEST_TOOLBOX, "busybox"),
                ("/etc/firecrab/rc.console", "console"),
                ("/run/firecrab-console-active", "marker"),
            ] {
                script = script.replace(guest, root.join(name).to_str().unwrap());
            }
            let output = std::process::Command::new("sh")
                .args(["-c", &script])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            if let Some(name) = login {
                assert!(
                    stdout.contains("GETTY --autologin root --login-program"),
                    "{stdout}"
                );
                assert!(
                    stdout.contains(root.join(name).to_str().unwrap()),
                    "{stdout}"
                );
                assert!(!stdout.contains("CONSOLE_READY"), "{stdout}");
            } else {
                assert_eq!(stdout, "CONSOLE_READY\n");
            }
        }
    }
}

/// Run the whole merge → activation → ext4 → specialization path. A native
/// inittab must survive VM starts, and metrics/readiness must not be registered
/// a second time by the catalog specialization helpers.
#[tokio::test]
async fn native_init_registration_survives_specialization() {
    for systemd in [true, false] {
        let directory = tempdir().unwrap();
        let mut builder = Builder::new(Vec::new());
        let binary = if systemd {
            "usr/lib/systemd/systemd"
        } else {
            "bin/busybox"
        };
        append_entry(
            &mut builder,
            binary,
            EntryType::Regular,
            None,
            b"native-init",
            0o755,
        );
        append_entry(
            &mut builder,
            "sbin/init",
            EntryType::Symlink,
            Some(if systemd {
                "/usr/lib/systemd/systemd"
            } else {
                "/bin/busybox"
            }),
            &[],
            0o777,
        );
        if !systemd {
            append_entry(
                &mut builder,
                "sbin/openrc-run",
                EntryType::Regular,
                None,
                b"runner",
                0o755,
            );
        }
        if !systemd {
            append_entry(
                &mut builder,
                "sbin/openrc",
                EntryType::Regular,
                None,
                b"openrc",
                0o755,
            );
        }
        let table = b"::sysinit:/sbin/openrc sysinit\n::wait:/sbin/openrc boot\n::wait:/sbin/openrc default\n";
        append_entry(
            &mut builder,
            "etc/inittab",
            EntryType::Regular,
            None,
            table,
            0o644,
        );
        let merged = merged(&directory, "native", &finish(builder)).await;
        let tree = merged.path().to_owned();
        let toolbox = toolbox(&directory, "toolbox", &static_program()).await;
        let rootfs = provision::inject_with_toolbox(merged, &toolbox)
            .await
            .unwrap();
        let process =
            service::process_config_from_image_config(br#"{"config":{"Cmd":["/app/server"]}}"#)
                .unwrap();
        install_oci_service(&rootfs, &process).unwrap();
        assert_eq!(read_guest(&tree, "/etc/inittab"), table);
        assert_eq!(
            std::fs::read_link(tree.join("sbin/init")).unwrap(),
            Path::new(if systemd {
                "/usr/lib/systemd/systemd"
            } else {
                "/bin/busybox"
            })
        );
        for name in ["reboot", "poweroff", "halt"] {
            assert!(std::fs::symlink_metadata(tree.join("usr/local/sbin").join(name)).is_err());
        }
        let (agent, link) = if systemd {
            (
                "/etc/systemd/system/firecrab-agent.service",
                "/etc/systemd/system/multi-user.target.wants/firecrab-agent.service",
            )
        } else {
            (
                "/etc/init.d/firecrab-agent",
                "/etc/runlevels/default/firecrab-agent",
            )
        };
        assert_eq!(
            std::fs::read_link(tree.join(link.trim_start_matches('/'))).unwrap(),
            Path::new(agent)
        );
        let (console, console_link) = if systemd {
            (
                "/etc/systemd/system/firecrab-console.service",
                "/etc/systemd/system/multi-user.target.wants/firecrab-console.service",
            )
        } else {
            (
                "/etc/init.d/firecrab-console",
                "/etc/runlevels/default/firecrab-console",
            )
        };
        assert_eq!(
            std::fs::read_link(tree.join(console_link.trim_start_matches('/'))).unwrap(),
            Path::new(console)
        );
        let boot = read_guest(&tree, "/etc/firecrab/rc.boot");
        assert!(String::from_utf8_lossy(&boot).contains("if [ \"false\" = true ]; then"));
        assert!(String::from_utf8_lossy(&boot).contains("FIRECRAB_NETWORK_READY"));
        assert!(String::from_utf8_lossy(&boot).contains("services.d/*"));
        let disk = directory.path().join("native.ext4");
        let output = std::process::Command::new("mkfs.ext4")
            .args(["-q", "-F", "-d"])
            .arg(&tree)
            .arg(&disk)
            .arg("32768")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for _ in 0..2 {
            crate::rootfs::specialize_guest(&disk, Uuid::nil(), &BTreeMap::new()).unwrap();
        }
        for (path, expected) in [
            ("/etc/inittab", table.to_vec()),
            ("/etc/firecrab/rc.boot", boot),
            (agent, read_guest(&tree, agent)),
            (console, read_guest(&tree, console)),
            (
                "/etc/firecrab/rc.serial",
                read_guest(&tree, "/etc/firecrab/rc.serial"),
            ),
        ] {
            let output = crate::rootfs::run_debugfs(&disk, &format!("cat {path}")).unwrap();
            assert_eq!(output.stdout, expected, "specialization changed {path}");
        }
        assert!(!crate::rootfs::guest_path_exists(
            &disk,
            crate::guest_agent::UNIT_PATH
        ));
        assert!(!crate::rootfs::guest_path_exists(
            &disk,
            crate::guest_agent::OPENRC_PATH
        ));
        assert!(!crate::rootfs::guest_path_exists(
            &disk,
            "/etc/init.d/firecrab-network-ready"
        ));
        assert!(!crate::rootfs::guest_path_exists(
            &disk,
            "/etc/systemd/system/firecrab-network-ready.service"
        ));
    }
}

#[tokio::test]
async fn config_directories_and_broken_init_links_do_not_select_native_init() {
    for target in ["/missing/systemd", "/usr/lib/systemd/systemd"] {
        let directory = tempdir().unwrap();
        let mut builder = Builder::new(Vec::new());
        for path in ["etc/systemd/system/", "etc/init.d/"] {
            append_entry(&mut builder, path, EntryType::Directory, None, &[], 0o755);
        }
        append_entry(
            &mut builder,
            "usr/lib/systemd/systemd",
            EntryType::Symlink,
            Some(target),
            &[],
            0o777,
        );
        append_entry(
            &mut builder,
            "sbin/openrc-run",
            EntryType::Regular,
            None,
            b"runner",
            0o755,
        );
        let merged = merged(&directory, "incomplete", &finish(builder)).await;
        let tree = merged.path().to_owned();
        let toolbox = toolbox(&directory, "toolbox", &static_program()).await;
        provision::inject_with_toolbox(merged, &toolbox)
            .await
            .unwrap();
        assert_eq!(read_guest(&tree, provision::INIT_SYSTEM_PATH), b"busybox\n");
        assert_eq!(
            std::fs::read_link(tree.join("sbin/init")).unwrap(),
            Path::new(provision::GUEST_TOOLBOX)
        );
        // BusyBox init serves the console from its inittab.
        assert!(!tree.join("etc/firecrab/rc.serial").exists());
    }
}

#[test]
fn runtime_preparation_recreates_image_directories_after_each_tmpfs_reset() {
    let tmpfiles = Path::new("/usr/bin/systemd-tmpfiles");
    if !cfg!(target_os = "linux") || !tmpfiles.is_file() {
        return;
    }
    let directory = tempdir().unwrap();
    let root = directory.path().join("guest");
    std::fs::create_dir_all(root.join("usr/lib/tmpfiles.d")).unwrap();
    std::fs::create_dir_all(root.join("run")).unwrap();
    let owner = std::fs::metadata(&root).unwrap();
    std::fs::write(
        root.join("usr/lib/tmpfiles.d/database.conf"),
        format!(
            "d /run/mysqld 0750 {} {} -\nd /var/lib/untouched 0755 {} {} -\n\
             f+! /run/nologin 0644 - - - booting\n",
            owner.uid(),
            owner.gid(),
            owner.uid(),
            owner.gid()
        ),
    )
    .unwrap();
    let bin = directory.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let wrapper = bin.join("systemd-tmpfiles");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec /usr/bin/systemd-tmpfiles --root {} \"$@\"\n",
            service::posix_quote(root.to_str().unwrap())
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..2 {
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(provision::PREPARE_RUNTIME)
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(root.join("run/mysqld").is_dir());
        assert_eq!(guest_mode(&root, "/run/mysqld"), 0o750);
        assert!(!root.join("var/lib/untouched").exists());
        assert!(!root.join("run/nologin").exists());
        assert!(!root.join("run/mysqld/stale.pid").exists());
        std::fs::write(root.join("run/mysqld/stale.pid"), b"old pid").unwrap();
        std::fs::remove_dir_all(root.join("run")).unwrap();
        std::fs::create_dir(root.join("run")).unwrap();
    }
}

#[test]
fn runtime_preparation_blocks_services_on_failure_and_allows_images_without_tmpfiles() {
    let directory = tempdir().unwrap();
    let wrapper = directory.path().join("systemd-tmpfiles");
    std::fs::write(&wrapper, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = format!("{}\nprintf app-started\n", provision::PREPARE_RUNTIME);
    let run = || {
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&script)
            .env("PATH", directory.path())
            .output()
            .unwrap()
    };
    let failed = run();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("FIRECRAB_RUNTIME_FAILED tmpfiles"));
    std::fs::remove_file(wrapper).unwrap();
    let no_tmpfiles = run();
    assert!(no_tmpfiles.status.success());
    assert_eq!(no_tmpfiles.stdout, b"app-started");
}
