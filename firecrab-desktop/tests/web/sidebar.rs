use super::*;
use firecrab_desktop::nav::{self, Sidebar};

#[test]
fn the_sidebar_and_the_autoplay_choice_survive_a_new_tab() {
    let page = Page::new(Mock::sample());
    page.ready();
    let current = || page.get("/api/state").json()["state"]["sidebar"].clone();
    assert_eq!(current(), json!(Sidebar::default()));
    let sidebar = json!({"width": 294,"narrow":true});
    assert_eq!(
        page.post(json!({"action":"sidebar","width":294,"narrow":true}))
            .status,
        200
    );
    page.wait(|s| s["sidebar"] == sidebar);
    assert_eq!(page.post(json!({"action":"films","on":false})).status, 200);
    page.wait(|s| s["films"] == false);
    assert_eq!(current(), sidebar);
    assert_eq!(
        page.post(json!({"action":"sidebar","width":999,"narrow":false}))
            .status,
        400
    );
}

#[test]
fn the_browser_and_the_window_agree_on_the_edge_of_the_sidebar() {
    use std::process::Command;
    let page = Page::new(Mock::sample());
    let rules = page.get("/api/words").json()["edge"].clone();
    let mut rows = vec![];
    for width in [nav::WIDTH_MIN, nav::WIDTH_DEFAULT, nav::WIDTH_MAX] {
        for narrow in [false, true] {
            let wish = Sidebar { width, narrow };
            for x in [
                -1., 115.9, 116., 128., 132., 132.1, 179., 180., 202.5, 310., 321., 759.9, 760.,
                799.5, 810.,
            ] {
                rows.push(json!([
                    wish,
                    x,
                    nav::dragged_in(wish, x, nav::WINDOW_MIN),
                    nav::shown(wish, x, nav::PAGE_MIN)
                ]));
            }
            for by in [-nav::STEP, nav::STEP] {
                rows.push(json!([wish, by, nav::step(wish, by)]));
            }
        }
    }
    let result = Command::new("node")
        .args([
            "--input-type=module",
            "-e",
            concat!(
                include_str!("../../assets/web/edge.js"),
                r#"
            import { deepStrictEqual } from 'node:assert'
            const [limits, rows] = process.argv.slice(1).map(JSON.parse)
            const { dragged, shown, step } = edge(limits)
            for (const [wish,x,result,visible] of rows) {
                if (!visible) deepStrictEqual(step(wish,x),result)
                else {
                    deepStrictEqual(dragged(wish,x,limits.window),result)
                    deepStrictEqual(dragged(wish,x,limits.window-1),wish)
                    deepStrictEqual(shown(wish,x),visible)
                }
            }
        "#
            ),
        ])
        .args([rules.to_string(), json!(rows).to_string()])
        .status();
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("Node is unavailable. Sidebar comparison skipped.")
        }
        other => assert!(other.unwrap().success()),
    }
}

#[test]
fn a_sandbox_remembers_the_section_chosen_in_each_browser_tab() {
    let page = Page::new(Mock::sample());
    page.ready();
    let switch = |tab: &str, vm: &str, section: Option<&str>| {
        let body = json!({"page":"sandbox", "vm":vm, "tab":section});
        let answer = page.send(
            "POST /api/nav",
            &format!("{}X-Firecrab-Tab: {tab}\r\n", page.headers()),
            &body.to_string(),
        );
        assert_eq!(answer.status, 200);
        let response = answer.json();
        assert_eq!(response["vm"], vm);
        response["tab"].clone()
    };
    assert_eq!(switch("one", "1", Some("apps")), "apps");
    assert_eq!(switch("two", "1", None), "overview");
    assert_eq!(switch("two", "1", Some("containers")), "containers");
    assert_eq!(switch("one", "2", None), "overview");
    assert_eq!(switch("one", "1", None), "apps");
    assert_eq!(switch("two", "1", None), "containers");
}

#[test]
fn a_page_change_requires_the_same_access_as_a_command() {
    let page = Page::new(Mock::sample());
    page.ready();
    let headers = format!("Host: {}\r\nContent-Type: application/json\r\n", page.host);
    let body = r#"{"page":"search"}"#;
    assert_eq!(page.send("POST /api/nav", &headers, body).status, 401);
    let origin = format!("{}Origin: https://other.invalid\r\n", page.headers());
    assert_eq!(page.send("POST /api/nav", &origin, body).status, 403);
    assert_eq!(page.get("/api/nav").status, 405);
}

#[test]
fn the_linux_cards_show_the_version_but_keep_the_alias_for_creation() {
    let page = Page::new(Mock::sample());
    page.ready();
    page.act(json!({"action":"choices"}));
    let state = page.wait(|s| s["choices"].is_object());
    let images = &state["state"]["choices"]["images"];
    assert_eq!(images[0]["title"], "Ubuntu 26.04");
    assert_eq!(images[0]["reference"], "ubuntu-26.04");
    assert_eq!(images[1]["title"], "Debian 13");
}

#[test]
fn the_first_sandbox_and_the_new_sandbox_share_the_three_sizes() {
    for (words, labels) in [
        (Words::EN, ["Small", "Medium", "Large"]),
        (Words::KO, ["작게", "보통", "크게"]),
    ] {
        for (i, label) in labels.iter().enumerate() {
            assert_eq!(words.size(i).0, *label);
        }
    }
}

#[test]
fn chat_width_is_a_bounded_preference_shared_between_pages() {
    let page = Page::new(Mock::sample());
    page.ready();
    let current = || page.get("/api/state").json()["state"]["chatWidth"].clone();
    assert_eq!(current(), 304);
    for (width, status) in [(303, 400), (640, 200), (641, 400)] {
        assert_eq!(
            page.post(json!({"action":"chatWidth","width":width}))
                .status,
            status
        );
    }
    page.wait(|s| s["chatWidth"] == 640);
    assert_eq!(current(), 640);
}

#[test]
fn more_pages_use_a_saved_choice_that_starts_closed() {
    let page = Page::new(Mock::sample());
    assert_eq!(page.ready()["state"]["manageMore"], false);
    page.act(json!({"action":"manageMore","open":true}));
    page.wait(|s| s["manageMore"] == true);
    page.act(json!({"action":"films","on":false}));
    assert_eq!(page.get("/api/state").json()["state"]["manageMore"], true);
}
