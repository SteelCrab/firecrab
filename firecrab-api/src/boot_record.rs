//! Records at every start whether the shutdown before it was clean, as one
//! line per start in the guest's [`BOOTS_PATH`].
//!
//! After an unclean stop, files the guest wrote last can be empty. A reader of
//! the list must not copy such files over good ones, so a wrong `clean` is the
//! worst result here. A wrong `unclean` or a missing list is only slow.
//!
//! e2fsck erases the traces of an unclean shutdown from the disk, but the files
//! stay as they are until a guest runs again. Until then a marker file on the
//! host, `<generation>.unrecorded`, says that the shutdown was unclean. It
//! holds the time of the disk's last mount, and only a later mount ends it.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use firecrab_api_types::VmShutdownVerdict;
use uuid::Uuid;

use crate::rootfs::{
    GuestMode, OldFile, RootfsError, ensure_guest_dir, read_guest_file,
    recover_before_specialization, remove_from_image, write_into_image,
};

/// One line per start, oldest first: `<boot UUID> <clean|unclean>`.
pub(crate) const BOOTS_PATH: &str = "/var/lib/firecrab/boots";
/// Lines kept in the list.
const BOOTS_KEEP: usize = 200;

/// Where the disk comes from.
pub(crate) enum DiskHistory {
    /// Just copied from the template, so no guest of this VM has used it.
    Fresh,
    /// Kept from earlier starts.
    Existing {
        /// Boot UUID of the VM's latest run, if it had one.
        last_run: Option<Uuid>,
    },
}

/// Adds `boot_id` to the list in `rootfs` and returns what it recorded about
/// the previous shutdown. Must run before anything else touches the disk.
///
/// A list that cannot be written, for example on a full disk, is removed and
/// does not stop the start.
pub(crate) fn record_boot(
    rootfs: &Path,
    boot_id: Uuid,
    history: DiskHistory,
) -> Result<VmShutdownVerdict, RootfsError> {
    let marker = rootfs.with_extension("unrecorded");
    let (clean, earlier) = match history {
        DiskHistory::Fresh => {
            recover_before_specialization(rootfs)?;
            (true, String::new())
        }
        DiskHistory::Existing { last_run } => recover_existing(rootfs, &marker, last_run)?,
    };

    let word = if clean { "clean" } else { "unclean" };
    let earlier: Vec<_> = earlier.lines().collect();
    let kept = &earlier[earlier.len().saturating_sub(BOOTS_KEEP - 1)..];
    let mut list = String::new();
    for line in kept {
        list.push_str(line);
        list.push('\n');
    }
    list.push_str(&format!("{boot_id} {word}\n"));

    let written = write_list(rootfs, &list);
    if let Err(error) = &written {
        tracing::warn!(
            path = %rootfs.display(),
            %error,
            "failed to record the previous shutdown, removing the list of boots"
        );
        // A failed write puts the old list back, and that one lacks this start.
        remove_from_image(rootfs, BOOTS_PATH);
    }
    File::open(rootfs)
        .and_then(|disk| disk.sync_all())
        .map_err(|source| evidence_error(rootfs, source))?;

    // Not before the disk is synced: until then the empty marker stands for
    // an unclean shutdown.
    if clean {
        remove_marker(&marker);
    } else {
        date_marker(&marker, rootfs);
    }
    Ok(match (clean, written) {
        (false, _) => VmShutdownVerdict::Unclean,
        (true, Ok(())) => VmShutdownVerdict::Clean,
        (true, Err(_)) => VmShutdownVerdict::Unknown,
    })
}

/// Makes the next start record `unclean` unless this one gets to its own record.
/// For a new disk that takes the place of a lost one: the copy would look like
/// a used disk that was closed properly. The directory of `rootfs` must exist.
pub(crate) fn expect_record(rootfs: &Path) -> Result<(), RootfsError> {
    let marker = rootfs.with_extension("unrecorded");
    write_marker(&marker, "").map_err(|source| evidence_error(&marker, source))
}

/// Repairs a used disk and returns whether its last shutdown was clean, with
/// the list found on it. Leaves an empty `marker`, so that a start that ends
/// early counts as unclean.
fn recover_existing(
    rootfs: &Path,
    marker: &Path,
    last_run: Option<Uuid>,
) -> Result<(bool, String), RootfsError> {
    let superblock = read_superblock(rootfs)?;
    let marked = marker_applies(marker, superblock.mounted_at);
    write_marker(marker, "").map_err(|source| evidence_error(marker, source))?;
    let repaired = recover_before_specialization(rootfs)?;
    let unharmed = !marked && superblock.closed && !repaired;

    let list = match read_guest_file(rootfs, BOOTS_PATH) {
        Ok(OldFile::Missing) => return Ok((unharmed, String::new())),
        Ok(OldFile::Saved(file)) => String::from_utf8(file.content).ok(),
        _ => None,
    };
    // Damaged, or changed inside the guest.
    let Some(list) = list else {
        return Ok((false, String::new()));
    };
    // A run the list does not know was started by an API that keeps no list.
    let known = last_run.is_none_or(|run| knows(&list, run));
    Ok((unharmed && known, list))
}

fn knows(list: &str, run: Uuid) -> bool {
    let run = run.to_string();
    list.lines()
        .any(|line| line.split_whitespace().next() == Some(run.as_str()))
}

struct Superblock {
    /// No journal to replay, marked as unmounted, and no error seen by the
    /// kernel. `false` for something that is not ext4; e2fsck decides what
    /// happens to it.
    closed: bool,
    /// When a kernel last mounted the filesystem for writing, in seconds since
    /// the Unix epoch. e2fsck resets the mount count, but never moves this
    /// forward.
    mounted_at: u64,
}

fn read_superblock(rootfs: &Path) -> Result<Superblock, RootfsError> {
    const OFFSET: u64 = 1024;
    const MAGIC: u16 = 0xEF53;
    const STATE_VALID: u16 = 0x1;
    const STATE_ERROR: u16 = 0x2;
    const INCOMPAT_NEEDS_RECOVERY: u8 = 0x4;

    let mut raw = [0; 0x276];
    File::open(rootfs)
        .and_then(|mut disk| {
            disk.seek(SeekFrom::Start(OFFSET))?;
            disk.read_exact(&mut raw)
        })
        .map_err(|source| RootfsError::Inspect {
            path: rootfs.to_owned(),
            source,
        })?;
    let magic = u16::from_le_bytes([raw[0x38], raw[0x39]]);
    let state = u16::from_le_bytes([raw[0x3A], raw[0x3B]]);
    // The flag is in the lowest byte of the little-endian `s_feature_incompat`.
    let needs_recovery = raw[0x60] & INCOMPAT_NEEDS_RECOVERY != 0;
    // `s_mtime`, and its fifth byte `s_mtime_hi`.
    let mounted_at = [
        raw[0x2C], raw[0x2D], raw[0x2E], raw[0x2F], raw[0x275], 0, 0, 0,
    ];
    Ok(Superblock {
        closed: magic == MAGIC
            && state & STATE_VALID != 0
            && state & STATE_ERROR == 0
            && !needs_recovery,
        mounted_at: u64::from_le_bytes(mounted_at),
    })
}

/// Fixed width and a line end, so that a cut-off number is not taken for
/// another mount time.
fn marker_content(mounted_at: u64) -> String {
    format!("{mounted_at:010x}\n")
}

/// Whether the marker still says that the shutdown was unclean. Only a whole
/// marker and a later mount time prove that a guest has run since. An earlier
/// time proves nothing: a forced e2fsck, as for a disk that grows, sets a time
/// ahead of its clock back to the present.
fn marker_applies(marker: &Path, mounted_at: u64) -> bool {
    let content = match fs::read_to_string(marker) {
        Ok(content) => content,
        Err(error) => return error.kind() != io::ErrorKind::NotFound,
    };
    u64::from_str_radix(content.trim_end(), 16)
        .ok()
        .filter(|&marked| marker_content(marked) == content)
        .is_none_or(|marked| mounted_at <= marked)
}

/// Writes the marker and makes sure that it survives a power loss.
fn write_marker(marker: &Path, content: &str) -> io::Result<()> {
    let mut file = File::create(marker)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    match marker.parent() {
        Some(directory) => File::open(directory)?.sync_all(),
        None => Ok(()),
    }
}

/// Limits the marker to the time until a guest mounts the disk. Without a
/// date it also covers the next run, which is only slow.
fn date_marker(marker: &Path, rootfs: &Path) {
    let mounted_at = match read_superblock(rootfs) {
        Ok(superblock) => superblock.mounted_at,
        Err(error) => {
            tracing::warn!(path = %marker.display(), %error, "failed to date the boot marker");
            return;
        }
    };
    if let Err(error) = write_marker(marker, &marker_content(mounted_at)) {
        tracing::warn!(path = %marker.display(), %error, "failed to date the boot marker");
    }
}

/// A marker that stays only makes the next start record `unclean`.
fn remove_marker(marker: &Path) {
    if let Err(error) = fs::remove_file(marker)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(path = %marker.display(), %error, "failed to remove the boot marker");
    }
}

fn write_list(rootfs: &Path, list: &str) -> Result<(), RootfsError> {
    for directory in ["/var", "/var/lib", "/var/lib/firecrab"] {
        ensure_guest_dir(rootfs, directory)?;
    }
    write_into_image(rootfs, BOOTS_PATH, list.as_bytes(), GuestMode::Public)
}

fn evidence_error(path: &Path, source: io::Error) -> RootfsError {
    RootfsError::Evidence {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::rootfs::test_support::{
        debugfs_cat, fill_the_whole_disk, make_ext4, real_rootfs_with_guest_dirs, stat,
    };
    use crate::rootfs::{guest_path_exists, run_debugfs};

    fn existing(last_run: Option<Uuid>) -> DiskHistory {
        DiskHistory::Existing { last_run }
    }

    fn disk() -> (TempDir, PathBuf) {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        (directory, rootfs)
    }

    fn debugfs(rootfs: &Path, command: &str) {
        run_debugfs(rootfs, command).unwrap();
    }

    /// The marks a guest leaves behind when it was cut off.
    fn cut_off(rootfs: &Path) {
        debugfs(rootfs, "feature needs_recovery");
    }

    /// What a guest changes by mounting the disk and shutting down orderly.
    fn run_guest(rootfs: &Path, mounted_at: u64) {
        debugfs(rootfs, &format!("set_super_value mtime @{mounted_at}"));
    }

    fn marker(rootfs: &Path) -> PathBuf {
        rootfs.with_extension("unrecorded")
    }

    #[test]
    fn a_fresh_disk_starts_a_new_clean_list() {
        let (_directory, rootfs) = disk();
        write_list(&rootfs, &format!("{} unclean\n", Uuid::new_v4())).unwrap();
        fs::write(marker(&rootfs), b"").unwrap();
        let id = Uuid::new_v4();

        assert_eq!(
            record_boot(&rootfs, id, DiskHistory::Fresh).unwrap(),
            VmShutdownVerdict::Clean
        );

        assert_eq!(debugfs_cat(&rootfs, BOOTS_PATH), format!("{id} clean\n"));
        assert!(stat(&rootfs, BOOTS_PATH).contains("Mode:  0644"));
        assert!(!marker(&rootfs).exists());
    }

    #[test]
    fn a_pending_journal_means_unclean_even_when_fsck_reports_success() {
        let (_directory, rootfs) = disk();
        cut_off(&rootfs);
        let copy = rootfs.with_extension("copy");
        fs::copy(&rootfs, &copy).unwrap();
        assert!(!recover_before_specialization(&copy).unwrap());
        let id = Uuid::new_v4();

        assert_eq!(
            record_boot(&rootfs, id, existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );

        assert_eq!(debugfs_cat(&rootfs, BOOTS_PATH), format!("{id} unclean\n"));
        assert!(marker(&rootfs).exists());
    }

    #[test]
    fn a_disk_that_fsck_repaired_is_unclean() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        make_ext4(&rootfs, "32M");
        for value in ["max_mnt_count 1", "mnt_count 5", "free_inodes_count 7"] {
            debugfs(&rootfs, &format!("set_super_value {value}"));
        }
        assert!(read_superblock(&rootfs).unwrap().closed);

        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );
    }

    #[test]
    fn evidence_survives_a_start_that_failed_before_the_record() {
        let (_directory, rootfs) = disk();
        for path in ["/one", "/two"] {
            write_into_image(&rootfs, path, &[1; 3000], GuestMode::Public).unwrap();
        }
        let block = run_debugfs(&rootfs, "bmap /one 0").unwrap();
        let block = String::from_utf8(block.stdout).unwrap();
        debugfs(&rootfs, "set_inode_field /two flags 0");
        debugfs(
            &rootfs,
            &format!("set_inode_field /two block[0] {}", block.trim()),
        );
        debugfs(&rootfs, "set_super_value state 2");
        let id = Uuid::new_v4();

        assert!(matches!(
            record_boot(&rootfs, id, existing(None)),
            Err(RootfsError::RecoveryFailed { .. })
        ));
        assert!(marker(&rootfs).exists());

        // The owner repairs the disk by hand, which clears every mark on it.
        let repaired = Command::new("e2fsck")
            .args(["-f", "-y"])
            .arg(&rootfs)
            .output()
            .unwrap();
        assert_eq!(repaired.status.code(), Some(1));
        assert!(read_superblock(&rootfs).unwrap().closed);

        assert_eq!(
            record_boot(&rootfs, id, existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );
        assert!(marker(&rootfs).exists());
    }

    #[test]
    fn an_unclean_stop_stays_unclean_until_a_guest_runs_again() {
        let (_directory, rootfs) = disk();
        let ran = Uuid::new_v4();
        write_list(&rootfs, &format!("{ran} clean\n")).unwrap();
        run_guest(&rootfs, 1_700_000_000);
        cut_off(&rootfs);
        let [failed, retry, relaunch] = [(); 3].map(|()| Uuid::new_v4());

        // `failed` ended before its launch, `retry` during it. Only a launch
        // makes a start the VM's last run.
        for (id, last_run) in [(failed, ran), (retry, ran), (relaunch, retry)] {
            assert_eq!(
                record_boot(&rootfs, id, existing(Some(last_run))).unwrap(),
                VmShutdownVerdict::Unclean
            );
        }

        assert_eq!(
            debugfs_cat(&rootfs, BOOTS_PATH),
            format!("{ran} clean\n{failed} unclean\n{retry} unclean\n{relaunch} unclean\n")
        );
    }

    #[test]
    fn a_guest_that_ran_since_is_judged_by_its_own_shutdown() {
        for (orderly, want) in [
            (true, VmShutdownVerdict::Clean),
            (false, VmShutdownVerdict::Unclean),
        ] {
            let (_directory, rootfs) = disk();
            run_guest(&rootfs, 1_700_000_000);
            cut_off(&rootfs);
            let id = Uuid::new_v4();
            record_boot(&rootfs, id, existing(None)).unwrap();

            run_guest(&rootfs, 1_700_000_100);
            if !orderly {
                cut_off(&rootfs);
            }

            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(Some(id))).unwrap(),
                want
            );
            assert_eq!(marker(&rootfs).exists(), !orderly);
        }
    }

    #[test]
    fn an_empty_or_damaged_marker_means_unclean() {
        let whole = marker_content(1_600_000_000);
        for content in ["", "\0\0\0", "later\n", &whole[..4], whole.trim_end()] {
            let (_directory, rootfs) = disk();
            run_guest(&rootfs, 1_700_000_000);
            fs::write(marker(&rootfs), content).unwrap();
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unclean,
                "{content:?}"
            );
        }
    }

    /// The marker relies on this: only a guest's mount changes the time.
    #[test]
    fn host_tools_do_not_change_the_mount_time() {
        let (_directory, rootfs) = disk();
        run_guest(&rootfs, 1_700_000_000);
        cut_off(&rootfs);
        let check = |step: &str| {
            let superblock = read_superblock(&rootfs).unwrap();
            assert_eq!(superblock.mounted_at, 1_700_000_000, "{step}");
        };
        let run = |tool: &str, args: &[&str]| {
            let output = Command::new(tool).args(args).arg(&rootfs).output().unwrap();
            assert!(output.status.code().is_some_and(|code| code <= 1), "{tool}");
        };
        check("a new journal");
        run("e2fsck", &["-p"]);
        check("e2fsck -p");
        run("e2fsck", &["-f", "-y"]);
        check("e2fsck -f -y");
        fs::File::options()
            .write(true)
            .open(&rootfs)
            .unwrap()
            .set_len(16 << 20)
            .unwrap();
        run("resize2fs", &[]);
        check("resize2fs");
        write_list(&rootfs, "x\n").unwrap();
        check("debugfs");
    }

    /// `clock` is the time e2fsck takes for the present.
    fn force_check(rootfs: &Path, clock: Option<u64>) {
        let mut command = Command::new("e2fsck");
        if let Some(clock) = clock {
            command.env("E2FSCK_TIME", clock.to_string());
        }
        let output = command.args(["-f", "-y"]).arg(rootfs).output().unwrap();
        assert!(output.status.code().is_some_and(|code| code <= 1));
    }

    /// A forced e2fsck, as for a disk that grows, sets a mount time ahead of
    /// its clock back to the present. That must not look like a guest's mount.
    #[test]
    fn a_mount_time_that_e2fsck_moved_back_does_not_end_the_marker() {
        let (_directory, rootfs) = disk();
        run_guest(&rootfs, 1_700_000_000);
        cut_off(&rootfs);
        record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap();

        force_check(&rootfs, Some(1_600_000_000));
        assert_eq!(read_superblock(&rootfs).unwrap().mounted_at, 1_600_000_000);

        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );
    }

    #[test]
    fn a_guest_clock_ahead_of_the_host_delays_nothing() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let future = now.as_secs() + 86_400;
        for checked in [true, false] {
            let (_directory, rootfs) = disk();
            run_guest(&rootfs, future);
            cut_off(&rootfs);
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unclean
            );

            if checked {
                force_check(&rootfs, None);
            }
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unclean
            );

            run_guest(&rootfs, future + 100);
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Clean,
                "checked: {checked}"
            );
            assert!(!marker(&rootfs).exists());
        }
    }

    #[test]
    fn a_run_the_list_does_not_know_means_unclean() {
        let (_directory, rootfs) = disk();
        let first = Uuid::new_v4();
        write_list(&rootfs, &format!("{first} clean\n")).unwrap();

        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(Some(Uuid::new_v4()))).unwrap(),
            VmShutdownVerdict::Unclean
        );
        run_guest(&rootfs, 1_700_000_000);
        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(Some(first))).unwrap(),
            VmShutdownVerdict::Clean
        );
    }

    #[test]
    fn an_unmounted_flag_missing_or_an_error_flag_means_unclean() {
        for state in [0, 3] {
            let (_directory, rootfs) = disk();
            debugfs(&rootfs, &format!("set_super_value state {state}"));
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unclean,
                "state {state}"
            );
        }
    }

    #[test]
    fn an_orderly_disk_appends_clean_and_keeps_order() {
        let (_directory, rootfs) = disk();
        let ids = [(); 3].map(|()| Uuid::new_v4());
        let mut last_run = None;
        for id in ids {
            assert_eq!(
                record_boot(&rootfs, id, existing(last_run)).unwrap(),
                VmShutdownVerdict::Clean
            );
            last_run = Some(id);
        }
        assert_eq!(
            debugfs_cat(&rootfs, BOOTS_PATH),
            ids.map(|id| format!("{id} clean\n")).concat()
        );
    }

    #[test]
    fn the_list_keeps_the_newest_200_lines() {
        let (_directory, rootfs) = disk();
        let ids: Vec<_> = (0..205).map(|_| Uuid::new_v4()).collect();
        for id in &ids {
            record_boot(&rootfs, *id, existing(None)).unwrap();
        }
        let list = debugfs_cat(&rootfs, BOOTS_PATH);
        assert_eq!(list.lines().count(), 200);
        assert_eq!(
            list.lines().last().unwrap(),
            format!("{} clean", ids.last().unwrap())
        );
        assert_eq!(list.lines().next().unwrap(), format!("{} clean", ids[5]));
    }

    #[test]
    fn a_full_disk_still_starts_and_loses_only_the_list() {
        // The directory does not fit in one case, only the file in the other.
        for with_directory in [false, true] {
            let (_directory, rootfs) = disk();
            if with_directory {
                ensure_guest_dir(&rootfs, "/var/lib/firecrab").unwrap();
            }
            fill_the_whole_disk(&rootfs);

            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unknown
            );
            assert!(!guest_path_exists(&rootfs, BOOTS_PATH));

            // The second start follows one that failed before a guest ran.
            cut_off(&rootfs);
            for _ in 0..2 {
                assert_eq!(
                    record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                    VmShutdownVerdict::Unclean
                );
                assert!(!guest_path_exists(&rootfs, BOOTS_PATH));
            }

            run_guest(&rootfs, 1_700_000_000);
            assert_eq!(
                record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
                VmShutdownVerdict::Unknown
            );
        }
    }

    /// One more line needs a second block, and the disk has none.
    #[test]
    fn a_list_that_no_longer_fits_is_removed_instead_of_left_outdated() {
        let (_directory, rootfs) = disk();
        let last_run = Uuid::new_v4();
        let old = format!("{last_run} clean\n").repeat(23);
        assert!(old.len() <= 1024 && old.len() + 43 > 1024);
        write_list(&rootfs, &old).unwrap();
        fill_the_whole_disk(&rootfs);

        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(Some(last_run))).unwrap(),
            VmShutdownVerdict::Unknown
        );

        assert!(!guest_path_exists(&rootfs, BOOTS_PATH));
        assert!(!marker(&rootfs).exists());
    }

    #[test]
    fn a_list_that_cannot_be_replaced_is_unclean_and_does_not_stop_the_start() {
        let (_directory, rootfs) = disk();
        for dir in ["/var/lib/firecrab", BOOTS_PATH] {
            ensure_guest_dir(&rootfs, dir).unwrap();
        }

        assert_eq!(
            record_boot(&rootfs, Uuid::new_v4(), existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );
        assert!(marker(&rootfs).exists());
    }

    #[test]
    fn an_unreadable_list_is_unclean_and_starts_again() {
        let (_directory, rootfs) = disk();
        write_list(&rootfs, &format!("{} clean\n", Uuid::new_v4())).unwrap();
        debugfs(
            &rootfs,
            &format!("set_inode_field {BOOTS_PATH} block[0] 0x1234"),
        );
        let id = Uuid::new_v4();

        assert_eq!(
            record_boot(&rootfs, id, existing(None)).unwrap(),
            VmShutdownVerdict::Unclean
        );

        assert_eq!(debugfs_cat(&rootfs, BOOTS_PATH), format!("{id} unclean\n"));
    }

    #[test]
    fn a_damaged_filesystem_is_an_error() {
        let directory = tempdir().unwrap();
        let not_ext4 = directory.path().join("rootfs.ext4");
        fs::write(&not_ext4, vec![0; 1 << 20]).unwrap();
        assert!(record_boot(&not_ext4, Uuid::new_v4(), existing(None)).is_err());
    }
}
