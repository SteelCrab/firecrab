use super::*;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub struct Credentials {
    pub china: bool,
    pub api: bool,
    pub value: String,
}
model::private_debug!(Credentials);

pub fn valid_url(provider: Provider, url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.len() <= 8192
        && !url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        && host.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && provider
            .entry()
            .hosts
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn prompt(p: Provider, bytes: &[u8]) -> Option<(String, Option<String>)> {
    let text = String::from_utf8_lossy(bytes);
    let plain = regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
        .ok()?
        .replace_all(&text, "");
    let url = regex::Regex::new(r#"https://[^\s<>"'\x00-\x1f]+"#)
        .ok()?
        .find_iter(&plain)
        .map(|m| m.as_str().trim_end_matches(['.', ',', ')']))
        .find(|s| valid_url(p, s))?;
    let code = if p.entry().sign_in == SignIn::Paste {
        None
    } else {
        let without_url = plain.replace(url, "");
        let re=regex::Regex::new(r"(?i)\b(?:matching\s+)?code(?:\s+is)?\s*[:=]?\s*([0-9]{3} [0-9]{3}|[a-z0-9]{3,10}-[a-z0-9]{3,10}|[a-z0-9]{4,16})\b").ok()?;
        let token = re
            .captures(&without_url)
            .and_then(|m| m.get(1))
            .or_else(|| {
                regex::Regex::new(r"\b[A-Z0-9]{4}-[A-Z0-9]{4}\b")
                    .ok()?
                    .find(&without_url)
            });
        if token.is_none() && (p.entry().sign_in != SignIn::Matching || plain.ends_with(url)) {
            return None;
        }
        token.map(|token| token.as_str().to_owned())
    };
    Some((url.into(), code))
}

fn sign_in_line(p: Provider, method: &str, id: &str) -> String {
    let script = format!(
        r#"{}
[ ! -e "$base/connected" ]
cd "$base"
{} 2>&1
printf '%s\n' {} > "$base/connected""#,
        account::prefix(p),
        account::isolated(p, &format!("{} {method}", account::binary(p)), None),
        quote(id)
    );
    format!("sh -c {}", quote(&script))
}

pub(super) fn terminal(p: Provider) -> String {
    if p.own() {
        sign_in_line(p, p.program().login, "claude")
    } else {
        format!("{} {}", p.program().name, p.program().login)
    }
}

fn import(id: &str, key: String) -> Value {
    json!([{"id":"cred_firecrab","integrationID":id,"label":"Firecrab","active":true,"value":{"type":"key","key":key}}])
}

pub(in crate::ai) fn spawn(
    host: Arc<dyn Host>,
    vm: String,
    p: Provider,
    credentials: Credentials,
    tx: Sender<Msg>,
) -> Running {
    let (stop, check) = mpsc::channel();
    let (input, rx) = mpsc::sync_channel(1);
    let thread = thread::spawn(move || {
        let Ok(connected) = run(host.as_ref(), &vm, p, credentials, &tx, &check, &rx) else {
            if matches!(check.try_recv(), Err(TryRecvError::Empty)) {
                let _ = tx.send(Msg::Notice(Box::new(News::LoginFailed {
                    vm,
                    provider: p,
                    reason: if p.entry().sign_in == SignIn::Address {
                        "ai.forwarding".into()
                    } else {
                        String::new()
                    },
                })));
            }
            return;
        };
        if connected && matches!(check.try_recv(), Err(TryRecvError::Empty)) {
            let _ = tx.send(Msg::Notice(Box::new(News::LoggedIn { vm, provider: p })));
        }
    });
    Running {
        _cancel: stop,
        input: Some(input),
        thread,
    }
}

fn run(
    host: &dyn Host,
    vm: &str,
    p: Provider,
    c: Credentials,
    tx: &Sender<Msg>,
    stop: &Receiver<()>,
    codes: &Receiver<String>,
) -> Result<bool, ()> {
    let entry = p.entry();
    let key = matches!(entry.sign_in, SignIn::Key | SignIn::DeviceOrKey) && !c.value.is_empty();
    let (line, mut data) = if key {
        let id = p.integration(c.china, c.api).ok_or(())?;
        if c.value.len() > 16384 || c.value.trim().is_empty() {
            return Err(());
        }
        (
            sign_in_line(p, "auth import --standalone", id),
            Some(import(id, c.value)),
        )
    } else if entry.sign_in == SignIn::Address {
        return super::local::connect(host, vm, p, &c.value, stop);
    } else {
        if !matches!(
            entry.sign_in,
            SignIn::DeviceOrKey | SignIn::Device | SignIn::Matching | SignIn::Paste
        ) {
            return Err(());
        }
        let mut method = entry.program.login.to_owned();
        if p.first() == Provider::Kimi {
            method.push_str(if c.china { " mainland-cn" } else { " global" })
        }
        (sign_in_line(p, &method, entry.program.name), None)
    };
    let line = remote_line("/root", &line);
    let start = Instant::now();
    for _ in 0..3 {
        if !matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
            return Ok(false);
        }
        let mut child = host.open(vm, &line).map_err(|_| ())?;
        let mut retry = false;
        let result = (|| {
            let mut input = child.stdin.take().ok_or(())?;
            let mut output = child.stdout.take().ok_or(())?;
            let mut errors = child.stderr.take().ok_or(())?;
            thread::spawn(move || {
                let _ = std::io::copy(&mut errors, &mut std::io::sink());
            });
            let (send, receive) = mpsc::sync_channel(2);
            let (cold, startup) = mpsc::channel();
            thread::spawn(move || {
                if key {
                    let _ = std::io::copy(&mut output, &mut std::io::sink());
                } else {
                    read_prompt(p, output, send, cold);
                }
            });
            let mut input = if let Some(data) = data.take() {
                serde_json::to_writer(&mut input, &data).map_err(|_| ())?;
                drop(input);
                None
            } else {
                Some(input)
            };
            while start.elapsed() < Duration::from_secs(600) {
                if !matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
                    return Ok(false);
                }
                if let Ok((url, code)) = receive.try_recv() {
                    tx.send(Msg::Notice(Box::new(News::Login {
                        vm: vm.into(),
                        provider: p,
                        url,
                        code,
                    })))
                    .map_err(|_| ())?;
                }
                if let Ok(code) = codes.try_recv()
                    && entry.sign_in == SignIn::Paste
                {
                    if code.is_empty() || code.len() > 8192 || code.chars().any(char::is_control) {
                        return Err(());
                    }
                    let pipe = input.as_mut().ok_or(())?;
                    writeln!(pipe, "{code}").map_err(|_| ())?;
                }
                if let Some(status) = child.try_wait().map_err(|_| ())? {
                    if status.success() {
                        return Ok(true);
                    }
                    retry = !key
                        && entry.sign_in == SignIn::DeviceOrKey
                        && startup.recv_timeout(Duration::from_secs(1)).is_ok();
                    return Err(());
                }
                if !matches!(
                    stop.recv_timeout(Duration::from_millis(50)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    return Ok(false);
                }
            }
            Err(())
        })();
        if result != Ok(true) {
            let _ = child.kill();
        }
        let _ = child.wait();
        if !retry {
            return result;
        }
    }
    Err(())
}

fn read_prompt(
    p: Provider,
    mut output: impl Read,
    send: mpsc::SyncSender<(String, Option<String>)>,
    cold: Sender<()>,
) {
    let mut buf = [0; 4096];
    let mut bytes = vec![];
    let mut address_shown = false;
    while let Ok(n) = output.read(&mut buf) {
        if n == 0 {
            if !address_shown && p.entry().sign_in == SignIn::DeviceOrKey && missing_method(&bytes)
            {
                let _ = cold.send(());
            }
            return;
        }
        bytes.extend_from_slice(&buf[..n]);
        if let Some(prompt) = prompt(p, &bytes) {
            let complete = p.entry().sign_in != SignIn::Matching || prompt.1.is_some();
            if p.entry().sign_in == SignIn::Paste {
                let _ = send.try_send(prompt.clone());
                read_codes(output, bytes, send, prompt.0);
                return;
            }
            if complete || !address_shown {
                let _ = send.try_send(prompt);
                address_shown = true;
            }
            if complete {
                break;
            }
        }
        if bytes.len() >= 65536 {
            break;
        }
    }
    drop(bytes);
    let _ = std::io::copy(&mut output, &mut std::io::sink());
}

fn read_codes(
    mut output: impl Read,
    mut bytes: Vec<u8>,
    send: mpsc::SyncSender<(String, Option<String>)>,
    url: String,
) {
    let Ok(ask) = regex::bytes::Regex::new(r"(?i)\b(?:enter|paste)\b[^\r\n:]{0,80}\bcode\b") else {
        return;
    };
    let mut buf = [0; 4096];
    let mut first = true;
    loop {
        while let Some(m) = ask.find(&bytes) {
            bytes.drain(..m.end());
            if !first && send.try_send((url.clone(), None)).is_err() {
                return;
            }
            first = false;
        }
        if bytes.len() > 512 {
            bytes.drain(..bytes.len() - 512);
        }
        match output.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
        }
    }
}

// OpenCode can list the integration before it has registered device login.
// Never start another authorization once any part of a prompt has appeared.
fn missing_method(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    bytes.len() < 65536
        && !text.contains("http")
        && !text.contains("enter code")
        && !text.contains("code:")
        && (text.contains("authentication method not found: device")
            || text.contains("integration not found: opencode"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_key_only_appears_in_the_standard_input_payload() {
        let value = "invented-test-value".to_string();
        let c = Credentials {
            value: value.clone(),
            ..Credentials::default()
        };
        let cmd = sign_in_line(Provider::DeepSeek, "auth import --standalone", "deepseek");
        assert!(!cmd.contains(&value) && !format!("{c:?}").contains(&value));
        assert!(cmd.contains("auth import --standalone") && cmd.contains("connected"));
        let payload = import("deepseek", c.value);
        assert_eq!(payload[0]["value"]["key"], value);
        assert_eq!(payload[0]["integrationID"], "deepseek");
    }
    #[test]
    fn cursor_can_show_the_address_before_the_matching_number_arrives() {
        let url = b"https://cursor.com/login\n";
        assert_eq!(prompt(Provider::Cursor, url).unwrap().1, None);
        assert!(prompt(Provider::Grok, b"https://grok.com/login\n").is_none());
    }
    #[test]
    fn sign_in_addresses_are_checked_per_provider_before_a_code_is_shown() {
        let text = b"visit https://github.com/login/device and enter code TEST-TEST";
        assert_eq!(
            prompt(Provider::Copilot, text).unwrap().1.as_deref(),
            Some("TEST-TEST")
        );
        assert!(prompt(Provider::Grok, text).is_none());
        assert!(
            prompt(
                Provider::Copilot,
                b"https://github.com.invalid/code TEST-TEST"
            )
            .is_none()
        );
        assert!(
            prompt(
                Provider::Antigravity,
                b"https://accounts.google.com/o/oauth2/auth"
            )
            .unwrap()
            .1
            .is_none()
        );
        assert_eq!(
            prompt(
                Provider::Cursor,
                b"https://cursor.com/login\nMatching code: 111 222"
            )
            .unwrap()
            .1
            .as_deref(),
            Some("111 222")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_device_method_retries_only_before_a_prompt_and_never_for_a_key() {
        use std::io;
        use std::process::{Child, Stdio};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Guest(AtomicUsize, &'static str);
        impl Host for Guest {
            fn open(&self, _: &str, _: &str) -> io::Result<Child> {
                let n = self.0.fetch_add(1, Ordering::Relaxed);
                let script = if n == 0 {
                    r#"printf '%s\n' "$1"; exit 1"#
                } else {
                    "exit 0"
                };
                Command::new("sh")
                    .args(["-c", script, "login", self.1])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
            }
            fn on(&self, _: &str) -> bool {
                true
            }
            fn rights(&self, _: &str) -> Rights {
                unreachable!()
            }
            fn save_rights(&self, _: &str, _: Rights) {
                unreachable!()
            }
        }
        for (message, key, expected) in [
            (
                "Authentication method not found: device. Available: key",
                "",
                2,
            ),
            ("Integration not found: opencode", "", 2),
            (
                "https://opencode.ai/login\nIntegration not found: opencode",
                "",
                1,
            ),
            (
                "Enter code: TEST-TEST\nAuthentication method not found: device",
                "",
                1,
            ),
            ("Integration not found: opencode", "test-input", 1),
            ("Permission denied", "", 1),
        ] {
            let guest = Guest(AtomicUsize::new(0), message);
            let (tx, _rx) = mpsc::channel();
            let (_cancel, stop) = mpsc::channel();
            let (_input, codes) = mpsc::channel();
            let c = Credentials {
                value: key.into(),
                ..Credentials::default()
            };
            let result = run(&guest, "guest", Provider::OpenCode, c, &tx, &stop, &codes);
            assert_eq!(guest.0.load(Ordering::Relaxed), expected);
            assert_eq!(result == Ok(true), expected == 2);
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_second_code_prompt_reuses_the_same_login_and_input_pipe() {
    use std::process::{Child, Stdio};
    struct Guest;
    impl Host for Guest {
        fn open(&self, _: &str, _: &str) -> std::io::Result<Child> {
            Command::new("sh")
                .env_clear()
                .args([
                    "-c",
                    r#"
printf 'https://accounts.google.com/example\nEnter authorization code: '
read -r first || exit 1
printf '\nEnter authorization code: '
read -r second && test "$first" != "$second"
"#,
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            unreachable!()
        }
        fn save_rights(&self, _: &str, _: Rights) {
            unreachable!()
        }
    }
    let (tx, rx) = mpsc::channel();
    let job = spawn(
        Arc::new(Guest),
        "dev".into(),
        Provider::Antigravity,
        Credentials::default(),
        tx,
    );
    let next = || {
        let Msg::Notice(news) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!()
        };
        *news
    };
    for value in ["first", "second"] {
        assert!(matches!(next(), News::Login { .. }));
        job.input.as_ref().unwrap().send(value.into()).unwrap();
    }
    assert!(matches!(next(), News::LoggedIn { .. }));
    job.thread.join().unwrap();
}
