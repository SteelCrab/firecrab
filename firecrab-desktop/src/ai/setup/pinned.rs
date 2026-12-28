use super::{Provider, packages};
use crate::ai::ChatId;
use std::fmt::Write;

pub(super) const PLATFORM: &str = include_str!("platform.sh");

pub(super) fn install(provider: Provider) -> Option<String> {
    let p = provider.program();
    let mut choices = String::new();
    for b in p.builds {
        let libc = if p.glibc == 0 {
            "*"
        } else if b.musl {
            "musl"
        } else {
            "gnu"
        };
        let check = if libc == "gnu" {
            format!(r#"[ "$minor" -ge {} ] || exit 1; "#, p.glibc)
        } else {
            String::new()
        };
        writeln!(
            choices,
            "    {}-{libc}) {check}url='{}'; size={}; sha={} ;;",
            b.arch, b.url, b.size, b.sha256
        )
        .ok()?;
    }
    let alpine = if p.glibc == 0 { "" } else { "libgcc libstdc++" };
    let unpack = match p.name {
        "grok" => r#"gzip -dc "$stage/pkg" >"$stage/bin/grok""#,
        "cursor-agent" => r#"tar -xzf "$stage/pkg" --strip-components=1 -C "$stage/bin""#,
        _ => r#"tar -xzf "$stage/pkg" -C "$stage/bin""#,
    };
    let id = format!("agent-{}", ChatId::new().ok()?);
    Some(
        include_str!("pinned.sh")
            .replace("@platform@", PLATFORM)
            .replace("@choices@", &choices)
            .replace("@packages@", &packages(&id, alpine))
            .replace("@name@", p.name)
            .replace("@version@", p.version)
            .replace("@unpack@", unpack)
            .replace("@bin@", p.bin)
            .replace("@settings@", p.settings),
    )
}

#[cfg(all(test, unix))]
#[test]
fn a_broken_pipe_removes_the_stage_and_only_abandoned_stages_are_collected() {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".stage.expired");
    let fresh = home.path().join(".stage.active");
    fs::create_dir(&old).unwrap();
    fs::create_dir(&fresh).unwrap();
    fs::File::open(&old)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(20 * 60))
        .unwrap();
    let script = include_str!("pinned.sh")
        .split_once("cd \"$root\"")
        .unwrap()
        .1
        .split_once("printf")
        .unwrap()
        .0;
    let output = std::process::Command::new("sh")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir(home.path())
        .args(["-c", &format!("set -eu\n{script}\nkill -PIPE $$\nexit 0")])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(fresh.is_dir() && !old.exists());
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}
