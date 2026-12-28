use super::{Engine, Provider, wire::quote};
use serde_json::{Value, json};

pub(super) fn root(p: Provider) -> String {
    format!("\"$HOME/.local/share/firecrab/ai/{}\"", p.folder())
}

pub(super) fn binary(p: Provider) -> String {
    let program = p.program();
    if program.engine != Engine::Acp {
        return program.name.into();
    }
    format!(
        "\"$HOME/.local/share/firecrab/agents/{}/{}/{}\"",
        program.name, program.version, program.bin
    )
}

pub(super) fn config(local: Option<Value>) -> Value {
    let mut settings = json!({
     "permission":{"bash":"ask","edit":"ask","webfetch":"ask","websearch":"ask","external_directory":"ask","execute":"ask","screen_*":"ask"},
     "agents":{"plan":{"permissions":[{"action":"edit","resource":"*","effect":"deny"}]}}
    });
    if let Some(local) = local {
        settings["providers"] = local
    }
    settings
}

// Start with an empty environment. A key or permission switch in the login shell
// could otherwise select another account, even when the agent has its own home.
pub(super) fn prefix(p: Provider) -> String {
    format!(
        r#"set -eu
umask 077
base={}
[ ! -L "$base" ]
mkdir -p "$base/tmp" "$base/run"
chmod 700 "$base" "$base/run"
"#,
        root(p)
    )
}

pub(super) fn isolated(p: Provider, program: &str, local: Option<Value>) -> String {
    if !p.own() {
        return program.into();
    }
    let settings = match p.program().engine {
        Engine::Codex => r#"CODEX_HOME="$base""#.to_string(),
        Engine::Claude => r#"CLAUDE_CONFIG_DIR="$base""#.to_string(),
        Engine::Acp => {
            let mut s = p.program().settings.to_owned();
            if p.program().name == "opencode" {
                s.push_str(" OPENCODE_CONFIG_CONTENT=");
                s.push_str(&quote(&config(local).to_string()));
            }
            s
        }
    };
    format!(
        r#"env -i PATH="$PATH" LANG=C.UTF-8 TERM=dumb NO_COLOR=1 BROWSER=false HOME="$base" XDG_CONFIG_HOME="$base/config" XDG_DATA_HOME="$base/data" XDG_CACHE_HOME="$base/cache" XDG_STATE_HOME="$base/state" XDG_RUNTIME_DIR="$base/run" TMPDIR="$base/tmp" {settings} {program}"#
    )
}

pub(super) fn command(p: Provider, program: &str) -> String {
    if !p.own() {
        return program.into();
    }
    format!(
        "sh -c {}",
        quote(&format!("{}exec {}", prefix(p), isolated(p, program, None)))
    )
}

pub(super) fn agent(p: Provider, local: Option<Value>, probe: bool) -> String {
    let program = format!("{} {}", binary(p), p.program().args);
    let command = isolated(p, &program, local);
    let mut script = prefix(p);
    if p.first() == Provider::Grok {
        script.push_str(
            r#"dir=$PWD
while :; do
    for file in .claude/settings.json .claude/settings.local.json .grok/config.toml; do
        [ ! -s "$dir/$file" ] || { printf '%s\n' '"unsafe-rules"'; exit 1; }
    done
    [ "$dir" != / ] || break
    dir=$(dirname "$dir")
done
"#,
        );
    }
    if probe {
        script.push_str(
            r#"work=$(mktemp -d "$base/tmp/models.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"
printf '{"folder":"%s"}\n' "$work"
"#,
        )
    } else {
        script.push_str("exec ")
    }
    script.push_str(&command);
    format!("sh -c {}", quote(&script))
}

pub(super) fn logout(p: Provider) -> String {
    let action = format!("{} {}", binary(p), p.program().logout);
    if !p.own() {
        return action;
    }
    let mut script = format!("set -eu\nbase={}\n", root(p));
    if p.first() != Provider::Local {
        let mut action = action;
        script.push_str("if [ -d \"$base\" ] && [ ! -L \"$base\" ]");
        if p.program().name == "opencode" {
            script.push_str(
                r#" && [ -f "$base/connected" ] && read -r integration < "$base/connected"; then
set -- "$integration"
[ "$integration" = opencode ] || set -- "$integration" Firecrab
"#,
            );
            action.push_str(r#" "$@""#);
        } else {
            script.push_str("; then\n");
        }
        script.push_str("timeout 20 ");
        script.push_str(&isolated(p, &action, None));
        script.push_str(" >/dev/null 2>&1 || :\nfi\n");
    }
    script.push_str(r#"rm -rf -- "$base""#);
    format!("sh -c {}", quote(&script))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolation_applies_to_every_command_of_the_second_account() {
        for p in Provider::ALL {
            let other = p.numbered(2).unwrap();
            let s = command(other, "true");
            assert!(
                s.contains(&other.folder())
                    && s.contains("env -i")
                    && s.contains("XDG_DATA_HOME")
                    && s.contains("TMPDIR")
            );
            assert!(!s.contains(&p.folder()));
            assert!(!logout(other).contains(&p.folder()));
        }
        assert_eq!(command(Provider::Claude, "claude"), "claude");
    }
    #[test]
    fn plan_edits_stay_blocked_even_when_general_edits_ask() {
        let v = config(None);
        assert_eq!(v["permission"]["edit"], "ask");
        assert_eq!(v["agents"]["plan"]["permissions"][0]["effect"], "deny");
    }

    #[test]
    fn copilot_cannot_restore_shell_credentials_after_the_environment_is_cleared() {
        let line = isolated(Provider::Copilot, "true", None);
        assert!(line.contains("env -i") && line.contains("COPILOT_DISABLE_LOGIN_SHELL_ENV=1"));
    }

    #[cfg(unix)]
    #[test]
    fn a_parent_projects_saved_approvals_stop_grok_before_it_can_open_a_chat() {
        let home = tempfile::tempdir().unwrap();
        let parent = home.path().join("project");
        let child = parent.join("src");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::create_dir_all(parent.join(".claude")).unwrap();
        std::fs::write(parent.join(".claude/settings.json"), "{}").unwrap();
        let result = std::process::Command::new("sh")
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .current_dir(child)
            .args(["-c", &agent(Provider::Grok, None, false)])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert_eq!(result.stdout, b"\"unsafe-rules\"\n");
    }

    #[cfg(unix)]
    #[test]
    fn logout_removes_only_the_private_home_even_if_the_program_or_marker_is_missing() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        for p in [
            Provider::Grok,
            Provider::DeepSeek,
            Provider::Codex.numbered(2).unwrap(),
        ] {
            let home = tempfile::tempdir().unwrap();
            let base = home
                .path()
                .join(".local/share/firecrab/ai")
                .join(p.folder());
            fs::create_dir_all(&base).unwrap();
            fs::write(base.join("test"), "private").unwrap();
            if p.first() == Provider::DeepSeek {
                fs::create_dir(base.join("connected")).unwrap();
            }
            let timeout = home.path().join("timeout");
            fs::write(
                &timeout,
                "#!/bin/sh\n[ \"$1\" = 20 ] || exit 1\nshift\nexec \"$@\"\n",
            )
            .unwrap();
            fs::set_permissions(timeout, fs::Permissions::from_mode(0o755)).unwrap();
            let program = home.path().join("codex");
            fs::write(&program, "#!/bin/sh\nexit 7\n").unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let status = std::process::Command::new("sh")
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", format!("{}:/usr/bin:/bin", home.path().display()))
                .args(["-c", &logout(p)])
                .output()
                .unwrap()
                .status;
            assert!(status.success() && !base.exists() && program.exists());
            assert!(logout(p).contains("timeout 20"));
        }
        assert_eq!(logout(Provider::Codex), "codex logout");
        assert_eq!(logout(Provider::Claude), "claude auth logout");
    }
}
