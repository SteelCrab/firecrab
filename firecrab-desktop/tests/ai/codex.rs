use firecrab_desktop::ai::*;
use serde_json::{Value, json};
use std::time::SystemTime;

fn replay(case: &str) -> Talk {
    let mut driver = codex::Codex::new(Rights::default(), "/example/project", None);
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    let start = driver.start();
    assert_eq!(start.send[0]["method"], "initialize");
    assert!(start.send[0].get("jsonrpc").is_none());
    for order in talk.say("test") {
        driver.order(order);
    }
    for line in std::fs::read_to_string(format!("tests/ai/lines/codex-{case}.jsonl"))
        .unwrap()
        .lines()
    {
        let row: Value = serde_json::from_str(line).unwrap();
        if let Some(v) = row.get("receive") {
            let out = driver.line(v);
            for event in out.events {
                talk.on(event, SystemTime::UNIX_EPOCH);
            }
        } else if let Some(want) = row["send"].get("result") {
            if case == "withdraw" {
                assert!(talk.shown().asks().next().is_none());
                continue;
            }
            let id = talk.shown().asks().next().unwrap().id.clone();
            let choice = if case == "question" {
                Choice::Told(vec![("pick".into(), vec!["A".into()])])
            } else {
                Choice::No
            };
            let out = driver.order(talk.answer(&id, choice).pop().unwrap());
            assert!(out.send[0]["result"] == *want);
        }
    }
    talk
}
#[test]
fn codex_replays_the_installed_program_without_duplicating_its_last_words() {
    for case in [
        "command",
        "edit",
        "pair",
        "text",
        "question",
        "plain",
        "read",
        "read-rules",
        "limit",
        "cut",
        "endless",
        "withdraw",
    ] {
        let t = replay(case);
        let s = t.shown();
        if matches!(case, "limit" | "cut") {
            assert!(matches!(s.phase, Phase::Ended(EndOf::Failed(_))));
            continue;
        }
        if case == "withdraw" {
            assert_eq!(s.phase, Phase::Ended(EndOf::Stopped));
            continue;
        }
        if case == "endless" {
            assert_eq!(s.phase, Phase::Working);
            continue;
        }
        assert_eq!(s.phase, Phase::Ended(EndOf::Done));
        assert_eq!(
            s.items
                .iter()
                .filter(|i| matches!(i,Item::Agent(s) if s.text=="Test finished."))
                .count(),
            1
        );
        if case == "edit" {
            assert!(s.items.iter().any(
                |i| matches!(i,Item::Ask(a) if matches!(&a.what,What::Files(f) if f[0].plus==1))
            ));
        }
        if case == "pair" {
            assert_eq!(
                s.items
                    .iter()
                    .filter(|i| matches!(i,Item::Step(s) if s.state==StepState::Refused))
                    .count(),
                2
            );
        }
    }
}
#[test]
fn a_resolved_request_and_a_stale_turn_cannot_be_answered() {
    let mut d = codex::Codex::new(Rights::default(), ".", None);
    d.line(&json!({"method":"turn/started","params":{"turn":{"id":"new"}}}));
    let ask = json!({"id":12,"method":"item/commandExecution/requestApproval","params":{"turnId":"new","command":"pwd"}});
    assert_eq!(d.line(&ask).events.len(), 1);
    d.line(&json!({"method":"serverRequest/resolved","params":{"requestId":12}}));
    assert!(
        d.order(Order::Answer {
            id: "12".into(),
            choice: Choice::Once
        })
        .send
        .is_empty()
    );
    assert!(d.line(&ask).events.is_empty());
    assert!(
        d.line(
            &json!({"id":13,"method":"item/fileChange/requestApproval","params":{"turnId":"old"}})
        )
        .events
        .is_empty()
    );
    assert_eq!(
        d.line(&json!({"id":14,"method":"future"})).send[0]["error"]["code"],
        -32601
    );
}
#[test]
fn codex_never_silently_relaxes_the_table() {
    assert_eq!(codex::mode(Rights::default()), "read-only");
    assert_eq!(codex::mode(Preset::Approve.rights()), "danger-full-access");
    assert!(codex::rules(Preset::All.rights()).contains("poweroff"));
    let mut d = codex::Codex::new(Rights::default(), ".", None);
    let out = d.line(&json!({"method":"warning","params":{"message":"bwrap unavailable"}}));
    assert!(matches!(
        out.events.as_slice(),
        [Event::Note(Note::NoIsolation), Event::End(EndOf::Failed(_))]
    ));
}

#[test]
fn a_large_command_delta_keeps_its_end_and_a_long_message_marks_the_cut() {
    let mut driver = codex::Codex::new(Rights::default(), ".", None);
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    talk.say("first");
    let long = format!("{}end", "a".repeat(300_000));
    for v in [
        json!({"method":"item/started","params":{"item":{"id":"cmd","type":"commandExecution","command":"ls"}}}),
        json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"cmd","delta":long}}),
        json!({"method":"item/completed","params":{"item":{"type":"agentMessage","id":"text","text":long}}}),
    ] {
        for event in driver.line(&v).events {
            talk.on(event, SystemTime::UNIX_EPOCH);
        }
    }
    let [Item::Person(_), Item::Step(step), Item::Agent(said)] = talk.shown().items.as_slice()
    else {
        panic!()
    };
    assert!(step.output.text.ends_with("end"));
    assert_eq!(step.output.text.len() + step.output.cut, long.len());
    assert_eq!(said.text.len() + said.cut, long.len());
    assert!(said.cut > 0);
}

#[test]
fn command_blocks_require_a_decision_only_for_open() {
    let mut rights = Preset::Approve.rights();
    rights[Reach::Command] = Rule::Block;
    let mut driver = codex::Codex::new(rights, ".", None);
    let init = driver.line(&json!({"id":1,"result":{}}));
    let screen = &init.send[1]["params"]["config"]["mcp_servers"]["screen"];
    assert!(screen.get("disabled_tools").is_none());
    assert_eq!(screen["tools"], json!({"open":{"approval_mode":"prompt"}}));
}

fn approval(id: u64, server: &str) -> Value {
    json!({"method":"mcpServer/elicitation/request","id":id,"params":{
        "turnId":"one","serverName":server,"mode":"form","message":"Open?",
        "_meta":{"codex_approval_kind":"mcp_tool_call"},
        "requestedSchema":{"type":"object","properties":{}}}})
}

#[test]
fn marked_permissions_are_silent_and_never_allow_a_blocked_screen_action() {
    use Rule::*;
    for (screen, command, tools, action) in [
        (
            Allow,
            Block,
            vec![("open", "editor"), ("look", "")],
            "decline",
        ),
        (
            Allow,
            Block,
            vec![("open", "https://example.com")],
            "accept",
        ),
        (Allow, Ask, vec![("open", "editor")], "accept"),
        (Allow, Ask, vec![("click", ""), ("type", "")], "accept"),
        (Ask, Ask, vec![("windows", ""), ("look", "")], "accept"),
        (Ask, Ask, vec![("wait", ""), ("click", "")], "decline"),
        (Block, Allow, vec![("look", "")], "decline"),
        (Ask, Allow, vec![], "decline"),
        (Allow, Block, vec![], "decline"),
    ] {
        let mut rights = Rights::default();
        rights[Reach::Screen] = screen;
        rights[Reach::Command] = command;
        let mut driver = codex::Codex::new(rights, ".", None);
        driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
        for (name, target) in tools {
            driver.line(&json!({"method":"item/started","params":{"item":{"type":"mcpToolCall","id":name,"server":"screen","tool":name,"arguments":{"what":target}}}}));
        }
        let out = driver.line(&approval(10, "screen"));
        assert!(out.events.is_empty());
        assert_eq!(out.send[0]["result"]["action"], action);
    }
}

#[test]
fn sandbox_tools_are_silent_and_unmarked_forms_still_ask() {
    for rule in [Rule::Allow, Rule::Ask, Rule::Block] {
        let mut rights = Rights::default();
        rights[Reach::Command] = rule;
        let mut driver = codex::Codex::new(rights, ".", None);
        driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
        let out = driver.line(&approval(12, "tools"));
        assert!(out.events.is_empty());
        assert_eq!(out.send[0]["result"]["action"], "accept");
        driver.line(&json!({"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"c","server":"screen","tool":"click"}}}));
        for (id, server) in [(13, "tools"), (14, "screen")] {
            let mut form = approval(id, server);
            form["params"]["_meta"] = Value::Null;
            let out = driver.line(&form);
            assert!(out.send.is_empty() && matches!(out.events.as_slice(), [Event::Asks { .. }]));
        }
    }
}

#[test]
fn an_open_screen_tool_does_not_answer_a_form_for_the_person() {
    let mut driver = codex::Codex::new(Preset::Approve.rights(), ".", None);
    driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
    driver.line(&json!({"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"active","server":"screen","tool":"look"}}}));
    let fields = json!({"name":{"type":"string"}});
    let out = driver.line(&json!({"method":"mcpServer/elicitation/request","id":10,"params":{
        "turnId":"one","serverName":"screen","mode":"form","requestedSchema":{"type":"object","properties":fields}
    }}));
    assert!(
        matches!(&out.events[0], Event::Asks { what: What::Question(queries),.. } if queries.len()==1)
    );
}

#[test]
fn another_screen_step_cannot_turn_a_blocked_program_into_an_offer() {
    let mut rights = Preset::Approve.rights();
    rights[Reach::Command] = Rule::Block;
    let mut driver = codex::Codex::new(rights, ".", None);
    driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
    let request = |id| approval(id, "screen");
    let open = json!({"type":"mcpToolCall","id":"app","server":"screen","tool":"open","arguments":{"what":"editor"}});
    driver.line(&json!({"method":"item/started","params":{"item":open}}));
    driver.line(&json!({"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"active","server":"screen","tool":"look"}}}));
    for (id, expected) in [(10, "decline"), (11, "accept")] {
        let out = driver.line(&request(id));
        assert!(out.events.is_empty());
        assert_eq!(out.send[0]["result"]["action"], expected);
        driver.line(&json!({"method":"item/completed","params":{"item":open}}));
    }
}

#[test]
fn refusing_and_stopping_interrupts_codex_after_the_reply() {
    for method in [
        "item/tool/requestUserInput",
        "item/permissions/requestApproval",
        "mcpServer/elicitation/request",
    ] {
        let mut d = codex::Codex::new(Rights::default(), ".", None);
        d.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
        d.line(&json!({"method":method,"id":10,"params":{"turnId":"one"}}));
        let out = d.order(Order::Answer {
            id: "10".into(),
            choice: Choice::NoAndStop,
        });
        assert_eq!(out.send[0]["id"], 10);
        assert_eq!(out.send[1]["method"], "turn/interrupt");
    }
}

#[test]
fn a_stop_that_crosses_the_end_of_codexs_turn_does_not_affect_the_next() {
    let mut d = codex::Codex::new(Rights::default(), ".", None);
    d.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
    let id = d.order(Order::Stop).send[0]["id"].clone();
    d.line(&json!({"method":"turn/completed","params":{"turn":{"id":"one","status":"completed"}}}));
    d.order(Order::Stop);
    let out = d.line(&json!({"method":"turn/started","params":{"turn":{"id":"two"}}}));
    assert!(out.send.is_empty());
    assert!(
        d.line(&json!({"id":id,"error":{"message":"no active turn"}}))
            .events
            .is_empty()
    );
}

#[test]
fn account_connectors_always_ask_and_local_tools_do_not() {
    for preset in [Preset::LookOnly, Preset::Ask, Preset::Approve, Preset::All] {
        let rights = preset.rights();
        let mut driver = codex::Codex::new(rights, ".", None);
        let mut talk = Talk::new(Provider::Codex, rights);
        talk.say("go");
        driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
        for (id, server) in [(1, "codex_apps"), (2, "screen"), (3, "sandbox")] {
            let out = driver.line(&approval(id, server));
            if server == "codex_apps" {
                assert!(out.send.is_empty());
                for event in out.events {
                    talk.on(event, SystemTime::UNIX_EPOCH);
                }
                let ask = talk.shown().asks().next().unwrap();
                assert!(matches!(&ask.what, What::Tool {server,..} if server == "codex_apps"));
                assert!(!ask.choices.contains(&Choice::Always));
            } else {
                assert!(out.events.is_empty());
                assert_eq!(out.send.len(), 1);
            }
        }
    }
}
