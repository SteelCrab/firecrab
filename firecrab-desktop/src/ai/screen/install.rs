use super::{Shared, bad, setup};
use crate::ai::Host;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

pub const PROGRAM: &str = "/usr/local/lib/firecrab/fc-screen";

pub(super) struct Process(pub Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(fc_screen)]
fn image(arch: &str) -> Option<&'static [u8]> {
    match arch {
        "aarch64" => Some(include_bytes!(env!("FC_SCREEN_AARCH64"))),
        "x86_64" => Some(include_bytes!(env!("FC_SCREEN_X86_64"))),
        _ => None,
    }
}

#[cfg(not(fc_screen))]
fn image(_: &str) -> Option<&'static [u8]> {
    None
}

pub(super) fn run(
    host: &dyn Host,
    shared: &Shared,
    vm: &str,
    line: &str,
    input: &'static [u8],
) -> io::Result<String> {
    shared.check()?;
    let mut child = Process(host.open(vm, line)?);
    let mut stdin = child.0.stdin.take().ok_or_else(bad)?;
    let stdout = child.0.stdout.take().ok_or_else(bad)?;
    if let Some(mut err) = child.0.stderr.take() {
        thread::spawn(move || io::copy(&mut err, &mut io::sink()));
    }
    let send = thread::spawn(move || stdin.write_all(input));
    let receive = thread::spawn(move || {
        let mut data = String::new();
        stdout.take(8193).read_to_string(&mut data)?;
        if data.len() > 8192 {
            return Err(bad());
        }
        Ok(data)
    });
    let start = Instant::now();
    loop {
        shared.check()?;
        if let Some(status) = child.0.try_wait()? {
            if !status.success() {
                return Err(bad());
            }
            if send.is_finished() && receive.is_finished() {
                send.join().map_err(|_| bad())??;
                return receive.join().map_err(|_| bad())?;
            }
        }
        if start.elapsed() > Duration::from_secs(30) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn upload_line(hash: &str) -> String {
    format!(
        r#"set -eu
umask 022
mkdir -p /usr/local/lib/firecrab
umask 077
[ ! -L /usr/local/lib/firecrab ] && [ "$(stat -c %u /usr/local/lib/firecrab)" = 0 ] || exit 1
exec 8</usr/local/lib/firecrab
flock -n 8 || {{ echo busy; exit 0; }}
bin={PROGRAM}
new="$bin.{hash}.new"
for partial in "$bin".*.new; do
    [ -f "$partial" ] || [ -L "$partial" ] || continue
    digest=${{partial#"$bin".}}
    digest=${{digest%.new}}
    case "$digest" in *[!0-9a-f]*) continue;; esac
    [ "${{#digest}}" = 64 ] || continue
    unlink "$partial"
done
set -C
: > "$new"
set +C
trap 'unlink "$new" 2>/dev/null || true' EXIT
cat > "$new"
printf '%s  %s\n' '{hash}' "$new" | sha256sum -c - >/dev/null
chmod 755 "$new"
if [ -d /run/fc-screen ]; then
    "$new" retire || {{ echo busy; exit 0; }}
    exec 9</run/fc-screen
    flock -w 3 9 || {{ echo busy; exit 0; }}
fi
mv -f "$new" "$bin"
sync "$bin" /usr/local/lib/firecrab 2>/dev/null || sync
trap - EXIT
echo installed"#
    )
}

pub(super) struct Image {
    pub bytes: &'static [u8],
    pub hash: String,
    pub present: bool,
    pub found: bool,
}

pub(super) fn image_for(host: &dyn Host, shared: &Shared, vm: &str) -> io::Result<Option<Image>> {
    let machine = run(
        host,
        shared,
        vm,
        "uname -m; sha256sum /usr/local/lib/firecrab/fc-screen 2>/dev/null || :",
        b"",
    )?;
    let mut lines = machine.split_whitespace();
    let Some(bytes) = image(lines.next().ok_or_else(bad)?) else {
        return Ok(None);
    };
    let hash = format!("{:x}", Sha256::digest(bytes));
    let installed = lines.next();
    let present = installed == Some(hash.as_str());
    Ok(Some(Image {
        bytes,
        hash,
        present,
        found: installed.is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())),
    }))
}

pub(super) fn upload(
    host: &dyn Host,
    shared: &Shared,
    vm: &str,
    hash: &str,
    image: &'static [u8],
) -> io::Result<bool> {
    match run(
        host,
        shared,
        vm,
        &setup::elevated(&upload_line(hash)),
        image,
    )?
    .trim()
    {
        "installed" => Ok(true),
        "busy" => Ok(false),
        _ => Err(bad()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_upload_does_not_block_the_next_build() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["a".repeat(64), "b".repeat(64), "unrelated".into()] {
            std::fs::write(tmp.path().join(format!("fc-screen.{name}.new")), b"partial").unwrap();
        }
        let line = upload_line(&"a".repeat(64));
        let locked = line
            .split_once("flock -n 8")
            .unwrap()
            .1
            .split_once("\nbin=")
            .unwrap()
            .1;
        let create = locked
            .split_once("set +C")
            .unwrap()
            .0
            .replace(PROGRAM, "./fc-screen");
        assert!(
            std::process::Command::new("sh")
                .args(["-ec", &format!("bin={create}")])
                .current_dir(tmp.path())
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            std::fs::metadata(tmp.path().join(format!("fc-screen.{}.new", "a".repeat(64))))
                .unwrap()
                .len(),
            0
        );
        assert!(
            !tmp.path()
                .join(format!("fc-screen.{}.new", "b".repeat(64)))
                .exists()
        );
        assert!(tmp.path().join("fc-screen.unrelated.new").exists());
    }
}
