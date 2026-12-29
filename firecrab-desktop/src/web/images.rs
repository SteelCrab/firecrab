use super::State;
use crate::session::imports::{bytes, picks, size};
use serde_json::{Value, json};

#[test]
fn a_browser_can_open_import_and_remove_a_sandbox_image_without_a_command_table() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    use std::sync::Arc;
    let mut state = State::new(
        Arc::new(Mock::without_images()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    state
        .navigate(
            "one".into(),
            super::navigation::Destination::Manage {
                key: "image".into(),
            },
        )
        .unwrap();
    state.session.add_image("fedora:44");
    let view = state.image_view();
    assert_eq!(view["rows"][0]["name"], "Fedora");
    assert_eq!(view["rows"][0]["version"], "44");
    state.session.delete_images(&["fedora-44".into()]);
    assert_eq!(state.image_view()["rows"], json!([]));
}

impl State {
    pub(super) fn image_view(&self) -> Value {
        let session = &self.session;
        let w = session.words;
        let state = &session.imports;
        let rows = session.image_rows();
        let free = bytes(&rows, true);
        let used = bytes(&rows, false);
        let downloads = state
            .downloads
            .iter()
            .map(|d| {
                let (name, logo) = d.title();
                json!({"name":name,"logo":logo,"reference":d.source,"alias":d.job.alias,
            "failed":d.failed(),"meter":d.meter(w)})
            })
            .collect::<Vec<_>>();
        json!({"rows":rows,"downloads":downloads,"loaded":state.loaded,
            "error":state.error.as_ref().map(|err|crate::cli::explain(err,w,None).text),
            "used":w.fill("simages.used",&[("size",&size(w,used))]),
            "clean":format!("{} · {}",w.t("simages.clean"),size(w,free)),
            "picks":picks(&rows,w)})
    }
}

#[test]
fn the_browser_reads_the_library_only_while_a_tab_shows_images() {
    use super::navigation::Destination;
    use crate::{
        mock::Mock,
        session::{Jobs, Msg},
        settings::Store,
        words::Words,
    };
    use std::sync::Arc;
    let mut state = State::new(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    for tab in ["one", "two"] {
        state
            .navigate(
                tab.into(),
                Destination::Manage {
                    key: "image".into(),
                },
            )
            .unwrap();
    }
    for (tab, open) in [("one", true), ("two", false)] {
        state.navigate(tab.into(), Destination::Search {}).unwrap();
        state.hear(Msg::Snapshot(Ok(Default::default())));
        assert_eq!(state.session.imports.opened, open);
    }
}

#[test]
fn closing_the_last_image_tab_stops_library_reads_after_the_poll_expires() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let mut state = State::new(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    state
        .navigate(
            "tab".into(),
            super::navigation::Destination::Manage {
                key: "image".into(),
            },
        )
        .unwrap();
    assert!(state.session.imports.opened);
    state.expire(Instant::now() + Duration::from_secs(26));
    assert!(!state.session.imports.opened);
}
