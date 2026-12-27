use super::*;
use std::process::Command;

fn run(body: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let script = format!(
        "{}\n{}\nset -eu\nsync() {{ :; }}\nif ! command -v sha256sum >/dev/null; then sha256sum() {{ shasum -a 256 \"$@\"; }}; fi\n{}",
        INIT,
        SETUP.replace("@ledger@", LEDGER),
        body
    )
    .replace("/etc/apt/preferences.d/firecrab-screen", "$root/pin")
    .replace("/etc/apt/keyrings","$root/keys")
    .replace("/run/fc-screen","$root/runtime")
    .replace("/usr/local/lib/firecrab","$root/lib")
    .replace("/proc/[0-9]*/exe","$root/proc/*/exe")
    .replace("/proc/sys/kernel/random/boot_id", "$root/boot")
    .replace("/proc/stat", "$root/stat")
    .replace("/var/lib/dpkg/info", "$root/info")
    .replace("/etc/apk/world", "$root/world")
    .replace("/proc/net/unix", "$root/sockets")
    .replace("/proc/self/mountinfo", "$root/mounts")
    .replace("/proc/meminfo", "$root/memory")
    .replace("/etc/passwd", "$root/users")
    .replace("/var/lib/fc-screen", "$root/home")
    .replace("/etc/apt/sources.list.d", "$root/etc")
    .replace("/etc/apt/sources.list", "$root/list")
    .replace("/etc/ssl/certs/ca-certificates.crt", "$root/trust");
    let out = Command::new("sh")
        .args(["-c", &script])
        .current_dir(tmp.path())
        .env("root", tmp.path().canonicalize().unwrap())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{} {:?}",
        String::from_utf8_lossy(&out.stderr),
        out.status.code()
    );
}

#[test]
fn another_install_and_a_replacement_do_not_belong_to_the_screen() {
    run(r#"
family=apt
echo original > before
echo 'sway:arm64=1.2' > versions
plan_names > planned
echo sway | cmp - planned
snapshot() { printf '%s\n' extra original sway > "$1"; }
echo first > boot
save_plan
record_new
[ "$(cut -d' ' -f1 "$root/screen.owned")" = sway ]
family=pacman
echo original > before
printf 'sway 10\nother 12\n' > plan
printf 'Name : sway\nReplaces : None\nName : other\nReplaces : original<1.2\n' > sizes
plan_names > names
sort -u names > planned
printf 'other\nsway\n' | cmp - planned
echo 'gone original' | cmp - replacements
date() { echo 100; }
save_plan
printf 'boot first 100\nsway\n' | cmp - "$root/screen.pending"
"#);
}

#[test]
fn a_replacement_shows_the_new_package_and_the_old_one_that_goes() {
    let review = Review::read("items 850000000 10 42\nother\nsway\ngone original\n").unwrap();
    assert_eq!(review.plan.changes.packages[0].name, "other");
    assert_eq!(review.plan.changes.goes[0].name, "original");
    assert!(Review::read("items 850000000 10 42\ngone two names").is_err());
}

#[test]
fn snap_is_missing_even_when_the_package_is_installed() {
    run(r#"
family=ubuntu
inventory_names=firefox
manager() { echo '1:1snap1-0ubuntu0'; }
[ "$(missing firefox/mozilla)" = firefox/mozilla ]
echo key > mozilla.gpg
pin_firefox
grep -Fxq 'Pin: version /.*snap.*/' "$root/pin"
grep -q '^Pin-Priority: -1$' "$root/pin"
unpin_firefox
[ ! -f "$root/pin" ]
"#);
}

#[test]
fn an_automatic_probe_uses_no_job_or_working_files() {
    let line = probe("en");
    for write in [
        "mkdir ",
        "apt-get update",
        "sudo ",
        "dpkg-divert",
        "/working",
        "screen_job ",
    ] {
        assert!(!line.contains(write));
    }
    run(r#"
family=apk
printf 'MemAvailable: 3300000 kB\n' > memory
apk() { [ "$1" = info ] || exit 1; echo fontconfig; }
[ "$(screen_probe apk ko)" = packages ]
[ "$(ls -A)" = memory ]
"#);
}

#[test]
fn screen_jobs_can_repair_both_preview_and_live_pacman_locks_and_retry_zypper() {
    let job = job("screen-test", "pacman", "en", "scan", "none");
    let repair = job
        .split_once("until_time=$(( ")
        .unwrap()
        .1
        .split_once("\nwhile :; do")
        .unwrap()
        .0;
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["live", "pacman/preview"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
        std::fs::write(tmp.path().join(dir).join("db.lck"), "").unwrap();
    }
    let script = format!("until_time=$(( {repair}")
        .replace("/var/lib/pacman", "$root/live")
        .replace("/proc/1/comm", "/dev/null")
        .replace("/proc/[0-9]*/comm", "$root/absent")
        .replace("/proc/[0-9]*/fd/*", "$root/absent");
    assert!(
        Command::new("sh")
            .args(["-c", &script])
            .env("root", tmp.path())
            .status()
            .unwrap()
            .success()
    );
    for dir in ["live", "pacman/preview"] {
        assert!(!tmp.path().join(dir).join("db.lck").exists());
    }
    assert!(job.contains("system management is locked"));
}

#[test]
fn redoing_the_mozilla_preview_starts_with_clean_sources() {
    run(r#"
mkdir sources
echo old > sources/firecrab-browser.sources
echo ca > trust
echo old > mozilla.asc
manager() { [ ! -e sources ] && [ ! -e mozilla.asc ] && touch clean; return 1; }
mozilla && exit 1
test -f clean
"#);
}

#[test]
fn an_interrupted_account_creation_can_finish_only_for_a_non_login_user() {
    run(r#"
family=apt
id() { echo 42; }
stat() { test -f owned && echo 42:700; }
chown() { touch owned; }
echo "fc-screen:x:42:42::$root/home:/bin/false" > users
make_account
account_ready
echo "fc-screen:x:42:42::$root/home:/bin/sh" > users
if make_account; then exit 1; fi
"#);
}

#[test]
fn an_interruption_preserves_the_planned_names_and_requires_repair() {
    run(r#"
family=apt
echo 'MemAvailable: 3400000 kB' > memory
echo old > before
echo sway > planned
mkdir -p jobs/one
echo first > boot
save_plan
snapshot() { printf '%s\n' old other sway > "$1"; }
dpkg() { echo unfinished; }
cd jobs/one
screen_job apt en scan none
[ "$(cat outcome)" = repair ]
[ "$(cut -d' ' -f1 "$root/screen.owned")" = sway ]
"#);
}

#[test]
fn a_plan_that_changes_the_owner_of_init_is_refused() {
    run(r#"
family=dnf
rpm() { echo boot-package; }
echo boot-package > planned
if safe_init; then exit 1; fi
echo sway > planned
safe_init
"#);
}

#[test]
fn an_unowned_init_link_does_not_make_an_rpm_diagnostic_a_package_name() {
    run(r#"
family=dnf
rpm() { echo 'file /sbin/init is not owned by any package'; return 1; }
printf 'file\nsystemd\n' > planned
safe_init
rpm() { echo file; }
if safe_init; then exit 1; fi
"#);
}

#[test]
fn a_cached_dnf_transaction_still_reports_disk_space() {
    run(r#"
printf 'Total size: 7 M\nInstalled size: 2 M\n' > plan
[ "$(amounts plan)" = '0 2097152' ]
printf 'Total download size: 1 M\nTotal size: 7 M\nInstalled size: 2 M\n' > plan
[ "$(amounts plan)" = '1048576 2097152' ]
"#);
}

#[test]
fn only_the_ubuntu_snap_transition_can_lower_a_version() {
    run(r#"
family=ubuntu
opts=
firecrab_apt_session() { :; }
manager() {
    case "$1" in
        apt-get) cat sample;;
        apt-cache) printf 'Size: 1\nInstalled-Size: 2\n';;
        apt_run) echo "$*" > called;;
    esac
}
save_plan() { :; }
record_new() { :; }
dpkg() { [ "$3" = gt ] && [ "$2" = 1:1snap1 ]; }
printf 'The following packages will be DOWNGRADED:\n  firefox\n0 upgraded, 0 newly installed, 1 downgraded.\nInst firefox [1:1snap1] (146.0 Mozilla:mozilla [arm64])\n' > sample
simulate firefox/mozilla
install_group firefox/mozilla
grep -q -- '--allow-downgrades' called
install_group fonts
if grep -q -- '--allow-downgrades' called; then exit 1; fi
family=apt
if simulate firefox/mozilla; then exit 1; fi
family=ubuntu
sed 's/firefox/other/g' sample > changed && mv changed sample
if simulate other; then exit 1; fi
"#);
}

#[test]
fn removal_checks_the_owner_and_running_file_instead_of_the_current_build() {
    run(r#"
family=apt
approved=different
stat() { echo "$owner"; }
flock() { :; }
mkdir lib proc
echo previous > lib/old
ln -s old lib/fc-screen
owner=0
if screen_remove; then exit 1; fi
unlink lib/fc-screen
mv lib/old lib/fc-screen
owner=1
if screen_remove; then exit 2; fi
owner=0
mkdir proc/1
ln lib/fc-screen proc/1/exe
screen_remove
[ "$(cat outcome)" = 'in-use screen' ] && [ -f lib/fc-screen ]
printf 'fc-screen\000mcp\000' > proc/1/cmdline
screen_remove
[ "$(cat outcome)" = 'in-use agent' ]
unlink proc/1/exe
screen_remove
[ ! -e lib/fc-screen ]
"#);
}

#[test]
fn an_install_registers_only_firefox_and_removal_respects_edited_files() {
    run(r#"
echo pinned > mozilla.gpg
pin_firefox
pin_ready
grep -q 'Signed-By: .*firecrab-screen.gpg 35BAA0' "$root/etc/firecrab-browser.sources"
grep -q 'Package: \*' "$pin"
grep -q 'Pin: origin packages.mozilla.org' "$pin"
cmp mozilla.gpg "$root/keys/firecrab-screen.gpg"
unpin_firefox
[ ! -e "$pin" ] && [ ! -e "$root/etc/firecrab-browser.sources" ] && [ ! -e "$root/keys/firecrab-screen.gpg" ]
pin_firefox
echo custom >> "$root/etc/firecrab-browser.sources"
echo custom >> "$root/keys/firecrab-screen.gpg"
echo custom >> "$pin"
unpin_firefox
for file in "$root/etc/firecrab-browser.sources" "$root/keys/firecrab-screen.gpg" "$pin"; do
    grep -q custom "$file"
done
"#);
}

#[test]
fn removal_keeps_a_shared_dependency_and_its_receipt_for_every_family() {
    for family in ["apt", "ubuntu", "dnf", "dnf5", "zypper", "apk", "pacman"] {
        run(&format!(
            "family={family}\n{}",
            r#"
echo '{"installed":{"libshared":1,"sway":1},"prepared":[],"partial":false}' > apps.json
printf 'libshared 1\nsway 1\n' > screen.owned
echo sway > world
snapshot() { printf 'libshared\noutside\nsway\n' > "$1"; }
manager() {
    case "$*" in
        *libshared*)
            case "$1" in
                apt-get) printf 'Remv outside\nRemv libshared\nRemv sway\n';;
                apk) echo '(1/2) Purging sway';;
                *) echo 'failed dependencies: required by outside' >&2; return 1;;
            esac;;
        'apt-get -s '*) echo 'Remv sway';;
        'apk -s '*) echo '(1/1) Purging sway';;
        'pacman '*--print*) echo sway;;
        'rpm -e --test '*) :;;
        *sway*) touch applied;;
        *) return 1;;
    esac
}
screen_remove
[ -f applied ]
[ "$(cat outcome)" = 'removed 1' ]
[ "$(cat screen.owned)" = 'libshared 1' ]
grep -q libshared apps.json
if grep -q sway apps.json; then exit 1; fi
"#
        ));
    }
}

#[test]
fn a_fresh_ubuntu_plan_has_no_installed_versions_to_compare() {
    let plan = include_str!("../../../../tests/data/apt-plan-fresh-ubuntu-26.04-arm64.txt");
    run(&format!(
        r#"
family=ubuntu
opts=
cat > sample <<'PLAN'
{plan}PLAN
firecrab_apt_session() {{ :; }}
dpkg() {{ return 2; }}
manager() {{
    case "$1" in
        apt-get) cat sample;;
        apt-cache)
            shift 2
            for p do printf 'Size: 100\nInstalled-Size: 2\n'; done;;
    esac
}}
simulate sway firefox/mozilla > cost
[ ! -s changes ]
[ "$(cat cost)" = '3200 65536' ]
grep -Fxq 'seatd=0.9.2-2' versions
grep -Fxq 'libasound2-data=1.2.15.3-1ubuntu1.3' versions
[ "$(plan_names | wc -l)" -eq 32 ]
"#
    ));
}

#[test]
fn removal_clears_only_the_screen_accounts_private_cache_and_configuration() {
    run(r#"
family=apt
uid=$(id -u)
account_ready() { test -d home && test ! -L home; }
stat() {
    case "$3" in
        */.config) if [ -f wrong ]; then echo 999999:1; return; fi;;
    esac
    if [ "$2" = %d ]; then echo 1; else echo "$uid:1"; fi
}
mkdir -p home/.cache/sub home/.config home/Downloads elsewhere
touch home/.cache/sub/file home/.config/settings home/Downloads/file elsewhere/data
echo "1 0 8:1 / $root/home/.cache/sub rw - ext4 /dev/data rw" > mounts
touch wrong
screen_remove
test -f home/.cache/sub/file && test -f home/.config/settings
unlink wrong
echo "1 0 8:1 / / rw - ext4 /dev/data rw" > mounts
screen_remove
test ! -e home/.config
test ! -e home/.cache
ln -s ../elsewhere home/.config
mkdir home/.cache
ln -s ../../elsewhere home/.cache/link
screen_remove
test -L home/.config && test -f elsewhere/data && test -f home/Downloads/file
"#);
}

#[test]
fn apt_compares_only_the_installed_version_even_with_architectures_and_loops() {
    run(r#"
family=apt
cat > plan <<'PLAN'
1 upgraded, 1 newly installed, 0 to remove and 21 not upgraded.
Inst seatd:arm64 (0.9.2-2 Ubuntu:26.04/resolute [arm64]) []
Inst libpcre2-8-0:arm64 [10.46-1build1] (10.46-1ubuntu0.1 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [arm64]) []
PLAN
dpkg() {
    [ "$*" = '--compare-versions 10.46-1build1 gt 10.46-1ubuntu0.1' ] || return 2
    return 1
}
apt_changes
[ "$(cat changes)" = 'libpcre2-8-0:arm64 10.46-1build1 10.46-1ubuntu0.1' ]
"#);
}

#[test]
fn an_existing_mozilla_source_uses_only_a_firefox_pin() {
    run(r#"
family=ubuntu
mkdir etc
echo ca > trust
manager() { [ "$1" = apt-get ] && [ ! -e sources/firecrab-browser.sources ]; }
for entry in list etc/mozilla.list etc/mozilla.sources; do
    case "$entry" in
        *.sources) printf 'Types: deb\nURIs:\n https://packages.mozilla.org/apt\nSuites: mozilla\n' > "$entry";;
        *) echo 'deb [signed-by=/usr/share/keyrings/owner.gpg] https://packages.mozilla.org/apt mozilla main' > "$entry";;
    esac
    mozilla
    test ! -e sources/firecrab-browser.sources
    pin_firefox
    pin_ready
    grep -Fxq 'Package: firefox' pin
    if grep -Fxq 'Package: *' pin; then exit 1; fi
    test ! -e keys/firecrab-screen.gpg
    test ! -e etc/firecrab-browser.sources
    unpin_firefox
    test ! -e pin
    test -s "$entry"
    unlink "$entry"
done
echo '# deb https://packages.mozilla.org/apt mozilla main' > list
echo 'deb https://packages.mozilla.org.example/apt mozilla main' > etc/not.list
printf 'Types: deb\nURIs: https://packages.mozilla.org/apt\nEnabled: no\n' > etc/off.sources
if mozilla_owner; then exit 1; fi
"#);
}

#[test]
fn the_preview_detects_edits_before_consent_and_can_repair_a_disabled_source() {
    run(r#"
family=ubuntu
echo test > mozilla.gpg
pin_firefox
echo 'Enabled: no' >> "$source_file"
if pin_ready; then exit 1; fi
source_directory
test ! -L sources/firecrab-browser.sources
test -z "$(changed_file)"
grep -q 'Enabled: no' "$source_file"
pin_firefox
pin_ready
for entry in "$source_file" "$key_file" "$pin"; do
    cp "$entry" original
    echo changed >> "$entry"
    test "$(changed_file)" = "$entry"
    mv original "$entry"
done
"#);
}

#[test]
fn a_partial_install_keeps_the_mozilla_source_only_for_installed_firefox() {
    run(r#"
dpkg() { :; }
snapshot() { echo sway > "$1"; }
screen_status() { programs=firefox/mozilla; fonts=; tight=0; echo packages; }
refresh_lists() { echo test > mozilla.gpg; }
simulate() { echo '100 200'; }
plan_names() { echo firefox; }
df() { echo 'disk 1 0 9088000 0 /'; }
manager() { test "$1" = dpkg-query; echo 'installed 1:1snap1-0ubuntu7'; }
install_group() { return 1; }
screen_job ubuntu en scan none
approval=$(awk '{print $5}' outcome)
if screen_job ubuntu en install "$approval"; then exit 1; fi
test ! -f "$pin"
test ! -f "$source_file"
test ! -f "$key_file"
# Replacing the snap changes an existing package, so it has no new receipt.
manager() { test "$1" = dpkg-query; echo 'installed 162.0.2~build1'; }
if screen_job ubuntu en install "$approval"; then exit 1; fi
pin_ready
unpin_firefox
manager() { test "$1" = dpkg-query; return 1; }
install_group() { echo 'firefox 1' > "$root/screen.owned"; touch stop; }
if screen_job ubuntu en install "$approval"; then exit 1; fi
pin_ready
"#);
}

#[test]
fn removal_retires_an_older_helper_and_respects_a_live_socket() {
    run(r#"
family=apt
stat() { echo 0; }
flock() { :; }
mkdir lib runtime
cat > lib/fc-screen <<'PROGRAM'
#!/bin/sh
if [ "$1" = check ]; then cat status; exit 0; fi
[ "$1" = retire ] || exit 2
touch retired
exit 1
PROGRAM
chmod 755 lib/fc-screen
touch runtime/sock
echo '{"server":{"holder":"person"}}' > status
echo "Num RefCount Protocol Flags Type St Inode Path" > sockets
echo "0: 2 0 00010000 0001 01 20 $root/runtime/sock" >> sockets
screen_remove
test -e retired
test -e lib/fc-screen
test "$(cat outcome)" = "in-use screen"
echo '{"server":{"holder":"agent"}}' > status
screen_remove
test "$(cat outcome)" = "in-use agent"
echo 'Num RefCount Protocol Flags Type St Inode Path' > sockets
screen_remove
test ! -e lib/fc-screen
"#);
}

#[test]
fn a_reboot_does_not_claim_a_package_installed_after_the_restart() {
    run(r#"
mkdir jobs info
touch info/earlier.list info/later.list
cd jobs
snapshot() { printf 'earlier\nlater\nunknown\n' > "$1"; }
date() { echo 100; }
stat() {
    case "$3" in
        */earlier.list) echo 150;;
        */later.list) echo 201;;
        *) return 1;;
    esac
}
rpm() { case "$4" in earlier) echo 150;; later) echo 201;; *) return 1;; esac; }
for family in apt dnf apk pacman; do
    : > before
    printf 'earlier\nlater\nunknown\n' > planned
    echo first > "$root/boot"
    save_plan
    echo second > "$root/boot"
    echo 'btime 200' > "$root/stat"
    : > "$root/screen.owned"
    record_new
    case "$family" in
        apt|dnf) test "$(cat "$root/screen.owned")" = 'earlier 100';;
        *) test ! -s "$root/screen.owned";;
    esac
done
"#);
}

#[test]
fn apk_uses_world_roots_and_keeps_shared_or_unowned_orphans() {
    run(r#"
family=apk
printf 'sway=1.0\nfirefox\n' > world
printf 'firefox\nlibshared\nsway\nwlroots\n' > targets
manager() {
    case "$*" in
        *firefox*) printf '(1/2) Purging firefox (1-r0)\n(2/2) Purging outside (1-r0)\n';;
        *sway*) printf '(1/2) Purging sway (1-r0)\n(2/2) Purging wlroots (1-r0)\n';;
    esac
}
removable
printf 'sway\nwlroots\n' | cmp - targets
printf 'firefox\nlibshared\n' | cmp - remaining
manager() { test "$*" = 'apk del sway'; }
remove_group $(cat targets)
"#);
}
