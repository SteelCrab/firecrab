use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::act::{WRITE, checked};
use super::*;
use crate::guest::shell::{End, Lack, Limit, Part, Place, Shell, Step, Stop, nonce, quote};

const RELEASE: &str = "https://github.com/SteelCrab/podbag/releases/download/v0.6.1";
pub(super) struct Build {
    arch: &'static str,
    sha: &'static str,
    pub(super) len: u64,
}
pub(super) const ARM: Build = Build {
    arch: "aarch64",
    sha: "cbb63f562a16ab37f358035b92b476b356d0ad3c24eb39320b4f4c5e2c2956b5",
    len: 51_320_736,
};
const X86: Build = Build {
    arch: "x86_64",
    sha: "c2f0046e2e0f985af2010e5ebae6ab186757fdc09eb5c8b3673a411280f241d3",
    len: 55_978_424,
};

impl Build {
    fn verify(&self, path: &Path) -> Result<Vec<u8>, Error> {
        let meta = fs::symlink_metadata(path).map_err(Lack::from)?;
        if !meta.is_file() || meta.len() != self.len {
            return Err(Error::Checksum);
        }
        let data = fs::read(path).map_err(Lack::from)?;
        if format!("{:x}", Sha256::digest(&data)) != self.sha {
            return Err(Error::Checksum);
        }
        Ok(data)
    }

    fn download(
        &self,
        dir: &Path,
        curl: Command,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Vec<u8>, Error> {
        fs::create_dir_all(dir).map_err(Lack::from)?;
        let file = format!("podbag-{}-linux", self.arch);
        let url = format!("{RELEASE}/{file}");
        let saved = dir.join(format!("{file}-0.6.1"));
        let _guard = download_lock(&dir.join(format!("{file}.lock")), stop)?;
        if saved.try_exists().map_err(Lack::from)? {
            return self.verify(&saved);
        }
        let tmp = dir.join(format!("{file}-0.6.1.part"));
        let part = match fs::symlink_metadata(&tmp) {
            Ok(meta) if meta.is_file() => meta.len(),
            Ok(_) => return Err(Error::Checksum),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(Lack::from(e).into()),
        };
        let of = Some(self.len);
        if part < self.len {
            tell(Step::Downloading { part, of });
            if stop.asked() {
                return Err(Lack::Stopped.into());
            }
            resume(curl, &url, &tmp, part, self.len, stop, tell)?;
        }
        let data = self.verify(&tmp).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        fs::rename(tmp, saved).map_err(Lack::from)?;
        Ok(data)
    }
}

fn download_lock(path: &Path, stop: &Stop) -> Result<fs::File, Error> {
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(Lack::from)?;
    loop {
        if stop.asked() {
            return Err(Lack::Stopped.into());
        }
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
            Err(fs::TryLockError::Error(e)) => return Err(Lack::from(e).into()),
        }
    }
    Ok(lock)
}

fn resume(
    mut curl: Command,
    url: &str,
    tmp: &Path,
    mut part: u64,
    total: u64,
    stop: &Stop,
    tell: &mut dyn FnMut(Step),
) -> Result<(), Error> {
    let of = Some(total);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        curl.creation_flags(0x0800_0000);
    }
    let mut child = curl
        .args([
            "--disable",
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "60",
            "--speed-limit",
            "1",
            "--speed-time",
            "60",
            "--continue-at",
            "-",
            "--max-filesize",
            &total.to_string(),
            "--output",
        ])
        .arg(tmp)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::MissingCurl(url.to_owned())
            } else {
                Error::Download(url.to_owned())
            }
        })?;
    loop {
        if stop.asked() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Lack::Stopped.into());
        }
        if let Some(status) = child.try_wait().map_err(Lack::from)? {
            if !status.success() {
                return Err(Error::Download(url.into()));
            }
            break;
        }
        if let Ok(meta) = fs::metadata(tmp)
            && meta.len() > part
            && meta.len() < total
        {
            part = meta.len();
            tell(Step::Downloading { part, of });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn upload(data: &[u8]) -> String {
    let mut script = String::with_capacity(data.len() * 14 / 10 + 512);
    script.push_str("set -eu\numask 077\nmkdir -p /usr/local/bin\nfile=/usr/local/bin/.podbag-$1\n(set -C; : >\"$file\")\ntrap 'rm -f \"$file\"' EXIT\n");
    for block in data.chunks(192 * 1024) {
        script.push_str("printf %s ");
        STANDARD.encode_string(block, &mut script);
        script.push_str(" | base64 -d >>\"$file\"\n");
    }
    script.push_str("trap - EXIT\n");
    script
}

fn install() -> String {
    let mut script = String::from(
        "set -eu\numask 077\nfile=/usr/local/bin/.podbag-$2\ntrap 'rm -f \"$file\"' EXIT\n",
    );
    script.push_str(include_str!("install.sh"));
    script.push_str(&format!(
        "printf %s {} >\"$boot.new\"\n",
        quote(include_str!("boot.sh"))
    ));
    script.push_str("chmod \"$mode\" \"$boot.new\"\nmv -f \"$boot.new\" \"$boot\"\n/usr/local/bin/podbag engine --target podbag list container >/dev/null\n");
    script
}

impl<S: Shell> Guest<S> {
    pub(super) fn installed_version(&self, vm: &Place) -> Result<String, Error> {
        let script = r#"target=/usr/local/bin/podbag
if command -v podbag >/dev/null; then podbag --version || exit 1; fi
if [ -e "$target" ] && [ "$(command -v podbag)" != "$target" ]; then "$target" --version; fi
"#;
        let output = checked(self.shell.run(vm, script, &[], Limit::READ)?, &[])?;
        let mut found = "";
        for line in std::str::from_utf8(&output)
            .map_err(|_| Error::Incomplete)?
            .lines()
        {
            let version = line
                .strip_prefix("podbag ")
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 128
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c))
                })
                .ok_or(Error::Incomplete)?;
            plan::check_version(version)?;
            if !found.is_empty() && version != found {
                return Err(Error::Incomplete);
            }
            found = version;
        }
        Ok(found.into())
    }

    fn build(&self, vm: &Place) -> Result<Build, Error> {
        let arch = checked(self.shell.run(vm, "uname -m\n", &[], Limit::READ)?, &[])?;
        match arch.trim_ascii() {
            b"aarch64" | b"arm64" => Ok(ARM),
            b"x86_64" | b"amd64" => Ok(X86),
            _ => Err(Error::Architecture),
        }
    }

    pub(super) fn setup(&self, vm: &Place, from: String) -> Result<Setup, Error> {
        let build = self.build(vm)?;
        let saved = self
            .cache
            .join(format!("podbag-{}-linux-0.6.1", build.arch));
        let download = if saved.try_exists().map_err(Lack::from)? {
            build.verify(&saved)?;
            None
        } else {
            Some(build.len)
        };
        Ok(Setup {
            from,
            version: "0.6.1",
            download,
        })
    }

    pub(super) fn prepare(
        &self,
        vm: &Place,
        version: &str,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<(), Error> {
        let build = self.build(vm)?;
        let curl = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        let data = build.download(&self.cache, curl, stop, tell)?;
        tell(Step::Downloading {
            part: build.len,
            of: Some(build.len),
        });
        if stop.asked() {
            return Err(Lack::Stopped.into());
        }
        let file = nonce()?;
        let mut lines = std::collections::VecDeque::new();
        let end = self
            .shell
            .follow(vm, &upload(&data), &[&file], stop, &mut |line| {
                if line.stderr {
                    if lines.len() == 3 {
                        lines.pop_front();
                    }
                    lines.push_back(line.text);
                }
            });
        if end != End::Code(0) || stop.asked() {
            let _ = self.shell.run(
                vm,
                "rm -f \"/usr/local/bin/.podbag-$1\"\n",
                &[&file],
                Limit::READ,
            );
            return Err(match end {
                End::Stopped | End::Code(0) => Lack::Stopped.into(),
                End::Failed(e) => e.into(),
                End::Code(_) => Error::Program(lines.into()),
            });
        }
        // The commit is separate from the cancellable transfer.
        tell(Step::Installing);
        let result = self
            .shell
            .run(vm, &install(), &[build.sha, &file, version], WRITE)?;
        match result.code {
            49 => return Err(Error::Checksum),
            51 => return Err(Lack::Cgroup.into()),
            52 => {
                let version = self.installed_version(vm)?;
                plan::check_version(&version)?;
                return Err(Error::Incomplete);
            }
            _ => (),
        }
        checked(result, &[])?;
        Ok(())
    }

    pub(super) fn kernel(&self, vm: &Place) -> Result<(), Error> {
        let result = self
            .shell
            .run(vm, include_str!("kernel.sh"), &[], Limit::READ)?;
        Self::parts(&checked(result, &[])?).map_err(Into::into)
    }

    pub(super) fn parts(body: &[u8]) -> Result<(), Lack> {
        let mut missing = Vec::new();
        for name in String::from_utf8_lossy(body).lines() {
            let part = match name {
                "overlay" => Part::Overlay,
                "bridge" => Part::Bridge,
                "veth" => Part::Veth,
                "nftables" => Part::Nftables,
                _ => return Err(Lack::Invalid),
            };
            if !missing.contains(&part) {
                missing.push(part);
            }
        }
        if !missing.is_empty() {
            return Err(Lack::Kernel(missing));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binary_crosses_stdin_in_blocks_and_is_verified_before_installation() {
        use crate::guest::shell::Local;
        let dir = tempfile::tempdir().unwrap();
        let sh = Local::new(dir.path());
        let vm = Place {
            on: true,
            ..Place::default()
        };
        let bytes = vec![0xfb; 205_001];
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let full = install();
        let transfer = upload(&bytes).replace("/usr/local/bin", "./bin");
        let (stage, _) = full.split_once("chmod 755").unwrap();
        let script = stage
            .replace("/usr/local/bin", "./bin")
            .replace("sha256sum -c -", "verify");
        let check = "verify() { read -r expected path; [ \"$expected\" = ok ] && cat \"$path\" >received; }\n";
        let stage = format!("{check}{script}");
        assert!(!stage.contains("mount -t") && !stage.contains("/usr/"));
        assert!(full.contains("sha256sum -c -"));
        assert_eq!(
            sh.run(&vm, &transfer, &["part"], Limit::READ).unwrap().code,
            0
        );
        let rejected = sh.run(&vm, &stage, &[&hash, "part"], Limit::READ).unwrap();
        assert_eq!(rejected.code, 49);
        assert!(!dir.path().join("received").exists());
        assert_eq!(
            sh.run(&vm, &transfer, &["part"], Limit::READ).unwrap().code,
            0
        );
        let accepted = sh.run(&vm, &stage, &["ok", "part"], Limit::READ).unwrap();
        assert_eq!(accepted.code, 0);
        assert!(fs::read(dir.path().join("received")).unwrap() == bytes);
        assert_eq!(fs::read_dir(dir.path().join("bin")).unwrap().count(), 0);
    }

    #[test]
    fn a_corrupt_cached_release_is_never_installed_or_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        for build in [ARM, X86] {
            let file = dir
                .path()
                .join(format!("podbag-{}-linux-0.6.1", build.arch));
            fs::write(&file, b"broken").unwrap();
            assert!(matches!(
                build.download(
                    dir.path(),
                    Command::new("unused"),
                    &Stop::default(),
                    &mut |_| {}
                ),
                Err(Error::Checksum)
            ));
        }
    }

    #[test]
    fn a_slow_download_resumes_reports_progress_and_verifies_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let build = Build {
            arch: "fixture",
            len: 3,
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let fake = || {
            let mut command = Command::new("sh");
            command.current_dir(dir.path()).args([
                "-c",
                r#"
echo "$*" >args
while [ "$1" != --output ]; do shift; done
file=$2
if [ ! -f "$file" ]; then printf ab >"$file"; exit 28; fi
[ "$(cat "$file")" = ab ] || exit 3
printf c >>"$file"
"#,
                "curl",
            ]);
            command
        };
        let mut steps = vec![];
        let mut tell = |step| steps.push(step);
        let stop = Stop::default();
        assert!(matches!(
            build.download(dir.path(), fake(), &stop, &mut tell),
            Err(Error::Download(_))
        ));
        let bytes = build
            .download(dir.path(), fake(), &stop, &mut tell)
            .unwrap();
        assert_eq!(bytes, b"abc");
        let args = fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(!args.contains("--max-time"));
        assert!(args.contains("--continue-at -") && args.contains("--speed-time 60"));
        assert!(steps.contains(&Step::Downloading {
            part: 2,
            of: Some(3)
        }));
    }

    #[test]
    fn cancellation_during_download_keeps_the_received_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let build = Build {
            arch: "fixture",
            len: 3,
            sha: "unused",
        };
        let mut command = Command::new("sh");
        command.current_dir(dir.path()).args([
            "-c",
            r#"
while [ "$1" != --output ]; do shift; done
printf a >"$2"
exec sleep 5
"#,
            "curl",
        ]);
        let stop = Stop::default();
        let result = build.download(dir.path(), command, &stop, &mut |step| {
            if let Step::Downloading { part: 1, .. } = step {
                stop.ask();
            }
        });
        assert!(matches!(result, Err(Error::Lack(Lack::Stopped))));
        assert_eq!(
            fs::read(dir.path().join("podbag-fixture-linux-0.6.1.part")).unwrap(),
            b"a"
        );
        assert!(!dir.path().join("podbag-fixture-linux-0.6.1").exists());
    }

    #[test]
    fn even_a_file_of_the_right_size_needs_the_pinned_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture");
        let build = Build {
            len: 3,
            arch: "fixture",
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        fs::write(&path, b"abc").unwrap();
        assert!(build.verify(&path).is_ok());
        fs::write(&path, b"abd").unwrap();
        assert!(matches!(build.verify(&path), Err(Error::Checksum)));
    }
}
