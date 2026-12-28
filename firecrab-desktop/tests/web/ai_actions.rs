use super::*;

fn chat(page: &Page, task: Value) -> Answer {
    page.send("POST /api/chat", &page.headers(), &task.to_string())
}

fn sample() -> Page {
    let page = Page::new(Mock::interactive());
    page.ready();
    page
}

fn asking(page: &Page) -> (Value, Value) {
    let view = page.wait(|s| {
        s["ai"]["vms"]["1"]["heads"]
            .as_array()
            .is_some_and(|heads| heads.iter().any(|h| h["questions"][0]["id"].is_string()))
    });
    let head = view["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["questions"][0]["id"].is_string())
        .unwrap();
    (head["id"].clone(), head["questions"][0].clone())
}

#[test]
fn a_question_id_cannot_answer_another_occurrence_in_the_transcript() {
    let page = sample();
    let (id, ask) = asking(&page);
    let stale = json!({"op":"answer","chat":id,"ask":ask["id"],"key":999999,"choice":"No"});
    assert_eq!(chat(&page, stale).status, 409);
    assert_eq!(asking(&page).1["key"], ask["key"]);
}

#[test]
fn cancelling_a_login_keeps_the_other_providers_installation() {
    let page = sample();
    for (op, provider) in [
        ("prepare", "Claude"),
        ("login", "Codex"),
        ("cancel", "Codex"),
    ] {
        assert_eq!(
            chat(&page, json!({"op":op,"vm":"3","provider":provider})).status,
            200
        );
        if op == "prepare" {
            page.wait(|s| !s["ai"]["vms"]["3"]["agents"][1]["progress"][0].is_null());
        }
    }
    let view = page.get("/api/state").json();
    let agent = &view["state"]["ai"]["vms"]["3"]["agents"][1];
    assert!(agent["progress"].as_array().is_some_and(|a| !a.is_empty()));
}

#[test]
fn only_the_first_answer_to_the_visible_question_is_accepted() {
    let page = sample();
    let (id, ask) = asking(&page);
    let key = &ask["key"];
    let ask = ask["id"].clone();
    let answer = |ask: &Value, choice: Value| {
        chat(
            &page,
            json!({"op":"answer","chat":id,"ask":ask,"key":key,"choice":choice}),
        )
        .status
    };
    assert_eq!(answer(&json!("stale"), json!("Once")), 409);
    assert_eq!(answer(&ask, json!({"Told":[]})), 409);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| answer(&ask, json!("No")));
        let second = scope.spawn(|| answer(&ask, json!("Once")));
        let mut statuses = [first.join().unwrap(), second.join().unwrap()];
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 409]);
    });
    assert_eq!(answer(&ask, json!("Always")), 409);
    let snapshot = page.get("/api/state").json();
    let heads = snapshot["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap();
    let shown = heads.iter().find(|h| h["id"] == id).unwrap();
    assert!(shown["questions"].as_array().unwrap().is_empty());
}

#[test]
fn a_shifted_queue_cannot_remove_or_send_the_next_message() {
    let page = sample();
    let (id, _) = asking(&page);
    for text in ["first", "next"] {
        assert_eq!(
            chat(&page, json!({"op":"say","chat":id,"text":text})).status,
            200
        );
    }
    let change = |op: &str, expected: &str| {
        chat(
            &page,
            json!({"op":op,"chat":id,"index":0,"expected":expected}),
        )
        .status
    };
    assert_eq!(change("removeWaiting", "first"), 200);
    assert_eq!(change("removeWaiting", "first"), 409);
    assert_eq!(change("add", "first"), 409);
    assert_eq!(change("removeWaiting", "next"), 200);
}

#[test]
fn sending_after_a_stop_checks_the_first_message_again() {
    let page = sample();
    let (id, _) = asking(&page);
    for text in ["first", "next"] {
        assert_eq!(
            chat(&page, json!({"op":"say","chat":id,"text":text})).status,
            200
        );
    }
    assert_eq!(chat(&page, json!({"op":"stop","chat":id})).status, 200);
    page.wait(|s| {
        s["ai"]["vms"]["1"]["heads"]
            .as_array()
            .is_some_and(|heads| heads.iter().any(|h| h["id"] == id && h["unsent"] == true))
    });
    assert_eq!(
        chat(
            &page,
            json!({"op":"removeWaiting","chat":id,"index":0,"expected":"first"})
        )
        .status,
        200
    );
    let send = |expected| {
        chat(
            &page,
            json!({"op":"sendWaiting","chat":id,"expected":expected}),
        )
        .status
    };
    assert_eq!(send("first"), 409);
    assert_eq!(
        chat(&page, json!({"op":"sendWaiting","chat":id})).status,
        400
    );
    assert_eq!(send("next"), 200);
    assert_eq!(send("next"), 409);
}

#[test]
fn a_draft_for_a_stopped_sandbox_is_not_silently_started_elsewhere() {
    let page = sample();
    let start = |vm: &str, provider: &str, text: &str| {
        chat(
            &page,
            json!({"op":"start","vm":vm,"provider":provider,"folder":"/root","text":text}),
        )
    };
    assert_eq!(start("2", "Claude", "first").json()["needsOn"], true);
    assert_eq!(start("missing", "Claude", "first").status, 409);
    assert_eq!(start("1", "Grok", "first").status, 400);
    assert_eq!(start("1", "Codex", "   ").status, 400);
    let id = start("1", "Codex", "first").json()["chat"].clone();
    assert!(id.is_string());
    assert_eq!(
        chat(&page, json!({"op":"open","vm":"3","chat":id})).status,
        409
    );
    assert_eq!(
        chat(&page, json!({"op":"open","vm":"1","chat":id})).status,
        200
    );
}

#[test]
fn the_removed_give_back_operation_cannot_send_a_message() {
    let page = sample();
    assert_eq!(
        chat(&page, json!({"op":"giveBack","vm":"1","text":"first"})).status,
        400
    );
}

#[test]
fn one_right_can_change_without_replacing_the_rest_of_the_preset() {
    let page = sample();
    assert_eq!(
        chat(&page, json!({"op":"rights","vm":"1","preset":"Ask"})).status,
        200
    );
    assert_eq!(
        chat(
            &page,
            json!({"op":"rights","vm":"1","reach":"File","rule":"Block"})
        )
        .status,
        200
    );
    for task in [
        json!({"op":"rights","vm":"1","preset":"All","reach":"Port","rule":"Allow"}),
        json!({"op":"rights","vm":"1","reach":"File"}),
        json!({"op":"rights","vm":"1","preset":"All","other":true}),
    ] {
        assert_eq!(chat(&page, task).status, 400);
    }
    let view = page.get("/api/state").json();
    let rows = view["state"]["ai"]["vms"]["1"]["rights"]["rows"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let expected = if row["reach"] == "Screen" {
            assert_eq!(row["rules"][1]["label"], Words::EN.t("ai.rule.look"));
            "Allow"
        } else if row["reach"] == "File" {
            "Block"
        } else {
            "Ask"
        };
        assert_eq!(row["rule"], expected);
    }
}

#[test]
fn a_stale_stop_all_list_cannot_partly_stop_the_other_chats() {
    let page = sample();
    let (id, ask) = asking(&page);
    for ids in [json!([id, "NoSuchChatExists"]), json!([id, id])] {
        assert_eq!(chat(&page, json!({"op":"stopAll","chats":ids})).status, 409);
    }
    assert_eq!(
        chat(
            &page,
            json!({"op":"answer","chat":id,"ask":ask["id"],"key":ask["key"],"choice":"No"})
        )
        .status,
        200
    );
}

#[test]
fn token_counts_stay_in_the_chat_and_only_ready_accounts_have_limits() {
    let page = sample();
    let view = page.get("/api/state").json();
    let vms = &view["state"]["ai"]["vms"];
    for vm in vms.as_object().unwrap().values() {
        for agent in vm["agents"].as_array().unwrap() {
            let limits = agent["gauges"].as_array().unwrap();
            assert!(agent["state"] == "Ready" || limits.is_empty());
            assert!(limits.iter().all(|g| g["percent"].is_number()));
        }
    }
    assert!(vms["1"]["heads"].as_array().unwrap().iter().any(|head| {
        head["usage"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    }));
}

#[test]
fn a_permission_request_includes_its_waiting_step_for_the_work_view() {
    let page = sample();
    let (id, ask) = asking(&page);
    let view = page.get("/api/state").json();
    let head = view["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == id)
        .unwrap();
    let step = &head["questions"][0]["step"];
    assert_eq!(step["state"], "Waiting");
    assert_eq!(step["id"], ask["id"]);
    assert!(step["mono"].is_string());
}

#[test]
fn the_account_list_shows_only_available_models_and_reported_usage() {
    let page = sample();
    let view = page.get("/api/state").json();
    let vms = &view["state"]["ai"]["vms"];
    let agents = vms["1"]["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 18);
    assert!(
        agents[2..]
            .iter()
            .all(|a| a["models"].as_array().is_some_and(Vec::is_empty))
    );
    assert_eq!(agents[2]["name"], "Antigravity");
    assert_eq!(agents[9]["name"], "DeepSeek API");
    assert_eq!(agents[10]["extra"], true);
    for (agent, name) in agents.iter().zip(["Codex", "Claude"]) {
        assert_eq!(agent["provider"], name);
        assert_eq!(agent["state"], "Ready");
        assert!(agent["models"][0]["id"].is_string());
        assert_eq!(agent["models"][0]["standard"], true);
        assert!(
            agent["defaultModel"]
                .as_str()
                .unwrap()
                .ends_with(agent["models"][0]["name"].as_str().unwrap())
        );
        assert!(agent["install"]["version"].is_string());
        assert!(agent["install"]["size"].is_string());
        assert_eq!(agent["install"]["program"], name);
        let host = agent["install"]["host"].as_str().unwrap();
        assert!(!host.is_empty() && !host.contains('/'));
        assert!(agent["terms"].is_string());
    }
    assert!(
        agents[1]["gauges"]
            .as_array()
            .is_some_and(|all| !all.is_empty())
    );
    let off = &vms["2"]["agents"][0];
    assert_eq!(off["state"], "Off");
    assert!(off["models"].as_array().unwrap().is_empty());
    assert_eq!(vms["3"]["agents"][0]["state"], "NoLogin");
    assert_eq!(vms["3"]["agents"][1]["state"], "Missing");
}

#[test]
fn cancelling_sign_in_removes_the_address_from_all_tabs() {
    let page = sample();
    let task = |op| chat(&page, json!({"op":op,"vm":"3","provider":"Codex"}));
    assert_eq!(task("login").status, 200);
    let ready = page.wait(|s| s["ai"]["vms"]["3"]["agents"][0]["login"]["url"].is_string());
    let agents = &ready["state"]["ai"]["vms"];
    assert!(agents["1"]["agents"][0]["login"].is_null());
    assert!(agents["3"]["agents"][1]["login"].is_null());
    assert_eq!(task("cancel").status, 200);
    let view = page.get("/api/state").json();
    assert!(view["state"]["ai"]["vms"]["3"]["agents"][0]["login"].is_null());
    assert!(page.mock.asked().is_empty());
}

#[test]
fn a_stale_model_or_effort_uses_the_default_even_if_it_changes_while_sending() {
    let page = sample();
    let snapshot = page.get("/api/state").json();
    let offered = &snapshot["state"]["ai"]["vms"]["1"]["agents"][0]["models"][0];
    let start = |id: &Value, effort: &Value| {
        let page = sample();
        page.get("/api/state");
        chat(
            &page,
            json!({
                "op":"start","vm":"1","provider":"Codex","folder":"/root","text":"hello",
                "model":id,"effort":effort
            }),
        )
    };
    assert!(start(&json!("missing"), &Value::Null).json()["chat"].is_string());
    assert!(start(&offered["id"], &json!("missing")).json()["chat"].is_string());
    assert!(start(&offered["id"], &offered["efforts"][0]).json()["chat"].is_string());
    assert!(start(&Value::Null, &offered["efforts"][0]).json()["chat"].is_string());
}

#[test]
fn search_preserves_the_original_text_around_a_unicode_match() {
    let page = sample();
    let started = chat(
        &page,
        json!({"op":"start","vm":"1","provider":"Codex",
        "folder":"/root","text":"앞 검색Word 뒤 검색WORD"}),
    )
    .json();
    let id = &started["chat"];
    assert!(id.is_string());
    assert_eq!(chat(&page, json!({"op":"stop","chat":id})).status, 200);
    page.wait(|s| {
        s["ai"]["vms"]["1"]["heads"]
            .as_array()
            .is_some_and(|heads| {
                heads
                    .iter()
                    .any(|h| h["id"] == *id && h["running"] == false)
            })
    });
    let found = chat(&page, json!({"op":"find","query":"검색word"})).json();
    let hit = &found["hits"][0];
    assert_eq!(hit["chat"], *id);
    assert_eq!(hit["vm"], "1");
    for field in ["title", "piece"] {
        let spans = hit[field].as_array().unwrap();
        let joined: String = spans.iter().map(|s| s["text"].as_str().unwrap()).collect();
        assert_eq!(joined, "앞 검색Word 뒤 검색WORD");
        let marked: Vec<_> = spans
            .iter()
            .filter(|s| s["matched"] == true)
            .map(|s| s["text"].as_str().unwrap())
            .collect();
        assert_eq!(marked, ["검색Word", "검색WORD"]);
    }
    assert!(hit["when"].is_string());
}

#[test]
fn signing_out_removes_only_that_providers_models() {
    let page = sample();
    assert_eq!(
        chat(&page, json!({"op":"logout","vm":"1","provider":"Codex"})).status,
        200
    );
    let view = page.wait(|s| {
        s["ai"]["vms"]["1"]["agents"]
            .as_array()
            .is_some_and(|rows| {
                rows.iter()
                    .any(|a| a["provider"] == "Codex" && a["state"] == "NoLogin")
            })
    });
    let agents = &view["state"]["ai"]["vms"]["1"]["agents"];
    assert_eq!(agents[0]["provider"], "Claude");
    assert_eq!(agents[0]["state"], "Ready");
    assert!(agents[0]["models"][0]["id"].is_string());
    assert_eq!(agents[1]["provider"], "Codex");
    assert!(agents[1]["models"].as_array().unwrap().is_empty());
    assert!(page.mock.asked().is_empty());
}

#[test]
fn a_message_in_one_chat_does_not_reload_another_chats_transcript() {
    let page = sample();
    let (paused, _) = asking(&page);
    let before = page.ready();
    let heads = before["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap();
    let other = heads.iter().find(|h| h["id"] == paused).unwrap();
    let id = &heads
        .iter()
        .find(|h| h["loaded"] == true && h["running"] == true && h["id"] != paused)
        .unwrap()["id"];
    assert_eq!(
        chat(&page, json!({"op":"say","chat":id,"text":"next"})).status,
        200
    );
    let after = page.ready();
    let kept = after["state"]["ai"]["vms"]["1"]["heads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == other["id"])
        .unwrap();
    assert_eq!(kept["revision"], other["revision"]);
    let items = chat(&page, json!({"op":"items","vm":"1","chat":other["id"]})).json();
    assert_eq!(items["revision"], kept["revision"]);
}

#[test]
fn the_page_can_rank_unloaded_chats_waiting_for_an_answer() {
    let page = sample();
    let (id, _) = asking(&page);
    let s = page.ready();
    let heads = s["state"]["ai"]["vms"]["1"]["heads"].as_array().unwrap();
    assert!(heads.iter().any(|h| h["id"] == id && h["priority"] == true));
}

#[test]
fn browser_account_setup_resumes_after_an_external_start() {
    let mock = Mock::interactive();
    mock.state.lock().unwrap().as_mut().unwrap().vms[2].state = VmState::Starting;
    let page = Page::new(mock);
    page.ready();
    let task = json!({"op":"prepare","vm":"3","provider":"Claude"});
    assert_eq!(chat(&page, task).json()["needsOn"], true);
    assert!(page.mock.asked().is_empty());
    page.mock.state.lock().unwrap().as_mut().unwrap().vms[2].state = VmState::Running;
    page.act(json!({"action":"retry"}));
    page.wait(|s| !s["ai"]["vms"]["3"]["agents"][1]["progress"][0].is_null());
    assert!(page.mock.asked().is_empty());
}
