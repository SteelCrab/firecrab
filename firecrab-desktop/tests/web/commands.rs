use super::*;
use std::sync::atomic::Ordering;

impl Page {
    pub(super) fn catalog(&self) -> Value {
        self.wait(|s| s["commands"] == true);
        let start = Instant::now();
        loop {
            let value = self.get("/api/catalog").json();
            if value["loading"] != true {
                return value;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    pub(super) fn command(&self, api: &str, body: Value) -> Answer {
        self.send(
            &format!("POST /api/{api}"),
            &self.headers(),
            &body.to_string(),
        )
    }
}

#[test]
fn a_service_mismatch_offers_the_update_page_in_the_browser() {
    let page = Page::new(Mock::sample());
    page.ready();
    *page.mock.failure.lock().unwrap() =
        Some("The Firecrab service is older than this command.".into());
    page.act(json!({"action":"start","vm":"2"}));
    let answer = page.wait(|s| s["messages"][0]["failed"] == true);
    let message = &answer["state"]["messages"][0];
    assert_eq!(message["text"], Words::EN.t("guest.needs_update"));
    assert_eq!(message["update"], Words::EN.t("group.update.name"));
}

#[test]
fn folder_support_controls_the_browser_and_command_list() {
    for folder in [false, true] {
        let mock = Mock::sample();
        mock.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .abilities
            .folder = folder;
        let page = Page::new(mock);
        let state = &page.ready()["state"];
        assert_eq!(state["folders"], folder);
        assert_eq!(
            !state["vms"][0]["folders"].as_array().unwrap().is_empty(),
            folder
        );
        let question = &state["vms"][1]["delete"][1];
        let expected = if folder {
            "sandbox.delete_text"
        } else {
            "command.vm delete.warning"
        };
        assert_eq!(question, Words::EN.t(expected));
        let catalog = page.catalog();
        assert_eq!(catalog.to_string().contains("folder list"), folder);
    }
}

#[test]
fn the_same_search_finds_pages_sandboxes_and_commands() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let first = |text: &str| page.command("find", json!({"query":text})).json()[0].clone();
    for (word, route) in [
        ("컨테이너", "containers"),
        ("docker", "containers"),
        ("podbag", "containers"),
        ("프로그램", "apps"),
        ("GUI", "apps"),
        ("codex", "ai.accounts"),
        ("권한", "ai.scope"),
        ("대화", "ai.all"),
        ("version", "update"),
        ("ubuntu", "sandbox.new"),
        ("새 대화", "ai.new_chat"),
        ("샌드박스 이미지", "image"),
        ("리눅스", "image"),
        ("이미지", "image"),
    ] {
        assert_eq!(first(word)["page"], route, "{word}");
    }
    assert_eq!(first("dev")["vm"], "1");
    assert_eq!(first("service start"), "service start");
}

#[test]
fn commands_are_available_without_a_sandbox_or_service_but_need_the_program() {
    for state in [Ok(Snapshot::default()), Err(Trouble::ServiceOff)] {
        let page = Page::new(Mock::new(state));
        page.wait(|s| s["commands"] == true);
        assert!(page.catalog().to_string().contains("service doctor"));
        let found = page.command("find", json!({"query":"볼륨 삭제"})).json();
        assert_eq!(found[0], "volume delete");
    }
    let page = Page::new(Mock::new(Err(Trouble::NoCommand)));
    page.wait(|s| s["commands"] == false);
    assert_eq!(page.get("/api/catalog").status, 400);
}

#[test]
fn only_a_known_command_with_named_values_can_run() {
    let page = Page::new(Mock::sample());
    page.catalog();
    for (api, request) in [
        ("run", json!({"path":"unknown"})),
        ("run", json!({"path":"vm list","args":["--help"]})),
        ("run", json!({"path":"vm list","values":{"--bad":"yes"}})),
        (
            "form",
            json!({"path":"vm list","values":{"--json":"false"}}),
        ),
        ("choices", json!({"path":"volume delete","kind":"vm list"})),
        ("choices", json!({"path":"volume delete","kind":"unknown"})),
        ("table", json!({"path":"vm stop"})),
        ("stop", json!({"path":"unknown","id":1})),
        ("output", json!({"path":"unknown","id":1,"from":0})),
    ] {
        assert_eq!(page.command(api, request).status, 400, "{api}");
    }
    let missing = page.command("form", json!({"path":"volume attach"})).json();
    assert_eq!(missing["valid"], false);
    assert_eq!(missing["fields"][0]["problem"], "Enter a value.");
    for request in [
        json!({"path":"volume attach"}),
        json!({"path":"volume inspect","values":{"<TARGET>":"unknown"}}),
    ] {
        assert_eq!(page.command("run", request).status, 400);
    }
    assert!(page.mock.lines().is_empty());
    let vm = page
        .command("form", json!({"path":"vm list","values":{"--json":"true"}}))
        .json();
    assert_eq!(vm["terminal"], true);
}

#[test]
fn a_confirmation_belongs_to_exactly_the_line_that_was_shown() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let table = page.command("table", json!({"path":"volume list"})).json();
    assert_eq!(table["rows"][1]["cells"][0], "cache");
    let mut body = json!({"path":"volume delete","values":{"<TARGET>":"v2"}});
    let choices = page
        .command(
            "choices",
            json!({"path":"volume delete","kind":"volume list"}),
        )
        .json();
    assert_eq!(choices["choices"][1], json!(["v2", "cache (8 GB)"]));
    let form = page.command("form", body.clone()).json();
    assert_eq!(form["valid"], true);
    assert_eq!(form["line"], "firecrab volume delete v2");
    assert!(form["warning"].is_string());
    assert_eq!(form["danger"], true);
    assert_eq!(page.command("run", body.clone()).status, 409);
    body["confirm"] = form["line"].clone();
    body["values"]["<TARGET>"] = "v3".into();
    assert_eq!(page.command("run", body.clone()).status, 409);
    assert!(page.mock.lines().is_empty());
    body["values"]["<TARGET>"] = "v2".into();
    let id = page.command("run", body).json()["id"].clone();
    page.wait(|s| s["runs"]["volume delete"]["running"] == false);
    assert_eq!(page.mock.lines()[0].args, ["volume", "delete", "v2"]);
    assert_eq!(page.mock.lines().len(), 1);
    assert!(id.is_number());
}

#[test]
fn two_tabs_share_the_run_but_output_only_reaches_the_tab_that_asked() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "image inspect";
    let body = json!({"path":path,"values":{"<REFERENCE>":"<b>hi</b> space"}});
    let id = page.command("run", body.clone()).json()["id"].clone();
    let poll = page.wait(|s| s["runs"][path]["running"] == false);
    assert!(!poll.to_string().contains("<b>hi"));
    assert_eq!(page.command("form", body).json()["match"], id);
    assert!(page.command("form", json!({"path":path})).json()["match"].is_null());
    let output = page
        .command("output", json!({"path":path,"id":id,"from":0}))
        .json();
    assert!(output["text"].as_str().unwrap().contains("<b>hi</b> space"));
    let rest = page
        .command("output", json!({"path":path,"id":id,"from":1}))
        .json();
    assert_eq!(
        rest["text"],
        output["text"].as_str().unwrap().split_once('\n').unwrap().1
    );
}

#[test]
fn a_slow_table_cannot_delay_stop_or_a_sandbox_action() {
    let page = Page::new(Mock::sample());
    page.catalog();
    page.mock.hold.store(true, Ordering::Release);
    let request = json!({"path":"vm list"});
    let id = page.command("run", request.clone()).json()["id"].clone();
    let locked = page.mock.tables.lock().unwrap();
    let read = page.begin(
        "POST /api/table",
        &page.headers(),
        r#"{"path":"volume list"}"#,
    );
    let choices = page.begin(
        "POST /api/choices",
        &page.headers(),
        r#"{"path":"volume delete","kind":"volume list"}"#,
    );
    let again = page.begin("POST /api/run", &page.headers(), &request.to_string());
    let refusal = Answer::read_with_error(again, Words::EN.t("command.busy").as_bytes());
    assert_eq!(refusal.status, 409);
    page.act(json!({"action":"stop","vm":"1"}));
    assert_eq!(
        page.command("stop", json!({"path":"vm list","id":id}))
            .status,
        200
    );
    page.wait(|s| s["runs"]["vm list"]["running"] == false);
    drop(locked);
    assert_eq!(Answer::read(read).status, 200);
    assert_eq!(Answer::read(choices).status, 200);
}

#[test]
fn a_valid_id_from_another_tab_does_not_require_its_choice_request() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let body = json!({"path":"volume inspect","values":{"<TARGET>":"v1"}});
    assert_eq!(page.command("run", body).status, 200);
}

#[test]
fn no_read_can_send_the_environment_in_the_raw_sandbox_document() {
    let page = Page::new(Mock::sample());
    page.catalog();
    for (path, values) in [
        ("vm list", json!({"--json":"true"})),
        ("vm start", json!({"<VM>":"2", "--json":"true"})),
    ] {
        let body = json!({"path":path,"values":values});
        assert_eq!(page.command("form", body.clone()).json()["terminal"], true);
        let result = page.command("run", body);
        assert_eq!(result.status, 200, "{path}");
        let id = result.json()["id"].as_u64().unwrap();
        assert_eq!(
            page.command("output", json!({"id":id,"path":path})).status,
            409
        );
        assert_eq!(page.ready()["state"]["runs"][path]["lines"], 0);
        assert_eq!(page.mock.outside.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn a_long_line_and_thousands_of_quoted_lines_arrive_without_a_gap() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let text = format!(
        "{}{}",
        "한🙂\\\"".repeat(65000),
        "\n\"<script>\t".repeat(4999)
    );
    *page.mock.failure.lock().unwrap() = Some(text.clone());
    let run = page.command("run", json!({"path":"vm list"})).json();
    let id = &run["id"];
    let state = page.wait(|s| s["runs"]["vm list"]["running"] == false);
    assert_eq!(state["state"]["runs"]["vm list"]["lines"], 5000);
    assert!(!state.to_string().contains("<script>"));
    let mut received = String::new();
    let (mut from, mut offset) = (0, 0);
    loop {
        let answer = page.command(
            "output",
            json!({"path":"vm list","id":id,"from":from,"offset":offset}),
        );
        assert!(answer.body.len() <= 256 * 1024);
        let part = answer.json();
        received.push_str(part["text"].as_str().unwrap());
        if part["more"] == false {
            break;
        }
        from = part["from"].as_u64().unwrap();
        offset = part["offset"].as_u64().unwrap();
    }
    assert_eq!(received, text);
}

#[test]
fn a_preview_and_a_run_check_the_kind_and_the_fields_again() {
    let page = Page::new(Mock::sample());
    page.catalog();
    for api in ["form", "run"] {
        let body = json!({"path":"volume inspect","kind":"unknown","values":{"<TARGET>":"v2"}});
        assert_eq!(page.command(api, body).status, 400);
    }
    let body = json!({"path":"vm list","values":{"--api":"https://office.example.com"}});
    let answer = page.command("form", body).json();
    assert!(
        answer["elsewhere"]
            .as_str()
            .unwrap()
            .contains("https://office.example.com")
    );
    assert!(page.mock.lines().is_empty());
}

#[test]
fn a_failed_run_keeps_the_choices_that_the_user_can_still_see() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "volume attach";
    for kind in ["volume list", "vm list"] {
        page.command("choices", json!({"path":path, "kind":kind}))
            .json();
    }
    *page.mock.failure.lock().unwrap() = Some("Could not attach the volume.".into());
    let body = json!({"path":path,"values":{"<TARGET>":"v2","--vm":"2","--mount-path":"/data"}});
    let id = page.command("run", body.clone()).json()["id"].clone();
    page.wait(|s| s["runs"][path]["failed"] == true);
    let form = page.command("form", body).json();
    assert_eq!(form["match"], id);
    assert_eq!(form["valid"], true);
}

#[test]
fn command_pages_and_results_require_the_same_secret_as_actions() {
    let page = Page::new(Mock::sample());
    let headers = format!("Host: {}\r\nContent-Type: application/json\r\n", page.host);
    assert_eq!(page.send("GET /api/catalog", &headers, "").status, 401);
    for api in [
        "form", "table", "choices", "find", "run", "stop", "output", "film", "suggest",
    ] {
        assert_eq!(
            page.send(&format!("POST /api/{api}"), &headers, "{}")
                .status,
            401
        );
        assert_eq!(page.get(&format!("/api/{api}")).status, 405);
    }
    assert_eq!(
        page.post(json!({"action":"quit","id":1,"quit":true}))
            .status,
        409
    );
    assert!(page.mock.lines().is_empty());
}

#[test]
fn opening_a_demonstration_only_marks_it_seen_when_playback_starts() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "volume attach";
    let watch = || page.command("film", json!({"path":path})).json();
    let story = watch();
    assert_eq!(story["autoplay"], true);
    assert_eq!(story["steps"][0]["scene"]["things"][0]["name"], "data");
    assert_eq!(story["steps"][0]["scene"]["links"][0]["state"], "Dashed");
    assert_eq!(story["steps"][1]["field"]["value"], "data");
    assert!(
        story["steps"][3]["line"]
            .as_str()
            .unwrap()
            .contains("volume attach")
    );
    assert_eq!(story["steps"][4]["scene"]["links"][0]["state"], "Joined");
    assert_eq!(watch()["autoplay"], true);
    assert_eq!(
        page.command("film", json!({"path":path, "played":true}))
            .status,
        200
    );
    assert_eq!(watch()["autoplay"], false);
    assert_eq!(
        page.command("film", json!({"path":"vm start"})).json()["autoplay"],
        true
    );
    assert_eq!(
        page.command("film", json!({"path":"unknown","played":true}))
            .status,
        400
    );
    assert_eq!(page.post(json!({"action":"films","on":false})).status, 200);
    assert_eq!(
        page.command("film", json!({"path":"vm start","played":true}))
            .status,
        200
    );
    assert_eq!(page.ready()["state"]["films"], false);
    assert!(page.mock.lines().is_empty());
}

#[test]
fn a_late_list_updates_the_proposed_name_but_not_an_edit_or_an_empty_field() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "volume create";
    let initial = page.command("form", json!({"path":path})).json();
    assert_eq!(initial["asked"][0]["control"], "text");
    assert!(initial["line"].as_str().unwrap().ends_with(" data"));
    let revision = page.ready()["state"]["around"].as_u64().unwrap();
    page.command("table", json!({"path":"volume list"})).json();
    assert!(page.ready()["state"]["around"].as_u64().unwrap() > revision);
    let later = page.command("form", json!({"path":path})).json();
    assert!(later["line"].as_str().unwrap().ends_with(" data-2"));
    for name in ["", "my-volume"] {
        let form = page
            .command("form", json!({"path":path,"values":{"<NAME>":name}}))
            .json();
        let input = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "<NAME>")
            .unwrap();
        assert_eq!(input["value"], name);
        assert_eq!(form["valid"], !name.is_empty());
    }
}

#[test]
fn only_a_stopped_sandbox_can_be_chosen_to_attach_a_volume() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "volume attach";
    let form = page.command("form", json!({"path":path})).json();
    let vm = form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "--vm")
        .unwrap();
    assert_eq!(vm["choices"].as_array().unwrap().len(), 1);
    assert_eq!(vm["value"], "2");
    assert_eq!(form["none"], Value::Null);
    let page = Page::new(Mock::new(Ok(Snapshot::default())));
    page.catalog();
    page.command("choices", json!({"path":path,"kind":"vm list"}))
        .json();
    let form = page.command("form", json!({"path":path})).json();
    assert_eq!(form["none"], Words::EN.t("plan.volume attach.none"));
}

#[test]
fn a_sandbox_image_search_returns_linux_and_keeps_a_custom_reference_as_text() {
    let page = Page::new(Mock::sample());
    page.catalog();
    page.command("table", json!({"path":"image list"})).json();
    let rows = page.command("suggest", json!({"query":"ubu"})).json();
    assert_eq!(rows[0]["name"], "Ubuntu");
    assert_eq!(rows[0]["matches"], json!([[0, 3]]));
    assert!(rows.as_array().unwrap().len() <= 8);
    let custom = "registry.example/demo:<tag>";
    let rows = page.command("suggest", json!({"query":custom})).json();
    let custom_row = rows.as_array().unwrap().last().unwrap();
    assert_eq!(custom_row["value"], custom);
    assert_eq!(custom_row["download"], false);
    let page = Page::start(Mock::sample(), Store::sample(), true);
    page.catalog();
    let ko = page.command("film", json!({"path":"vm start"})).json();
    assert_eq!(
        ko["steps"][0]["caption"],
        Words::KO.t("demo.vm start.before")
    );
}

#[test]
fn two_open_commands_keep_their_own_defaults_as_lists_arrive() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let volume = "volume create";
    let schedule = "schedule create";
    let read = |path, load| {
        page.command("form", json!({"path":path,"load":load}))
            .json()
    };
    read(volume, true);
    read(schedule, true);
    let started = Instant::now();
    loop {
        let first = read(volume, false);
        let second = read(schedule, false);
        if first["line"].as_str().unwrap().ends_with(" data-2")
            && second["line"].as_str().unwrap().contains("--time-zone")
        {
            assert_eq!(second["when"]["key"], "plan.when.daily");
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    let typed = page
        .command("form", json!({"path":volume,"values":{"<NAME>":"chosen"}}))
        .json();
    assert!(typed["line"].as_str().unwrap().ends_with(" chosen"));
    assert!(
        read(volume, false)["line"]
            .as_str()
            .unwrap()
            .ends_with(" data-2")
    );
}

#[test]
fn returning_from_a_command_keeps_the_management_page_and_sandbox_filter() {
    let page = Page::new(Mock::sample());
    page.catalog();
    for (group, tab) in [("apps", "updates"), ("containers", "volumes")] {
        assert_eq!(
            page.command("look", json!({"page":group,"vm":"1","tab":tab}))
                .status,
            200
        );
        let to = json!({"page":"command","path":"vm list"});
        assert_eq!(page.command("nav", to).status, 200);
        let back = page.command("nav", json!({"page":"back"})).json();
        assert_eq!(back["page"], group);
        assert_eq!(back["vm"], "1");
    }
}

#[test]
fn a_size_field_has_its_unit_beside_the_number() {
    for (ko, ram, disk) in [(false, "Memory", "Disk"), (true, "메모리", "디스크")] {
        let page = Page::start(Mock::sample(), Store::sample(), ko);
        page.catalog();
        let form = page.command("form", json!({"path":"vm create"})).json();
        let rows = form["summary"].as_array().unwrap();
        assert!(rows.contains(&json!([ram, "4 GB"])));
        assert!(rows.contains(&json!([disk, "16 GB"])));
        let fields = form["fields"].as_array().unwrap();
        for (name, label, rule) in [("--ram", ram, "memory"), ("--disk-gb", disk, "disk")] {
            let field = fields.iter().find(|f| f["name"] == name).unwrap();
            assert_eq!(field["label"], label);
            assert_eq!(field["rule"][rule], true);
        }
        let volume = page.command("form", json!({"path":"volume create"})).json();
        let size = volume["asked"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "--size")
            .unwrap();
        assert_eq!(size["label"], if ko { "크기" } else { "Size" });
        assert_eq!(size["unit"], "GB");
        assert_eq!(size["control"], "text");
        let field = volume["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "--size")
            .unwrap();
        assert_eq!(field["rule"]["disk"], true);
    }
}

#[test]
fn a_missing_volume_or_template_prevents_running_and_marks_the_field() {
    let page = Page::new(Mock::sample());
    page.catalog();
    for list in ["image list", "network list", "volume list"] {
        page.command("table", json!({"path":list})).json();
    }
    for (path, name) in [("volume attach", "<TARGET>"), ("vm create", "--template")] {
        let read = |values| {
            page.command("form", json!({"path":path,"values":values}))
                .json()
        };
        let ready = read(json!({}));
        assert_eq!(ready["valid"], true);
        let missing = read(json!({name:""}));
        assert_eq!(missing["valid"], false);
        let fields = missing["fields"].as_array().unwrap();
        let field = fields.iter().find(|f| f["name"] == name).unwrap();
        assert_eq!(field["problem"], Words::EN.t("command.enter_value"));
        let values: std::collections::BTreeMap<_, _> = fields
            .iter()
            .filter(|f| f["value"] != "")
            .map(|f| (f["name"].as_str().unwrap(), &f["value"]))
            .collect();
        assert_eq!(
            page.command("run", json!({"path":path,"values":values}))
                .status,
            400
        );
    }
    assert!(page.mock.lines().is_empty());
}

#[test]
fn the_marked_debian_suggestion_supplies_the_full_reference_for_an_image_command() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let rows = page.command("suggest", json!({"query":"de"})).json();
    assert_eq!(rows[0]["value"], "debian:13");
    for path in ["image import", "image inspect"] {
        let form = page
            .command(
                "form",
                json!({"path":path, "values":{"<REFERENCE>":rows[0]["value"]}}),
            )
            .json();
        assert!(form["line"].as_str().unwrap().ends_with(" debian:13"));
    }
}

#[test]
fn linux_images_keep_the_full_version_and_only_show_a_distinct_alias() {
    use firecrab_desktop::commands::Table;
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "image list";
    let rows = "ALIAS\tVERSION\tINSTALLED\tMIN_DISK_GIB\tPACKAGE\ndemo\tsha256:41496c33df82abcf\tyes\t0\tstaged\nubuntu-26.04\t26.04\tyes\t3\tstaged";
    page.mock
        .tables
        .lock()
        .unwrap()
        .insert(path.into(), Table::read(path, rows, "").unwrap());
    let table = page.command("table", json!({"path":path})).json();
    assert_eq!(table["rows"][0]["image"]["alias"], Value::Null);
    assert_eq!(
        table["rows"][0]["image"]["version"],
        "sha256:41496c33df82abcf"
    );
    assert_eq!(table["rows"][1]["image"]["alias"], "ubuntu-26.04");
}

#[test]
fn the_host_list_explains_which_computer_is_used_when_no_hosts_are_saved() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "host list";
    page.mock
        .tables
        .lock()
        .unwrap()
        .insert(path.into(), Default::default());
    let table = page.command("table", json!({"path":path})).json();
    assert_eq!(
        table["empty"],
        "No saved hosts. Firecrab uses this computer."
    );
}

#[test]
fn a_linux_image_has_a_short_version_and_only_a_distinct_alias() {
    let mock = Mock::sample();
    let images = firecrab_desktop::commands::Table::read(
        "image list",
        "ALIAS\tVERSION\tINSTALLED\tMIN_DISK_GIB\nubuntu-26.04\t26.04\tyes\t3\ndemo\tsha256:41496c33df82abcf\tyes\t0",
        "",
    ).unwrap();
    mock.tables
        .lock()
        .unwrap()
        .insert("image list".into(), images);
    let page = Page::new(mock);
    page.catalog();
    let table = page.command("table", json!({"path":"image list"})).json();
    let rows = &table["rows"];
    assert_eq!(
        rows[0]["cells"],
        json!(["demo", "41496c33df82", "—", "Installed"])
    );
    assert!(rows[0]["image"]["alias"].is_null());
    assert_eq!(rows[0]["image"]["version"], "sha256:41496c33df82abcf");
    assert_eq!(rows[1]["image"]["alias"], "ubuntu-26.04");
}

#[test]
fn an_empty_host_list_explains_which_computer_is_used() {
    let mock = Mock::sample();
    mock.tables
        .lock()
        .unwrap()
        .get_mut("host list")
        .unwrap()
        .items
        .clear();
    let page = Page::new(mock);
    page.catalog();
    let table = page.command("table", json!({"path":"host list"})).json();
    assert_eq!(table["empty"], Words::EN.t("command.none_yet.host"));
}

#[test]
fn the_resource_form_reads_settings_and_saves_only_the_changed_cpu() {
    let mut host = Mock::sample();
    host.resources
        .as_mut()
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("current");
    let page = Page::new(host);
    page.ready();
    page.catalog();
    let path = "service resorce";
    page.command("form", json!({"path":path,"load":true}))
        .json();
    let begin = Instant::now();
    let data = loop {
        let data = page
            .command("form", json!({"path":path,"values":{"--cpu":"3"}}))
            .json();
        if data["read"] == true {
            break data;
        }
        assert!(begin.elapsed() < Duration::from_secs(5));
    };
    assert_eq!(data["resource"]["values"], json!([8, 8000, 64]));
    assert_eq!(data["resource"]["modes"], json!([]));
    assert!(data["line"].as_str().unwrap().ends_with("--cpu 3"));
    assert!(
        data["restart"]
            .as_str()
            .unwrap()
            .ends_with("--cpu 3 --apply")
    );
    assert_eq!(
        page.command("run", json!({"path":path,"values":{"--cpu":"11"}}))
            .status,
        400
    );
    assert_eq!(
        page.command("run", json!({"path":path,"values":{"--cpu":"3"}}))
            .status,
        200
    );
    page.wait(|s| s["runs"][path]["running"] == false);
    let lines = page.mock.lines.lock().unwrap();
    assert_eq!(&lines.last().unwrap().args[2..], ["--cpu", "3"]);
}

#[test]
fn the_service_resource_command_displays_the_right_spelling_and_runs_the_installed_path() {
    let page = Page::new(Mock::sample());
    let catalog = page.catalog();
    let command = catalog["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["commands"].as_array().unwrap())
        .find(|c| c["path"] == "service resorce")
        .unwrap();
    assert_eq!(command["display"], "service resource");
    assert!(
        page.command("find", json!({"query":"resource"}))
            .json()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "service resorce")
    );
}

#[test]
fn the_page_offers_boot_logs_only_for_an_error() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Error;
    let page = Page::new(mock);
    page.ready();
    page.catalog();
    let state = page.wait(|s| s["vms"][0]["bootLog"].is_string());
    assert_eq!(state["state"]["vms"][0]["bootLog"], "View boot log");
    assert!(state["state"]["vms"][1]["bootLog"].is_null());
}

#[test]
fn the_search_starts_with_sandboxes_and_pages_and_ends_with_all_commands() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let quick = || page.command("find", json!({"query":""})).json();
    let rows = quick();
    assert_eq!(rows[0]["vm"], "1");
    assert_eq!(rows[3]["page"], "ai.all");
    assert_eq!(rows.as_array().unwrap().last().unwrap()["page"], "commands");
    page.command("form", json!({"path":"service status"}));
    assert_eq!(quick()[0], "service status");
}

#[test]
fn confirmation_uses_the_volume_name_and_an_action() {
    let page = Page::new(Mock::sample());
    page.catalog();
    page.command(
        "choices",
        json!({"path":"volume delete","kind":"volume list"}),
    )
    .json();
    let form = page
        .command(
            "form",
            json!({"path":"volume delete","values":{"<TARGET>":"v2"}}),
        )
        .json();
    assert_eq!(form["question"], "Delete the cache volume?");
    assert_eq!(form["confirm"], "Delete");
}

#[test]
fn only_successful_changes_return_to_the_list_with_a_notice() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let path = "volume delete";
    page.command("choices", json!({"path":path,"kind":"volume list"}))
        .json();
    let mut body = json!({"path":path,"values":{"<TARGET>":"v2"}});
    body["confirm"] = page.command("form", body.clone()).json()["line"].clone();
    let id = page.command("run", body).json()["id"].clone();
    let view = page.wait(|s| s["runs"][path]["running"] == false);
    let run = &view["state"]["runs"][path];
    assert_eq!(run["id"], id);
    assert_eq!(run["message"], "Delete a volume: done.");
    assert_eq!(run["changed"], true);
}

#[test]
fn the_form_has_no_json_option_and_the_command_line_opens_on_request() {
    let page = Page::new(Mock::sample());
    page.catalog();
    let form = page.command("form", json!({"path":"vm list"})).json();
    assert!(
        !form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "--json")
    );
    assert_eq!(page.ready()["state"]["commandLine"], false);
    page.act(json!({"action":"commandLine","open":true}));
    page.wait(|s| s["commandLine"] == true);
}
