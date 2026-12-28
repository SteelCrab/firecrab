#![cfg(target_os = "macos")]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

use firecrab_desktop::ai::ChatId;
use serde_json::{Value, json};

struct Lab {
    root: PathBuf,
    port: u16,
    case: &'static str,
    stop: Arc<AtomicBool>,
    server: Option<thread::JoinHandle<()>>,
}
impl Drop for Lab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.server.take() {
            let _ = t.join();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Lab {
    fn new(case: &'static str) -> Self {
        let tmp = std::env::temp_dir().canonicalize().unwrap();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap())
            .canonicalize()
            .unwrap();
        assert!(
            !tmp.starts_with(home)
                && !tmp.starts_with("/Users")
                && !tmp.starts_with("/private/tmp")
        );
        let root = tmp.join(format!("isolated-{}", ChatId::new().unwrap()));
        fs::create_dir(&root).unwrap();
        for name in ["home", "codex", "claude", "project", "tmp", "bin"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let server = thread::spawn(move || {
            let mut n = 0;
            while !done.load(Ordering::Acquire) {
                if let Ok((mut conn, _)) = listener.accept() {
                    conn.set_nonblocking(false).unwrap();
                    conn.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
                    if let Err(e) = serve(&mut conn, case, &mut n)
                        && case != "endless"
                    {
                        eprintln!("local response for {case} failed ({:?})", e.kind());
                    }
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
        Self {
            root,
            port,
            case,
            stop,
            server: Some(server),
        }
    }
    fn command(&self, exe: &Path) -> Command {
        let exe = exe.canonicalize().unwrap();
        let profile = format!(
            r#"(version 1)(allow default)
            (deny network*)(allow network-outbound (remote ip "localhost:{}"))
            (deny file-read* (subpath "/Users"))(allow file-read* (literal "{}"))
            (deny file-write*)(allow file-write* (subpath "{}") (literal "/dev/null"))
            (deny mach-lookup (global-name "com.apple.securityd"))"#,
            self.port,
            exe.display(),
            self.root.display()
        );
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p")
            .arg(profile)
            .arg(exe)
            .current_dir(self.root.join("project"))
            .env_clear()
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("CODEX_HOME", self.root.join("codex"))
            .env("CLAUDE_CONFIG_DIR", self.root.join("claude"))
            .env("PATH", format!("{}/bin:/usr/bin:/bin", self.root.display()))
            .env("SHELL", "/bin/sh")
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        cmd
    }
    fn codex(&self, rules: bool) -> Process {
        if rules {
            fs::create_dir_all(self.root.join("codex/rules")).unwrap();
            fs::write(
                self.root.join("codex/rules/firecrab.rules"),
                "prefix_rule(pattern=[\"fcprobe\"], decision=\"prompt\")\n",
            )
            .unwrap();
        }
        let mut cmd = self.command(Path::new("/opt/homebrew/bin/codex"));
        cmd.args([
            "app-server",
            "-c",
            "model_provider=\"false\"",
            "-c",
            "model_providers.false.name=\"false\"",
            "-c",
            "model_providers.false.wire_api=\"responses\"",
            "-c",
            "model_providers.false.env_key=\"FALSE_KEY\"",
            "-c",
            "model_providers.false.stream_max_retries=0",
            "-c",
            "model_providers.false.request_max_retries=0",
            "-c",
            "model=\"gpt-5.1-codex\"",
            "-c",
        ])
        .arg(format!(
            "model_providers.false.base_url=\"http://127.0.0.1:{}/v1\"",
            self.port
        ))
        .env("FALSE_KEY", "none");
        Process::new(&mut cmd)
    }
}
struct Process {
    child: Child,
    rx: mpsc::Receiver<Value>,
    lines: Vec<Value>,
}
impl Drop for Process {
    fn drop(&mut self) {
        self.child.stdin.take();
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
impl Process {
    fn new(cmd: &mut Command) -> Self {
        let mut child = cmd.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        Self {
            child,
            rx,
            lines: vec![],
        }
    }
    fn send(&mut self, v: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{v}").unwrap();
        self.lines.push(json!({"send":v}));
    }
    fn read(&mut self) -> Value {
        let v = self
            .rx
            .recv_timeout(Duration::from_secs(90))
            .expect("no protocol line");
        self.lines.push(json!({"receive":v}));
        v
    }
    fn reply(&mut self, id: usize) -> Value {
        loop {
            let v = self.read();
            if v["id"] == id {
                assert!(v.get("error").is_none(), "protocol request {id} failed");
                return v["result"].clone();
            }
        }
    }
    fn init(&mut self, lab: &Lab, sandbox: &str, session: Option<&str>) -> Value {
        self.send(json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"firecrab","title":"Firecrab","version":"0.4.3"},"capabilities":{"experimentalApi":lab.case=="question","requestAttestation":false,"optOutNotificationMethods":["remoteControl/status/changed"]}}}));
        self.reply(1);
        self.send(json!({"method":"initialized"}));
        let mut params = json!({"cwd":lab.root.join("project"),"approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":sandbox});
        let method = if let Some(s) = session {
            params["threadId"] = json!(s);
            "thread/resume"
        } else {
            "thread/start"
        };
        self.send(json!({"method":method,"id":2,"params":params}));
        self.reply(2)["thread"].clone()
    }
    fn save(&self, lab: &Lab, name: &str) {
        let dir = Path::new("tests/ai/lines");
        fs::create_dir_all(dir).unwrap();
        let mut text = String::new();
        for row in &self.lines {
            let mut row = row.clone();
            clean(&mut row);
            text.push_str(&row.to_string());
            text.push('\n');
        }
        let ids =
            regex::Regex::new(r"(?i)\b[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\b").unwrap();
        let paths = regex::Regex::new(r#"/(?:Users|Volumes|private|opt)/[^"\\ ]*"#).unwrap();
        let text = text.replace(lab.root.to_str().unwrap(), "/example");
        let text = paths.replace_all(&text, "/example");
        let mut known = std::collections::BTreeMap::new();
        let text = ids.replace_all(&text, |c: &regex::Captures<'_>| {
            let i = known.len();
            known
                .entry(c[0].to_owned())
                .or_insert_with(|| format!("id-{i}"))
                .clone()
        });
        assert!(!text.contains('@') && !text.contains("isolated-") && !text.contains("Bearer "));
        fs::write(dir.join(format!("{name}.jsonl")), text.as_bytes()).unwrap();
    }
}
fn clean(value: &mut Value) {
    match value {
        Value::Object(m) => {
            for k in [
                "userAgent",
                "platformFamily",
                "platformOs",
                "gitInfo",
                "source",
                "installationId",
                "hostname",
                "userId",
                "email",
                "auth",
                "account",
                "apiKeySource",
                "config",
                "instructions",
                "plugins",
                "mcp_servers",
                "agents",
                "slash_commands",
                "skills",
                "tools",
                "commands",
                "models",
                "agentDefinitions",
                "output_style",
                "betas",
                "uuid",
                "transcript_path",
                "memory_paths",
                "pid",
                "projectsDirectory",
                "user_output_styles_dir",
            ] {
                m.remove(k);
            }
            for v in m.values_mut() {
                clean(v);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(clean),
        _ => {}
    }
}

fn serve(conn: &mut TcpStream, case: &str, n: &mut usize) -> std::io::Result<()> {
    let mut r = BufReader::new(&mut *conn);
    let mut request = String::new();
    r.read_line(&mut request)?;
    let mut len = 0;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if line
            .trim()
            .eq_ignore_ascii_case("transfer-encoding: chunked")
        {
            chunked = true;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    if chunked {
        loop {
            let mut size = String::new();
            r.read_line(&mut size)?;
            let n = u64::from_str_radix(size.trim().split(';').next().unwrap_or_default(), 16)
                .map_err(|_| std::io::ErrorKind::InvalidData)?;
            std::io::copy(&mut (&mut r).take(n), &mut std::io::sink())?;
            let mut newline = String::new();
            r.read_line(&mut newline)?;
            if n == 0 {
                break;
            }
        }
    } else {
        std::io::copy(&mut (&mut r).take(len), &mut std::io::sink())?;
    }
    if !request.starts_with("POST /v1/responses") && !request.starts_with("POST /v1/messages") {
        return write!(
            conn,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
    }
    *n += 1;
    if case == "limit" {
        return write!(
            conn,
            "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{\"type\":\"error\",\"error\":{{\"type\":\"rate_limit_error\",\"message\":\"trial limit\"}}}}"
        );
    }
    write!(
        conn,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    let turn = if *n == 1 { case } else { "text" };
    let events = if request.starts_with("POST /v1/messages") {
        messages(turn, *n)
    } else {
        responses(turn)
    };
    for e in events {
        write!(
            conn,
            "event: {}\ndata: {e}\n\n",
            e["type"].as_str().unwrap()
        )?;
    }
    conn.flush()?;
    if case == "endless" {
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(100));
            conn.write_all(b": ...\n\n")?;
        }
    }
    Ok(())
}

fn responses(case: &str) -> Vec<Value> {
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"response1","status":"in_progress","output":[]}}),
    ];
    if case == "cut" {
        return events;
    }
    let mut out = vec![];
    match case{
        "tools" => {
            for (i,(name,args)) in calls().into_iter().enumerate() {
                let (namespace, name) = name.rsplit_once("__").unwrap();
                out.push(json!({"type":"function_call","namespace":namespace,"name":name,"arguments":args.to_string(),"call_id":format!("call_{i}"),"id":format!("fc_{i}")}));
            }
        }
        "command"|"pair"|"withdraw"=>{
            for i in 0..if case=="pair"{2}else{1}{
                out.push(json!({"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"fcprobe ok\"}","call_id":format!("call_{i}"),"id":format!("fc_{i}")}));
            }
        }
        "edit"=>out.push(json!({"type":"function_call","name":"exec_command","arguments":json!({"cmd":"apply_patch <<'PATCH'\n*** Begin Patch\n*** Add File: trial.txt\n+trial\n*** End Patch\nPATCH"}).to_string(),"call_id":"call_0","id":"fc_0"})),
        "question"=>out.push(json!({"type":"function_call","name":"request_user_input","arguments":json!({"questions":[{"id":"pick","header":"Pick","question":"Choose","options":[{"label":"A","description":"one"},{"label":"B","description":"two"}]}]}).to_string(),"call_id":"call_0","id":"fc_0"})),
        _=>out.push(json!({"type":"message","id":"m1","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Test finished."}]})),
    }
    for (i, item) in out.iter().enumerate() {
        let mut start = item.clone();
        if item["type"] == "message" {
            start["content"] = json!([]);
        }
        events.push(json!({"type":"response.output_item.added","item":start,"output_index":i}));
        if item["type"] == "message" {
            events.push(json!({"type":"response.output_text.delta","item_id":"m1","output_index":i,"content_index":0,"delta":"Test finished."}));
        }
        if case == "endless" {
            return events;
        }
        events.push(json!({"type":"response.output_item.done","item":item,"output_index":i}));
    }
    events.push(json!({"type":"response.completed","response":{"id":"response1","status":"completed","output":out,"usage":{"input_tokens":1,"output_tokens":2,"total_tokens":3}}}));
    events
}

fn codex_trial(case: &'static str, mode: &str, rules: bool, label: &str) -> usize {
    let lab = Lab::new(case);
    let mut p = lab.codex(rules);
    let task = p.init(&lab, mode, None);
    let mut params =
        json!({"threadId":task["id"],"input":[{"type":"text","text":"test","text_elements":[]}]});
    if case == "question" {
        params["collaborationMode"] = json!({"mode":"plan","settings":{"model":"gpt-5.1-codex","reasoning_effort":null,"developer_instructions":null}});
    }
    p.send(json!({"method":"turn/start","id":3,"params":params}));
    let mut asks = 0;
    let mut late = None;
    loop {
        let v = p.read();
        if let Some(method) = v["method"].as_str() {
            if !v["id"].is_null() {
                asks += 1;
                if case == "withdraw" {
                    late = Some(v["id"].clone());
                    p.send(json!({"method":"turn/interrupt","id":4,"params":{"threadId":task["id"],"turnId":v["params"]["turnId"]}}));
                } else if method == "item/tool/requestUserInput" {
                    p.send(json!({"id":v["id"],"result":{"answers":{"pick":{"answers":["A"]}}}}));
                } else {
                    p.send(json!({"id":v["id"],"result":{"decision":"decline"}}));
                }
            }
            if matches!(method, "serverRequest/resolved" | "turn/completed")
                && let Some(id) = late.take()
            {
                p.send(json!({"id":id,"result":{"decision":"decline"}}));
            }
            if case == "endless" && method == "item/agentMessage/delta" {
                let now = Instant::now();
                p.child.stdin.take();
                while now.elapsed() < Duration::from_secs(6)
                    && p.child.try_wait().unwrap().is_none()
                {
                    thread::sleep(Duration::from_millis(20));
                }
                eprintln!(
                    "Codex closed={} after {:?}",
                    p.child.try_wait().unwrap().is_some(),
                    now.elapsed()
                );
                p.save(&lab, &format!("codex-{label}"));
                drop(p);
                let mut resumed = lab.codex(false);
                let old = resumed.init(&lab, mode, task["id"].as_str());
                eprintln!(
                    "Codex resumed partial text={}, turns={}",
                    old["turns"].to_string().contains("Test finished."),
                    old["turns"].as_array().map_or(0, Vec::len)
                );
                return asks;
            }
            if method == "turn/completed" {
                assert_ne!(case, "endless", "the stream ended before stdin closed");
                if v["params"]["turn"]["status"] == "failed" {
                    let why = v["params"]["turn"]["error"]["message"]
                        .as_str()
                        .unwrap_or_default();
                    eprintln!(
                        "case={case}, requests={asks}, transport_failure={}, rate_limited={}",
                        why.contains("error sending request"),
                        why.contains("429")
                    );
                }
                assert_eq!(
                    v["params"]["turn"]["status"] == "completed",
                    !matches!(case, "limit" | "cut" | "withdraw")
                );
                if case == "withdraw" {
                    p.send(json!({"id":5,"method":"thread/read","params":{"threadId":task["id"],"includeTurns":true}}));
                    let result = p.reply(5);
                    assert!(result["thread"]["turns"][0]["status"] == "interrupted");
                }
                eprintln!(
                    "Codex {label} requests={asks} completed={}",
                    v["params"]["turn"]["status"] == "completed"
                );
                break;
            }
        }
    }
    p.save(&lab, &format!("codex-{label}"));
    asks
}

#[test]
#[ignore = "requires the installed Codex CLI and a private scratch directory outside HOME"]
fn codex_checks_the_rule_file() {
    for (mode, rules, label) in [
        ("danger-full-access", false, "plain"),
        ("danger-full-access", true, "command"),
        ("read-only", false, "read"),
        ("read-only", true, "read-rules"),
    ] {
        assert_eq!(
            codex_trial("command", mode, rules, label),
            usize::from(rules)
        );
    }
}
#[test]
#[ignore = "requires the installed Codex CLI and a private scratch directory outside HOME"]
fn codex_streams_written_turns() {
    for case in ["text", "edit", "pair", "question", "limit", "cut"] {
        let expected = match case {
            "edit" | "question" | "withdraw" => 1,
            "pair" => 2,
            _ => 0,
        };
        assert_eq!(codex_trial(case, "read-only", true, case), expected);
    }
}

#[test]
#[ignore = "requires the installed Codex CLI and a private scratch directory outside HOME"]
fn codex_interrupts_and_resumes() {
    for case in ["withdraw", "endless"] {
        let expected = match case {
            "edit" | "question" | "withdraw" => 1,
            "pair" => 2,
            _ => 0,
        };
        assert_eq!(codex_trial(case, "read-only", true, case), expected);
    }
}

fn messages(case: &str, n: usize) -> Vec<Value> {
    let mut events = vec![
        json!({"type":"message_start","message":{"id":format!("msg_{n}"),"type":"message","role":"assistant","model":"claude-sonnet-5-6","content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":0}}}),
    ];
    if case == "cut" {
        return events;
    }
    let tool = match case {
        "command" | "pair" | "wait" | "withdraw" => {
            Some(("Bash", json!({"command":"printf trial"})))
        }
        "edit" => Some((
            "Write",
            json!({"file_path":"trial.txt","content":"trial\n"}),
        )),
        "question" => Some((
            "AskUserQuestion",
            json!({"questions":[{"question":"Choose one","header":"Pick","options":[{"label":"A","description":"one"},{"label":"B","description":"two"}],"multiSelect":false}]}),
        )),
        "plan" => Some(("ExitPlanMode", json!({}))),
        _ => None,
    };
    let tools = if case == "tools" {
        calls().map(Some).to_vec()
    } else {
        vec![tool.clone(); if case == "pair" { 2 } else { 1 }]
    };
    for (i, tool) in tools.iter().enumerate() {
        let (block, delta) = match tool {
            Some((name, input)) => (
                json!({"type":"tool_use","id":format!("toolu_{i}"),"name":name,"input":{}}),
                json!({"type":"input_json_delta","partial_json":input.to_string()}),
            ),
            None => (
                json!({"type":"text","text":""}),
                json!({"type":"text_delta","text":"Test finished."}),
            ),
        };
        events.push(json!({"type":"content_block_start","index":i,"content_block":block}));
        events.push(json!({"type":"content_block_delta","index":i,"delta":delta}));
        if case == "endless" {
            return events;
        }
        events.push(json!({"type":"content_block_stop","index":i}));
    }
    let reason = if tools[0].is_some() {
        "tool_use"
    } else {
        "end_turn"
    };
    events.push(json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":2}}));
    events.push(json!({"type":"message_stop"}));
    events
}
impl Lab {
    fn claude(&self, resume: bool) -> Process {
        let exe = PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/bin/claude");
        let mut cmd = self.command(&exe);
        cmd.args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
            "--replay-user-messages",
            "--permission-mode",
            "default",
            "--strict-mcp-config",
            "--model",
            "claude-sonnet-5-6",
            if resume { "--resume" } else { "--session-id" },
            "6512bd43-0201-4bc6-a54b-8e7ac36acde4",
        ])
        .env(
            "ANTHROPIC_BASE_URL",
            format!("http://127.0.0.1:{}", self.port),
        )
        .env("ANTHROPIC_API_KEY", "none")
        .env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "true")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_MAX_RETRIES", "0");
        if self.case == "tools" {
            cmd.arg("--mcp-config").arg(
                json!({"mcpServers":{
                    "screen":self.server_config("click"),"other":self.server_config("probe")
                }})
                .to_string(),
            );
        }
        let mut p = Process::new(&mut cmd);
        p.send(json!({"type":"control_request","request_id":"init","request":{"subtype":"initialize","hooks":{"PreToolUse":[{"hookCallbackIds":["check"],"onFailure":"block"}]}}}));
        loop {
            let v = p.read();
            if v["type"] == "control_response" {
                assert!(v["response"]["subtype"] == "success");
                assert!(v["response"]["response"]["hooks_applied"] == true);
                break;
            }
        }
        p
    }
}
fn claude_trial(case: &'static str) -> usize {
    let lab = Lab::new(case);
    if matches!(case, "command" | "wait") {
        fs::create_dir(lab.root.join("project/.claude")).unwrap();
        fs::write(
            lab.root.join("project/.claude/settings.json"),
            r#"{"permissions":{"allow":["Bash(printf trial)"]}}"#,
        )
        .unwrap();
    }
    let mut p = lab.claude(false);
    if case == "plan" {
        p.send(json!({"type":"control_request","request_id":"plan","request":{"subtype":"set_permission_mode","mode":"plan"}}));
    }
    p.send(json!({"type":"user","message":{"role":"user","content":"test"},"parent_tool_use_id":null,"uuid":"af0f775e-609f-4ffb-96b3-6f9c922bcb14"}));
    let mut asks = 0;
    let mut hooks = 0;
    loop {
        let v = p.read();
        match v["type"].as_str() {
            Some("control_request") => {
                let r = &v["request"];
                let response = match r["subtype"].as_str() {
                    Some("hook_callback") => {
                        hooks += 1;
                        json!({"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"ask"}})
                    }
                    Some("can_use_tool") => {
                        asks += 1;
                        if case == "wait" {
                            let start = Instant::now();
                            while start.elapsed() < Duration::from_secs(180) {
                                if let Ok(v) = p.rx.recv_timeout(Duration::from_secs(1)) {
                                    assert!(
                                        v["type"] != "result"
                                            && v["type"] != "control_cancel_request"
                                    );
                                }
                            }
                        }
                        if case == "withdraw" {
                            p.send(json!({"type":"control_request","request_id":"stop","request":{"subtype":"interrupt"}}));
                            continue;
                        }
                        if case == "question" {
                            let mut input = r["input"].clone();
                            input["answers"] = json!({"Choose one":"A"});
                            json!({"behavior":"allow","updatedInput":input,"toolUseID":r["tool_use_id"]})
                        } else {
                            json!({"behavior":"deny","message":"Not allowed","toolUseID":r["tool_use_id"],"interrupt":false})
                        }
                    }
                    _ => panic!("unexpected control request"),
                };
                p.send(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":response}}));
            }
            Some("control_cancel_request") if case == "withdraw" => {
                p.send(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":{"behavior":"deny","message":"Late","toolUseID":"toolu_0"}}}));
            }
            Some("stream_event")
                if case == "endless" && v["event"]["type"] == "content_block_delta" =>
            {
                let start = Instant::now();
                p.child.stdin.take();
                while start.elapsed() < Duration::from_secs(6)
                    && p.child.try_wait().unwrap().is_none()
                {
                    thread::sleep(Duration::from_millis(20));
                }
                eprintln!(
                    "Claude closed={} after {:?}",
                    p.child.try_wait().unwrap().is_some(),
                    start.elapsed()
                );
                p.save(&lab, "claude-endless");
                drop(p);
                let mut resumed = lab.claude(true);
                resumed.send(json!({"type":"user","message":{"role":"user","content":"resume"},"parent_tool_use_id":null,"uuid":"e4219ad7-7dd0-4a53-97d5-86ab28ea3164"}));
                loop {
                    let v = resumed.read();
                    if v["type"] == "result" {
                        break;
                    }
                }
                eprintln!(
                    "Claude initialized on resume, replayed messages={}",
                    resumed
                        .lines
                        .iter()
                        .filter(|row| row["receive"]["type"] == "assistant"
                            && row["receive"]["isReplay"] == true)
                        .count()
                );
                return asks;
            }
            Some("result") => {
                assert_ne!(case, "endless", "the stream ended before stdin closed");
                assert_eq!(
                    v["is_error"] == true,
                    matches!(case, "limit" | "cut" | "withdraw")
                );
                eprintln!(
                    "Claude {case} hooks={hooks} requests={asks} success={}",
                    v["subtype"] == "success" && v["is_error"] != true
                );
                break;
            }
            _ => {}
        }
    }
    p.save(&lab, &format!("claude-{case}"));
    asks
}
#[test]
#[ignore = "requires the installed Claude CLI and a private scratch directory outside HOME"]
fn claude_checks_the_project_allow_rule() {
    assert_eq!(claude_trial("command"), 1);
}
#[test]
#[ignore = "requires the installed Claude CLI and a private scratch directory outside HOME"]
fn claude_streams_written_turns() {
    for case in [
        "text", "edit", "pair", "question", "plan", "withdraw", "limit", "cut", "endless",
    ] {
        let expected = match case {
            "edit" | "question" | "withdraw" | "plan" => 1,
            "pair" => 2,
            _ => 0,
        };
        assert_eq!(claude_trial(case), expected);
    }
}
#[test]
#[ignore = "uses the isolated Claude CLI and waits three minutes"]
fn claude_waits_for_the_person() {
    assert_eq!(claude_trial("wait"), 1);
}

fn calls() -> [(&'static str, Value); 4] {
    [
        ("mcp__screen__click", json!({"x":1,"y":2})),
        ("mcp__screen__click", json!({"x":3,"y":4})),
        ("mcp__screen__click", json!({"x":5,"y":6})),
        ("mcp__other__probe", json!({})),
    ]
}

// An isolated stdio server records actual invocations, including duplicates.
const SERVER: &str = r#"
require 'json'
STDOUT.sync = true
tool, log = ARGV
STDIN.each_line do |line|
  req = JSON.parse(line)
  next unless req.key?('id')
  result = case req['method']
  when 'initialize'
    {protocolVersion:req['params']['protocolVersion'], capabilities:{tools:{}}, serverInfo:{name:tool,version:'1'}}
  when 'tools/list'
    props = tool == 'click' ? {x:{type:'integer'},y:{type:'integer'}} : {}
    {tools:[{name:tool, description:'Local probe',inputSchema:{type:'object',properties:props}}]}
  when 'tools/call'
    abort unless req['params']['name'] == tool
    File.open(log,'a') { |f| f.write(tool + "\n") }
    {content:[{type:'text',text:'done'}]}
  else
    {}
  end
  puts JSON.generate({jsonrpc:'2.0',id:req['id'],result:result})
end
"#;

impl Lab {
    fn tools() -> Self {
        let lab = Self::new("tools");
        fs::write(lab.root.join("server.rb"), SERVER).unwrap();
        lab
    }
    fn server_config(&self, tool: &str) -> Value {
        json!({"command":"/usr/bin/ruby","args":[self.root.join("server.rb"),tool,self.root.join("calls")]})
    }
    fn check_calls(&self, talk: &firecrab_desktop::ai::Talk) {
        use firecrab_desktop::ai::Item;
        let items = &talk.shown().items;
        assert_eq!(
            items
                .iter()
                .filter(|item| matches!(item, Item::Step(_)))
                .count(),
            4
        );
        assert!(!items.iter().any(|item| matches!(item, Item::Ask(_))));
        let log = fs::read_to_string(self.root.join("calls")).unwrap_or_default();
        let mut names = log.lines().collect::<Vec<_>>();
        names.sort();
        assert_eq!(names, ["click", "click", "click", "probe"]);
    }
}

#[test]
#[ignore = "requires the installed Codex CLI and private scratch outside HOME"]
fn codex_runs_four_tools_without_a_permission_card() {
    use firecrab_desktop::ai::*;
    let lab = Lab::tools();
    let mut process = lab.codex(false);
    let cwd = lab.root.join("project");
    let mut driver = codex::Codex::new(Rights::default(), cwd.to_str().unwrap(), None);
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    process.send(codex::initialize());
    for order in talk.say("test") {
        driver.order(order);
    }
    loop {
        let v = process.read();
        let out = driver.line(&v);
        for mut line in out.send {
            if line["method"] == "thread/start" {
                let servers = &mut line["params"]["config"]["mcp_servers"];
                let config = lab.server_config("click");
                servers["screen"]["command"] = config["command"].clone();
                servers["screen"]["args"] = config["args"].clone();
                servers["other"] = lab.server_config("probe");
            }
            process.send(line);
        }
        for event in out.events {
            assert!(!matches!(
                event,
                Event::Asks { .. } | Event::Interaction { .. }
            ));
            for order in talk.on(event, std::time::SystemTime::UNIX_EPOCH) {
                for line in driver.order(order).send {
                    process.send(line);
                }
            }
        }
        if !talk.shown().phase.running() {
            break;
        }
    }
    lab.check_calls(&talk);
}

#[test]
#[ignore = "requires the installed Claude CLI and private scratch outside HOME"]
fn claude_runs_four_tools_without_a_permission_card() {
    use firecrab_desktop::ai::*;
    let lab = Lab::tools();
    let mut process = lab.claude(false);
    let mut driver = claude::Claude::new("trial".into(), Rights::default());
    let mut talk = Talk::new(Provider::Claude, Rights::default());
    driver.line(&process.lines.last().unwrap()["receive"]);
    for order in talk.say("test") {
        for line in driver.order(order).send {
            process.send(line);
        }
    }
    while talk.shown().phase.running() {
        let out = driver.line(&process.read());
        for line in out.send {
            process.send(line);
        }
        for event in out.events {
            for order in talk.on(event, std::time::SystemTime::UNIX_EPOCH) {
                for line in driver.order(order).send {
                    process.send(line);
                }
            }
        }
    }
    lab.check_calls(&talk);
}
