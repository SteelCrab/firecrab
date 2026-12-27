use firecrab_desktop::ai::*;
use serde_json::{Value, json};
use std::time::SystemTime;

fn replay(case: &str) -> Talk {
    let mut driver = claude::Claude::new("session".into(), Rights::default());
    let mut talk = Talk::new(Provider::Claude, Rights::default());
    for order in talk.say("test") {
        driver.order(order);
    }
    for line in std::fs::read_to_string(format!("tests/ai/lines/claude-{case}.jsonl"))
        .unwrap()
        .lines()
    {
        let row: Value = serde_json::from_str(line).unwrap();
        if let Some(v) = row.get("receive") {
            let out = driver.line(v);
            if v["request"]["input"]["tool_name"] == "ExitPlanMode" {
                assert_eq!(out.send[0]["response"]["response"], json!({}));
            } else if v["request"]["subtype"] == "hook_callback" {
                assert_eq!(
                    out.send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
                    "ask"
                );
            }
            for event in out.events {
                talk.on(event, SystemTime::UNIX_EPOCH);
            }
        } else if !row["send"]["response"]["response"]["behavior"].is_null() {
            let id = row["send"]["response"]["request_id"].as_str().unwrap();
            let choice = if case == "question" {
                Choice::Told(vec![("Choose one".into(), vec!["A".into()])])
            } else {
                Choice::No
            };
            if case == "withdraw" {
                assert!(talk.answer(id, choice).is_empty());
                continue;
            }
            let order = talk.answer(id, choice).pop().unwrap();
            let out = driver.order(order);
            let answer = &out.send[0]["response"]["response"];
            let want = &row["send"]["response"]["response"];
            assert!(answer["toolUseID"] == want["toolUseID"]);
            assert!(answer["behavior"] == want["behavior"]);
            assert!(answer["updatedInput"] == want["updatedInput"]);
        }
    }
    talk
}
#[test]
fn claude_replays_messages_and_does_not_treat_error_results_as_success() {
    for case in [
        "command", "pair", "text", "question", "edit", "plan", "limit", "cut", "withdraw",
        "endless", "wait",
    ] {
        let t = replay(case);
        let s = t.shown();
        if matches!(case, "limit" | "cut" | "withdraw") {
            assert!(matches!(s.phase, Phase::Ended(EndOf::Failed(_))));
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
fn holding_overrides_auto_approval_and_cancellation_discards_the_reply() {
    let mut driver = claude::Claude::new("id".into(), Preset::All.rights());
    driver.control(Preset::All.rights(), Holder::Person);
    let hook = json!({"type":"control_request","request_id":"a","request":{"subtype":"hook_callback","input":{"tool_name":"Bash","tool_input":{"command":"echo ok"}}}});
    assert_eq!(
        driver.line(&hook).send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
        "ask"
    );
    let ask = json!({"type":"control_request","request_id":"b","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"echo ok"},"default_to_no":true}});
    assert!(matches!(
        driver.line(&ask).events.as_slice(),
        [Event::Interaction { .. }]
    ));
    driver.line(&json!({"type":"control_cancel_request","request_id":"b"}));
    assert!(
        driver
            .order(Order::Answer {
                id: "b".into(),
                choice: Choice::Once
            })
            .send
            .is_empty()
    );
}

#[test]
fn a_hook_after_the_result_cannot_approve_work_for_the_old_turn() {
    let mut driver = claude::Claude::new("id".into(), Preset::All.rights());
    driver.line(&json!({"type":"system","subtype":"init"}));
    driver.line(&json!({"type":"result","subtype":"success","is_error":false}));
    let late = json!({"type":"control_request","request_id":"late","request":{"subtype":"hook_callback","input":{"tool_name":"Bash","tool_input":{"command":"ls"}}}});
    assert_eq!(
        driver.line(&late).send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
    assert!(driver.line(&late).send.is_empty());
    let ask = json!({"type":"control_request","request_id":"a","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"b"}});
    assert_eq!(
        driver.line(&ask).send[0]["response"]["response"]["behavior"],
        "deny"
    );
}

#[test]
fn claude_checks_the_next_step_against_the_latest_table() {
    let mut d = claude::Claude::new("id".into(), Preset::All.rights());
    for (n, (rights, decision)) in [
        (Preset::All, "allow"),
        (Preset::LookOnly, "deny"),
        (Preset::Ask, "ask"),
    ]
    .into_iter()
    .enumerate()
    {
        d.control(rights.rights(), Holder::Agent);
        let hook = json!({"type":"control_request","request_id":n.to_string(),"request":{"subtype":"hook_callback","input":{"tool_name":"Bash","tool_input":{"command":"ls"}}}});
        assert_eq!(
            d.line(&hook).send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
            decision
        );
    }
}

#[test]
fn internal_tools_use_claudes_default_and_todos_become_a_plan() {
    let mut d = claude::Claude::new("id".into(), Rights::default());
    for name in [
        "TodoWrite",
        "Task",
        "Agent",
        "Skill",
        "ExitPlanMode",
        "ToolSearch",
        "EnterPlanMode",
        "LSP",
    ] {
        let hook = json!({"type":"control_request","request_id":name,"request":{"subtype":"hook_callback","input":{"tool_name":name}}});
        assert_eq!(d.line(&hook).send[0]["response"]["response"], json!({}));
    }
    let todo = json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"TodoWrite","input":{"todos":[{"content":"one","status":"completed"},{"content":"two","status":"in_progress"},{"content":"three","status":"pending"}]}}]}});
    assert!(
        matches!(d.line(&todo).events.as_slice(),[Event::Plan(lines)] if lines.iter().map(|l|l.state).collect::<Vec<_>>()==[StepState::Done,StepState::Running,StepState::Waiting])
    );
    d.control(Preset::All.rights(), Holder::Person);
    let hook = json!({"type":"control_request","request_id":"held","request":{"subtype":"hook_callback","input":{"tool_name":"Task"}}});
    assert_eq!(
        d.line(&hook).send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
        "ask"
    );
}

#[test]
fn a_late_stop_cannot_interrupt_claudes_next_turn() {
    let mut d = claude::Claude::new("id".into(), Rights::default());
    let end = json!({"type":"result","subtype":"success"});
    d.line(&end);
    assert!(d.order(Order::Stop).send.is_empty());
    assert_eq!(
        d.order(Order::Add {
            text: "later".into()
        })
        .events,
        [Event::Deferred("later".into())]
    );
    d.line(&json!({"type":"system","subtype":"init"}));
    assert!(d.line(&end).events.contains(&Event::End(EndOf::Done)));
}
