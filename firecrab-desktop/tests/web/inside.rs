use super::*;

fn visit(page: &Page, tab: &str, look: Value) {
    let answer = page.send(
        "POST /api/look",
        &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
        &look.to_string(),
    );
    assert_eq!(answer.status, 200);
}

fn guest(page: &Page, task: Value) -> Answer {
    guest_in_tab(page, "first", task)
}

fn event(page: &Page, id: &Value, kind: &str) -> Value {
    let found = |item: &&Value| item["id"] == *id && item["type"] == kind;
    let response = page.wait(|state| {
        state["inside"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| found(&item))
    });
    response["state"]["inside"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(found)
        .unwrap()
        .clone()
}

fn dev() -> Page {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(
        &page,
        "first",
        json!({"page":"sandbox","vm":"1","tab":"containers"}),
    );
    page.wait(|state| state["inside"]["vms"]["1"]["containers"]["state"] == "known");
    page
}

#[test]
fn two_tabs_can_read_different_sections_without_waiting_for_a_stopped_sandbox() {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(&page, "a", json!({"page":"containers","tab":"containers"}));
    visit(&page, "b", json!({"page":"apps","tab":"updates","vm":"1"}));
    let view = page.wait(|state| {
        let dev = &state["inside"]["vms"]["1"];
        dev["updates"]["state"] == "known" && dev["containers"]["state"] == "known"
    });
    let vms = &view["state"]["inside"]["vms"];
    assert_eq!(vms["2"]["containers"]["action"], "start");
    assert_eq!(vms["1"]["containers"]["rows"][0]["name"], "web");
    assert!(
        vms["1"]["apps"]["rows"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    );
    assert_eq!(vms["1"]["shelf"], json!([]));
    visit(&page, "a", json!({}));
    visit(&page, "b", json!({}));
}

#[test]
fn the_log_arrives_separately_and_a_hidden_tab_stops_following_it() {
    let page = dev();
    visit(
        &page,
        "first",
        json!({"page":"sandbox","vm":"1","tab":"containers","container":"web"}),
    );
    page.wait(|state| {
        state["inside"]["logs"][0]["revision"]
            .as_u64()
            .is_some_and(|n| n > 0)
    });
    let read = |from: &Value, revision: &Value| {
        page.send(
            "POST /api/log",
            &page.headers(),
            &json!({"vm":"1","container":"web","from":from,"offset":0,"revision":revision})
                .to_string(),
        )
    };
    let first = read(&json!(0), &json!(0)).json();
    assert!(first["text"].as_str().unwrap().contains("GET /"));
    let tail = read(&first["from"], &first["revision"]).json();
    assert!(!tail["text"].as_str().unwrap().contains("GET / "));
    visit(&page, "first", json!({}));
    assert_eq!(read(&json!(0), &json!(0)).status, 409);
}

#[test]
fn a_password_is_returned_only_to_the_tab_that_created_the_container() {
    let page = dev();
    let draft = page
        .send(
            "POST /api/draft",
            &page.headers(),
            &json!({"vm":"1","image":"postgres"}).to_string(),
        )
        .json();
    assert!(draft["fields"]["environment"].is_null());
    assert_eq!(draft["fields"]["name"], "db-2");
    assert_eq!(draft["fields"]["ports"][0]["outside"], 5433);
    let made = guest(
        &page,
        json!({"kind":"create","image":"postgres","fields":draft["fields"]}),
    )
    .json();
    let value = made["secret"]["value"].as_str().unwrap();
    assert!(!value.is_empty());
    event(&page, &made["id"], "done");
    let view = page.wait(|state| {
        state["inside"]["vms"]["1"]["containers"]["rows"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["name"] == "db-2"))
    });
    assert!(!view.to_string().contains(value));
    assert!(!view.to_string().contains("POSTGRES_PASSWORD"));
}

#[test]
fn changing_the_data_checkbox_invalidates_the_first_delete_button() {
    let page = dev();
    let request = guest(&page, json!({"kind":"remove","name":"db"})).json();
    let first = event(&page, &request["id"], "plan");
    assert_eq!(first["title"], "Delete the db container?");
    assert_eq!(first["confirm"], "Delete");
    assert!(first["text"].is_null());
    assert_eq!(first["goes"][0]["kind"], "Container");
    assert_eq!(first["data"], false);
    let next = guest(
        &page,
        json!({"kind":"data","id":first["id"],"ticket":first["ticket"],"on":true}),
    )
    .json();
    let second = event(&page, &next["id"], "plan");
    assert_eq!(second["title"], first["title"]);
    assert_eq!(second["goes"][1]["kind"], "Volume");
    assert_eq!(second["goes"][1]["name"], "db-data");
    assert_eq!(second["data"], true);
    assert_ne!(first["ticket"], second["ticket"]);
    let go = |plan: &Value| {
        guest(
            &page,
            json!({"kind":"go","id":plan["id"],"ticket":plan["ticket"]}),
        )
        .status
    };
    assert_eq!(go(&first), 409);
    assert_eq!(go(&second), 200);
    assert_eq!(go(&second), 409);
    event(&page, &second["id"], "done");
}

#[test]
fn a_forwarded_port_must_belong_to_the_selected_container() {
    let page = dev();
    let open = |port: u16| {
        guest(
            &page,
            json!({"kind":"address","name":"web","port":port,"browser":true}),
        )
    };
    assert_eq!(open(5432).status, 409);
    let request = open(8080).json();
    assert_eq!(
        event(&page, &request["id"], "address")["address"],
        "http://127.0.0.1:8080"
    );
}

#[test]
fn every_guest_request_needs_browser_access() {
    let page = Page::new(Mock::sample());
    let headers = format!("Host: {}\r\nContent-Type: application/json\r\n", page.host);
    for path in ["/api/look", "/api/draft", "/api/log"] {
        assert_eq!(
            page.send(&format!("POST {path}"), &headers, "{}").status,
            401
        );
        assert_eq!(page.get(path).status, 405);
    }
}

#[test]
fn the_replacement_plan_has_to_be_approved_under_its_own_ticket() {
    use firecrab_desktop::guest::{Place, podbag::Switch};

    let page = dev();
    let request = guest(&page, json!({"kind":"clean","what":"volumes"})).json();
    let id = &request["id"];
    let first = event(&page, id, "plan");
    let dev = Place::from(&page.mock.state.lock().unwrap().as_ref().unwrap().vms[0]);
    page.mock
        .guests
        .sample_podbag()
        .unwrap()
        .set(&dev, Switch::Changed);
    let go =
        |plan: &Value| guest(&page, json!({"kind":"go","id":id,"ticket":plan["ticket"]})).status;
    assert_eq!(go(&first), 200);
    let second = event(&page, id, "plan");
    assert_eq!(first["title"], "Delete the old-data volume?");
    assert_eq!(second["title"], "Delete 2 volumes?");
    assert_eq!(second["changed"], true);
    assert!(
        second["goes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "new-data")
    );
    assert_eq!(go(&first), 409);
    assert_eq!(go(&second), 200);
    event(&page, id, "done");
}

#[test]
fn a_shelf_install_includes_the_browser_language_only_for_the_card() {
    let page = dev();
    page.act(json!({"action":"language", "tag":"ko"}));
    page.wait(|state| state["lang"] == "ko");
    visit(&page, "first", json!({"page":"apps","tab":"add","vm":"1"}));
    let state = page.wait(|s| {
        s["inside"]["vms"]["1"]["shelf"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    });
    let shelf = state["state"]["inside"]["vms"]["1"]["shelf"]
        .as_array()
        .unwrap();
    let card = shelf
        .iter()
        .find(|row| row["package"] == "libreoffice-calc")
        .unwrap();
    assert_eq!(card["key"], "calc");
    for key in ["unknown", "writer"] {
        assert_eq!(guest(&page, json!({"kind":"shelf","key":key})).status, 409);
    }
    for (task, translated) in [
        (json!({"kind":"shelf","key":"calc"}), true),
        (json!({"kind":"install","name":"libreoffice-calc"}), false),
    ] {
        let request = guest(&page, task).json();
        let plan = event(&page, &request["id"], "plan");
        let name = if translated {
            "calc"
        } else {
            "libreoffice-calc"
        };
        assert_eq!(plan["name"], name);
        assert_eq!(plan["busyName"], format!("app:{name}"));
        let packages = plan["packages"].as_array().unwrap();
        assert!(packages.iter().any(|row| row["name"] == "libreoffice-calc"));
        assert_eq!(
            packages
                .iter()
                .any(|row| row["name"] == "libreoffice-l10n-ko"),
            translated
        );
        assert_eq!(
            guest(&page, json!({"kind":"cancel","id":plan["id"]})).status,
            200
        );
    }
}

#[test]
fn installing_an_app_lists_the_packages_and_download_before_any_change() {
    let page = dev();
    visit(&page, "first", json!({"page":"apps","tab":"add","vm":"1"}));
    page.wait(|state| state["inside"]["vms"]["1"]["apps"]["state"] == "known");
    let request = guest(&page, json!({"kind":"install","name":"inkscape"})).json();
    let plan = event(&page, &request["id"], "plan");
    assert_eq!(plan["kind"], "apps");
    assert_eq!(plan["title"], "Install Inkscape in dev?");
    assert_eq!(plan["install"]["button"], "Install");
    assert!(
        plan["packages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "inkscape")
    );
    assert!(plan["download"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(
        guest(&page, json!({"kind":"cancel","id":plan["id"]})).status,
        200
    );
    let view = page.get("/api/state").json();
    let apps = &view["state"]["inside"]["vms"]["1"]["apps"]["rows"];
    assert!(
        !apps
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["package"] == "inkscape")
    );
}

#[test]
fn a_guest_icon_is_only_requested_as_an_image_from_the_local_page() {
    let page = Page::new(Mock::sample());
    let host = format!("Host: {}\r\n", page.host);
    let get = "GET /icon/missing";
    let image = format!("{host}Sec-Fetch-Dest: image\r\n");
    assert_eq!(page.send(get, &image, "").status, 404);
    assert_eq!(page.send("POST /icon/missing", &image, "").status, 405);
    for headers in [
        format!("{host}Sec-Fetch-Dest: document\r\n"),
        format!("{image}Origin: null\r\n"),
        "Host: localhost\r\n".to_owned(),
    ] {
        assert_eq!(page.send(get, &headers, "").status, 403);
    }
}

#[test]
fn an_unresponsive_sandbox_does_not_hide_the_other_nineteen() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    use firecrab_desktop::mock::vm;

    let mock = Mock::sample();
    let missing = {
        let mut state = mock.state.lock().unwrap();
        let vms = &mut state.as_mut().unwrap().vms;
        for n in 4..=20 {
            let name = format!("{}-{n}", "a".repeat(57));
            let power = if n < 6 {
                VmState::Stopped
            } else {
                VmState::Running
            };
            vms.push(vm(&n.to_string(), &name, "ubuntu", power));
        }
        Place::from(&vms[19])
    };
    mock.guests
        .sample_podbag()
        .unwrap()
        .set(&missing, Switch::Never);
    let page = Page::new(mock);
    page.ready();
    visit(&page, "a", json!({"page":"containers","tab":"containers"}));
    let view = page.wait(|state| {
        let vms = &state["inside"]["vms"];
        vms["1"]["containers"]["state"] == "known" && vms["20"]["containers"]["action"] == "retry"
    });
    let vms = view["state"]["inside"]["vms"].as_object().unwrap();
    assert_eq!(vms.len(), 20);
    assert_eq!(
        vms.values()
            .filter(|row| row["containers"]["action"] == "start")
            .count(),
        3
    );
    assert_eq!(vms["1"]["containers"]["rows"][0]["name"], "web");
}

#[test]
fn hiding_one_log_leaves_the_other_tabs_log_running() {
    let page = dev();
    for (tab, name) in [("first", "web"), ("second", "db")] {
        visit(
            &page,
            tab,
            json!({"page":"sandbox","vm":"1","tab":"containers","container":name}),
        );
    }
    let current = |state: &Value, name: &str| {
        state["inside"]["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|log| log["container"] == name && log["revision"].as_u64().is_some_and(|n| n > 0))
    };
    page.wait(|state| current(state, "web") && current(state, "db"));
    visit(&page, "first", json!({}));
    let view = page.get("/api/state").json();
    assert!(!current(&view["state"], "web"));
    assert!(current(&view["state"], "db"));
    let part = page
        .send(
            "POST /api/log",
            &page.headers(),
            &json!({"vm":"1","container":"db","from":0,"offset":0,"revision":0}).to_string(),
        )
        .json();
    assert!(part["text"].as_str().is_some_and(|line| !line.is_empty()));
}

#[test]
fn a_value_entered_by_the_user_stays_out_of_the_draft_reply_and_all_shared_views() {
    let page = dev();
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    let value = URL_SAFE_NO_PAD.encode(bytes);
    let fields = json!({"name":"own-db","ports":[],"environment":[["POSTGRES_PASSWORD",value]]});
    let draft = page
        .send(
            "POST /api/draft",
            &page.headers(),
            &json!({"vm":"1","image":"postgres","fields":fields}).to_string(),
        )
        .json();
    assert!(!draft.to_string().contains(&value));
    let answer = guest(
        &page,
        json!({"kind":"create","image":"postgres","fields":fields}),
    )
    .json();
    assert!(answer["secret"].is_null());
    assert!(!answer.to_string().contains(&value));
    event(&page, &answer["id"], "done");
    let view = page.wait(|state| {
        state["inside"]["vms"]["1"]["containers"]["rows"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["name"] == "own-db"))
    });
    assert!(!view.to_string().contains(&value));
}

#[test]
fn only_the_program_or_container_that_still_has_the_button_can_be_changed() {
    let page = dev();
    for task in [
        json!({"kind":"start","name":"web"}),
        json!({"kind":"stop","name":"cache"}),
        json!({"kind":"terminal","name":"cache"}),
        json!({"kind":"remove","name":"missing"}),
    ] {
        assert_eq!(guest(&page, task).status, 409);
    }
    visit(
        &page,
        "first",
        json!({"page":"apps","tab":"installed","vm":"1"}),
    );
    page.wait(|state| state["inside"]["vms"]["1"]["apps"]["state"] == "known");
    for task in [
        json!({"kind":"close","name":"gimp"}),
        json!({"kind":"launcher","name":"gimp","put":true}),
        json!({"kind":"launch","name":"missing"}),
        json!({"kind":"uninstall","name":"missing"}),
    ] {
        assert_eq!(guest(&page, task).status, 409);
    }
}

#[test]
fn an_out_of_range_port_gets_the_same_message_as_an_unavailable_port() {
    let page = dev();
    let preview = |port: Value| {
        page.send(
            "POST /api/draft",
            &page.headers(),
            &json!({"vm":"1","image":"nginx","fields":{"name":"guest-web",
            "ports":[{"inside":80,"outside":port}]}})
            .to_string(),
        )
        .json()
    };
    let in_use = preview(json!(8080));
    assert!(
        in_use["problems"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    );
    for port in [json!(65536), json!(-1), json!(null), json!(0.5)] {
        assert_eq!(preview(port)["problems"], in_use["problems"]);
    }
}

#[test]
fn opening_sandbox_apps_reads_only_the_installed_programs() {
    let page = dev();
    visit(
        &page,
        "first",
        json!({"page":"sandbox","tab":"apps","vm":"1"}),
    );
    let view = page.wait(|state| state["inside"]["vms"]["1"]["apps"]["state"] == "known");
    let dev = &view["state"]["inside"]["vms"]["1"];
    assert!(
        dev["apps"]["rows"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    );
    assert_eq!(dev["shelf"], json!([]));
    assert!(dev["activity"].is_null());
}

#[test]
fn checking_the_engine_reports_a_kernel_that_cannot_run_containers() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let page = dev();
    visit(
        &page,
        "first",
        json!({"page":"containers","tab":"engine","vm":"1"}),
    );
    let dev = Place::from(&page.mock.state.lock().unwrap().as_ref().unwrap().vms[0]);
    page.mock
        .guests
        .sample_podbag()
        .unwrap()
        .set(&dev, Switch::Kernel);
    let check = guest(&page, json!({"kind":"check"}));
    assert_eq!(check.status, 200);
    let answer = event(&page, &check.json()["id"], "failed");
    assert_eq!(answer["action"], "new");
    assert_eq!(
        answer["text"],
        "This sandbox's kernel cannot run containers. A new sandbox can."
    );
}

#[test]
fn a_compose_preview_names_new_services_and_containers_to_keep() {
    let page = dev();
    for (name, group, row) in [
        ("store", "comes", "front"),
        ("shop", "kept", "shop-front-1"),
    ] {
        let file = format!("/root/work/{name}/compose.yaml");
        let reply = guest(&page, json!({"kind":"up","file":file,"name":name})).json();
        let plan = event(&page, &reply["id"], "plan");
        assert!(
            plan[group]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|item| item["name"] == row))
        );
        assert!(plan.get("print").is_none());
        assert_eq!(
            guest(&page, json!({"kind":"cancel","id":plan["id"]})).status,
            200
        );
    }
}

#[test]
fn the_delete_question_names_the_image_volume_or_project() {
    let page = dev();
    for (task, title, kind) in [
        (
            json!({"kind":"removeImage","name":"mysql:9.4"}),
            "Delete the mysql:9.4 image?",
            "Image",
        ),
        (
            json!({"kind":"removeVolume","name":"old-data"}),
            "Delete the old-data volume?",
            "Volume",
        ),
        (
            json!({"kind":"down","name":"shop","file":"/root/work/shop/compose.yaml"}),
            "Delete the shop project?",
            "Container",
        ),
    ] {
        let request = guest(&page, task).json();
        let plan = event(&page, &request["id"], "plan");
        assert_eq!(plan["title"], title);
        assert_eq!(plan["confirm"], "Delete");
        assert!(plan["text"].is_null());
        assert_eq!(plan["goes"][0]["kind"], kind);
        assert_eq!(
            guest(&page, json!({"kind":"cancel","id":plan["id"]})).status,
            200
        );
    }
}

#[test]
fn deleting_a_program_names_it_and_keeps_the_home_folder_warning() {
    let page = dev();
    visit(
        &page,
        "first",
        json!({"page":"apps","tab":"installed","vm":"1"}),
    );
    page.wait(|state| state["inside"]["vms"]["1"]["apps"]["state"] == "known");
    let request = guest(&page, json!({"kind":"uninstall","name":"gimp"})).json();
    let plan = event(&page, &request["id"], "plan");
    assert_eq!(plan["title"], "Remove GIMP from dev?");
    assert_eq!(plan["text"], Words::EN.t("apps_keeps_home"));
    assert_eq!(plan["goes"][0]["kind"], "Program");
    assert_eq!(plan["confirm"], "Remove");
}

#[test]
fn the_korean_question_names_one_container_and_counts_multiple_images() {
    let page = Page::start(Mock::sample(), Store::sample(), true);
    page.ready();
    visit(
        &page,
        "first",
        json!({"page":"sandbox","vm":"1","tab":"containers"}),
    );
    page.wait(|state| state["inside"]["vms"]["1"]["containers"]["state"] == "known");
    let request = guest(&page, json!({"kind":"remove","name":"db"})).json();
    let single = event(&page, &request["id"], "plan");
    assert_eq!(single["title"], "db 컨테이너를 삭제할까요?");
    assert_eq!(single["confirm"], "삭제");
    assert_eq!(
        guest(&page, json!({"kind":"cancel","id":single["id"]})).status,
        200
    );
    let request = guest(&page, json!({"kind":"clean","what":"images"})).json();
    let multiple = event(&page, &request["id"], "plan");
    assert_eq!(multiple["title"], "이미지 2개를 삭제할까요?");
    assert_eq!(multiple["confirm"], "삭제");
    assert_eq!(
        guest(&page, json!({"kind":"cancel","id":multiple["id"]})).status,
        200
    );
    visit(
        &page,
        "first",
        json!({"page":"apps","tab":"installed","vm":"1"}),
    );
    page.wait(|state| state["inside"]["vms"]["1"]["apps"]["state"] == "known");
    let request = guest(&page, json!({"kind":"uninstall","name":"gimp"})).json();
    let program = event(&page, &request["id"], "plan");
    assert_eq!(program["title"], "GIMP 제거 · dev");
    assert_eq!(program["confirm"], "제거");
}

#[test]
fn deleting_three_containers_frees_the_network_for_a_separate_question() {
    let page = dev();
    for name in ["web", "db"] {
        let request = guest(&page, json!({"kind":"stop","name":name})).json();
        event(&page, &request["id"], "done");
    }
    let request = guest(&page, json!({"kind":"clean","what":"containers"})).json();
    let plan = event(&page, &request["id"], "plan");
    assert_eq!(plan["title"], "Delete 3 containers?");
    assert_eq!(plan["confirm"], "Delete");
    let request = guest(
        &page,
        json!({"kind":"go","id":plan["id"],"ticket":plan["ticket"]}),
    )
    .json();
    event(&page, &request["id"], "done");
    let request = guest(&page, json!({"kind":"removeNetwork","name":"firecrab"})).json();
    let network = event(&page, &request["id"], "plan");
    assert_eq!(network["title"], "Delete the firecrab network?");
    assert_eq!(network["confirm"], "Delete");
    assert_eq!(network["goes"][0]["kind"], "Network");
}

fn guest_in_tab(page: &Page, tab: &str, task: Value) -> Answer {
    page.send(
        "POST /api/action",
        &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
        &json!({"action":"guest","vm":"1","task":task}).to_string(),
    )
}

#[test]
fn leaving_a_tab_releases_its_question_for_the_next_tab() {
    let page = dev();
    let ask = || json!({"kind":"remove","name":"db"});
    let request = guest_in_tab(&page, "first", ask()).json();
    let id = &request["id"];
    event(&page, id, "plan");
    visit(&page, "first", json!({}));
    visit(
        &page,
        "second",
        json!({"page":"sandbox","vm":"1","tab":"containers"}),
    );
    let reply = guest_in_tab(&page, "second", ask());
    assert_eq!(reply.status, 200);
    let next = reply.json();
    event(&page, &next["id"], "plan");
    assert!(
        !page.ready()["state"]["inside"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == *id)
    );
}

#[test]
fn another_tab_cannot_change_approve_or_close_my_question() {
    let page = dev();
    visit(
        &page,
        "second",
        json!({"page":"sandbox","vm":"1","tab":"containers"}),
    );
    let request = guest_in_tab(&page, "first", json!({"kind":"remove","name":"db"})).json();
    let id = &request["id"];
    let question = event(&page, id, "plan");
    let ticket = &question["ticket"];
    for task in [
        json!({"kind":"data","id":id,"ticket":ticket,"on":true}),
        json!({"kind":"go","id":id,"ticket":ticket}),
        json!({"kind":"cancel","id":id}),
    ] {
        assert_eq!(guest_in_tab(&page, "second", task).status, 409);
    }
    assert_eq!(
        guest_in_tab(&page, "first", json!({"kind":"cancel","id":id})).status,
        200
    );
}

#[test]
fn container_uptime_shows_only_the_largest_unit() {
    let page = dev();
    let view = page.ready();
    let web = view["state"]["inside"]["vms"]["1"]["containers"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "web")
        .unwrap();
    assert_eq!(web["since"], "3 h");
}

#[test]
fn a_second_install_question_keeps_the_added_browser_row() {
    let page = dev();
    visit(&page, "first", json!({"page":"apps","tab":"add","vm":"1"}));
    page.wait(|s| {
        s["inside"]["vms"]["1"]["shelf"]
            .as_array()
            .is_some_and(|r| !r.is_empty())
    });
    let mut first = Value::Null;
    for choice in ["inkscape", "calc"] {
        let id = guest(&page, json!({"kind":"shelf","key":choice})).json()["id"].clone();
        let plan = event(&page, &id, "plan");
        if choice == "inkscape" {
            assert_eq!(
                guest(&page, json!({"kind":"go","id":id,"ticket":plan["ticket"]})).status,
                200
            );
            first = event(&page, &id, "done");
        } else {
            assert_eq!(guest(&page, json!({"kind":"cancel","id":id})).status, 200);
        }
        page.wait(|s| s["inside"]["vms"]["1"]["added"] == json!(["inkscape"]));
    }
    visit(
        &page,
        "first",
        json!({"page":"apps","tab":"installed","vm":"1"}),
    );
    page.wait(|s| s["inside"]["vms"]["1"]["added"] == json!([]));
    assert_eq!(first["notice"], "Installed · Inkscape · dev");
}

#[test]
fn opening_a_container_in_chat_keeps_the_apps_for_the_new_tab() {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(
        &page,
        "work",
        json!({"page":"sandbox","vm":"1","tab":"apps","chatContainer":true}),
    );
    let view = page.wait(|state| {
        let dev = &state["inside"]["vms"]["1"];
        dev["apps"]["state"] == "known" && dev["containers"]["state"] == "known"
    });
    let dev = &view["state"]["inside"]["vms"]["1"];
    assert_eq!(dev["containers"]["rows"][0]["name"], "web");
    assert!(!dev["apps"]["rows"].as_array().unwrap().is_empty());
    visit(&page, "work", json!({}));
}

#[test]
fn a_missing_engine_names_the_install_button_on_the_page() {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(&page, "a", json!({"page":"containers","tab":"containers"}));
    let state = page.wait(|s| s["inside"]["vms"]["3"]["containers"]["action"] == "prepare");
    let row = &state["state"]["inside"]["vms"]["3"]["containers"];
    assert_eq!(row["button"], "Install engine");
    assert!(!row["text"].as_str().unwrap().contains("podbag"));
}

#[test]
fn the_page_labels_installed_launcher_entries() {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(
        &page,
        "first",
        json!({"page":"apps","tab":"installed","vm":"1"}),
    );
    let view = page.wait(|s| s["inside"]["vms"]["1"]["apps"]["state"] == "known");
    let rows = view["state"]["inside"]["vms"]["1"]["apps"]["rows"]
        .as_array()
        .unwrap();
    assert!(
        rows.iter()
            .any(|r| r["id"] == "gimp" && r["launcherNote"] == "In this computer’s launcher")
    );
    assert!(
        rows.iter()
            .filter(|r| r["inLauncher"] == false)
            .all(|r| r["launcherNote"].is_null())
    );
}

#[test]
fn the_update_keeps_the_package_for_the_action_and_names_the_app_for_display() {
    let page = Page::new(Mock::sample());
    page.ready();
    visit(&page, "a", json!({"page":"apps","tab":"updates","vm":"1"}));
    let view = page.wait(|state| state["inside"]["vms"]["1"]["updates"]["state"] == "known");
    let row = &view["state"]["inside"]["vms"]["1"]["updates"]["rows"][0];
    assert_eq!(row["name"], "libreoffice-writer");
    assert_eq!(row["title"], "LibreOffice Writer");
    assert_eq!(row["versions"], "26.2.1 → 26.2.3");
}

#[cfg(unix)]
#[test]
fn a_linux_terminal_app_uses_the_sandbox_terminal_until_the_linux_window_is_chosen() {
    let page = Page::new(Mock::sample());
    page.server
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    page.ready();
    visit(
        &page,
        "first",
        json!({"page":"sandbox","tab":"apps","vm":"1"}),
    );
    page.wait(|s| s["inside"]["vms"]["1"]["apps"]["state"] == "known");
    assert_eq!(
        guest_in_tab(&page, "gone", json!({"kind":"launch","name":"xterm"})).status,
        409
    );
    let open = || guest(&page, json!({"kind":"launch","name":"xterm"})).json();
    let first = open();
    assert!(first["terminal"]["id"].is_u64());
    assert_eq!(open()["terminal"], json!({"vm":"1"}));
    assert!(page.mock.asked().is_empty());
    assert_eq!(
        guest(&page, json!({"kind":"launchWindow","name":"gimp"})).status,
        409
    );
    let launch = guest(&page, json!({"kind":"launchWindow","name":"xterm"})).json();
    assert!(launch["id"].is_u64());
    page.wait(|s| {
        s["inside"]["vms"]["1"]["apps"]["rows"]
            .as_array()
            .is_some_and(|apps| {
                apps.iter()
                    .any(|app| app["id"] == "xterm" && app["runs"].is_object())
            })
    });
    assert_eq!(
        page.ready()["state"]["vms"][0]["terminals"]["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_unavailable_container_terminal_opens_the_tab_without_starting_a_window() {
    let page = dev();
    let answer = guest(&page, json!({"kind":"terminal","name":"web"})).json();
    assert_eq!(answer["terminal"], json!({"vm":"1","container":"web"}));
    assert!(page.mock.asked().is_empty());
    visit(
        &page,
        "first",
        json!({"page":"sandbox","vm":"1","tab":"overview"}),
    );
    let explicit = guest(&page, json!({"kind":"terminalWindow","name":"web"})).json();
    assert!(explicit["id"].is_u64());
    event(&page, &explicit["id"], "done");
}

#[test]
fn an_icon_change_requires_the_same_origin_and_key_and_reaches_an_open_page() {
    let page = dev();
    let path = "POST /api/icon?target=vm%3A1";
    let choice = r#"{"value":"logo:nginx"}"#;
    let foreign = format!("{}Origin: http://example.invalid\r\n", page.headers());
    assert_eq!(page.send(path, &foreign, choice).status, 403);
    let anonymous = format!("Host: {}\r\nContent-Type: application/json\r\n", page.host);
    assert_eq!(page.send(path, &anonymous, choice).status, 401);
    assert_eq!(page.send(path, &page.headers(), choice).status, 200);
    let page_state = page.ready();
    assert_eq!(page_state["state"]["icons"]["vm:1"], "logo:nginx");
    assert_eq!(
        page.send(path, &page.headers(), r#"{"value":"line:missing"}"#)
            .status,
        400
    );
    assert_eq!(
        page.send(
            "POST /api/icon?target=container:1/web",
            &page.headers(),
            choice
        )
        .status,
        200
    );
    assert_eq!(
        page.send("POST /api/icon?target=vm:missing", &page.headers(), choice)
            .status,
        404
    );
}

#[test]
fn the_page_uploads_only_a_bounded_png_and_loses_access_when_the_last_choice_is_cleared() {
    let page = dev();
    let path = "POST /api/icon?target=vm:1";
    let headers = page.headers().replace("application/json", "image/png");
    let mut connection = page.socket();
    write!(
        connection,
        "{path} HTTP/1.1\r\n{headers}Content-Length: 2097153\r\n\r\n"
    )
    .unwrap();
    assert_eq!(Answer::read(connection).status, 413);
    let foreign = format!("{headers}Origin: http://example.invalid\r\n");
    assert_eq!(page.send(path, &foreign, "broken").status, 403);
    assert_eq!(
        page.send(path, &headers, "broken").json()["error"],
        "icon.invalid"
    );
    let mut connection = page.socket();
    let bytes = include_bytes!("../../assets/terminal/podbag.png");
    write!(
        connection,
        "{path} HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n",
        bytes.len()
    )
    .unwrap();
    connection.write_all(bytes).unwrap();
    assert_eq!(Answer::read(connection).status, 200);
    let value = page.ready()["state"]["icons"]["vm:1"]
        .as_str()
        .unwrap()
        .to_owned();
    let url = format!("/api/picture?{}", value.strip_prefix("png:").unwrap());
    assert!(
        page.get(&url).json()["data"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert_eq!(
        page.send(path, &page.headers(), r#"{"value":null}"#).status,
        200
    );
    assert_eq!(page.get(&url).status, 404);
}

#[test]
fn deleting_from_the_page_forgets_the_sandbox_icon_even_without_a_settings_file() {
    let page = Page::new(Mock::sample());
    page.ready();
    let set = page.send(
        "POST /api/icon?target=vm:2",
        &page.headers(),
        r#"{"value":"line:bolt"}"#,
    );
    assert_eq!(set.status, 200);
    assert_eq!(page.ready()["state"]["icons"]["vm:2"], "line:bolt");
    page.act(json!({"action":"delete","vm":"2"}));
    let after = page.wait(|s| s["vms"].as_array().is_some_and(|vms| vms.len() == 2));
    assert!(after["state"]["icons"].get("vm:2").is_none());
}

#[test]
fn a_window_and_an_open_page_share_icon_changes_in_both_directions() {
    use firecrab_desktop::identity::{Art, Target};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    std::fs::write(&file, r#"{"guided":true,"tips":false}"#).unwrap();
    let mock = Mock::sample();
    let target = Target::sandbox(&mock.snapshot().unwrap().vms[0]);
    let page = Page::start(mock, Store::at(file.clone()), false);
    page.ready();
    let mut window = Store::at(file);
    let set = page.send(
        "POST /api/icon?target=vm:1",
        &page.headers(),
        r#"{"value":"line:shield"}"#,
    );
    assert_eq!(set.status, 200);
    window.refresh();
    assert_eq!(window.icons().get(&target), Art::Line("shield"));
    window.set_icon(&target, Some(Art::Logo("nginx"))).unwrap();
    page.wait(|state| state["icons"]["vm:1"] == "logo:nginx");
}

#[test]
fn container_memory_and_data_paths_are_checked_before_creation() {
    let page = dev();
    let preview = |memory: Value, path: Value| {
        let fields = json!({"name":"guest-web","ports":[],"memory":memory,"dataAt":path});
        page.send(
            "POST /api/draft",
            &page.headers(),
            &json!({"vm":"1","image":"nginx","fields":fields}).to_string(),
        )
        .json()
    };
    for limit in [json!(null), json!(1), json!(256), json!(u32::MAX)] {
        let reply = preview(limit.clone(), json!("/data"));
        assert_eq!(reply["problems"], json!([]));
        assert_eq!(reply["fields"]["memory"], limit);
    }
    assert_ne!(preview(json!(0), json!(null))["problems"], json!([]));
    for path in ["data", "/data/../db", "/data:ro"] {
        assert_ne!(preview(json!(256), json!(path))["problems"], json!([]));
    }
}
