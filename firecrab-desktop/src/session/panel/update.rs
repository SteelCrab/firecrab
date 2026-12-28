use super::{Card, Msg, Reply, Session};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

#[derive(Default)]
pub(super) struct Check {
    last: Option<(Instant, SystemTime)>,
    pub(super) again: bool,
    busy: bool,
    applied: Option<String>,
    result: Option<Result<Release, String>>,
}

pub enum Release {
    Version {
        current: String,
        latest: Option<String>,
        notes: Vec<Line>,
        report: Box<Value>,
    },
    Offline(String),
    OlderCopy(PathBuf),
}

#[derive(Clone, Serialize)]
pub struct Line {
    pub heading: bool,
    pub text: String,
}

impl Check {
    pub(super) fn receive(&mut self, result: Result<Release, String>) -> bool {
        self.busy = false;
        if std::mem::take(&mut self.again) {
            return true;
        }
        if matches!(result, Ok(Release::Version { .. })) {
            self.applied = None;
        }
        self.result = Some(result);
        false
    }

    fn fresh(&self) -> bool {
        let Some((start, wall)) = self.last else {
            return false;
        };
        let hour = Duration::from_secs(3600);
        start.elapsed() < hour && wall.elapsed().is_ok_and(|age| age < hour)
    }
}

impl Session {
    pub fn update_problem(&self) -> bool {
        matches!(
            &self.panel.update.result,
            Some(Err(_) | Ok(Release::Offline(_) | Release::OlderCopy(_)))
        )
    }

    pub fn has_update(&self) -> bool {
        !self.updates.done
            && (self.updates.latest.is_some()
                || (self.updates.manual_command.is_none()
                    && !self.updates.command
                    && matches!(
                        &self.panel.update.result,
                        Some(Ok(Release::Version {
                            latest: Some(_),
                            ..
                        }))
                    )))
    }

    pub(crate) fn update_applied(&mut self) {
        self.updates.latest = None;
        let check = &mut self.panel.update;
        if let Some(Ok(Release::Version { current, .. })) = check.result.take() {
            check.applied = Some(current);
        } else if check.applied.is_none() {
            check.applied = self.panel.version.clone();
        }
        self.panel.version = None;
        check.last = None;
        if check.busy {
            check.again = true;
        } else {
            self.check_update(true);
        }
    }

    pub(crate) fn update_terminal_opened(&mut self) {
        // A separate terminal reports that it opened, not when sudo finishes.
        self.panel.update.last = None;
        self.panel.version = None;
    }

    pub(in crate::session) fn release_changed(&mut self) {
        let check = &mut self.panel.update;
        check.last = None;
        check.result = None;
        if check.busy {
            check.again = true;
        } else {
            self.check_update(true);
        }
    }

    pub fn check_update(&mut self, manual: bool) {
        let check = &mut self.panel.update;
        if self.updates.running()
            || check.busy
            || (!manual && (!self.updates.automatic || check.fresh()))
        {
            return;
        }
        check.last = Some((Instant::now(), SystemTime::now()));
        check.busy = true;
        let applied = check.applied.clone();
        let w = self.words;
        if self.panel.version.is_none() {
            self.job(|h| Msg::Panel(Reply::Version(h.version().unwrap_or_default())));
        }
        let folder = self.updates.folder.clone();
        let window = self.updates.includes_app();
        self.job(move |host| {
            let result = crate::session::updates::check(
                host,
                folder.as_deref(),
                manual,
                crate::session::updates::now(),
            )
            .and_then(|mut check| {
                crate::session::updates::for_face(&mut check.report, window);
                release(
                    &check.report,
                    check.path,
                    applied.as_deref().or(check.applied.as_deref()),
                )
                .ok_or_else(|| w.t("update.invalid").into())
            })
            .map_err(|e| plain(crate::ai::mask(&e).lines().next().unwrap_or_default(), 160));
            Msg::Panel(Reply::Update(result))
        });
    }

    pub(super) fn update_card(&self) -> Card {
        let check = &self.panel.update;
        let mut card = Card::default();
        let w = self.words;
        let current = |v: &str| w.fill("update.current", &[("version", v)]);
        if check.busy || check.result.is_none() {
            card.title = w.t("update.checking").into();
            if let Some(v) = self.panel.version.as_deref().filter(|s| !s.is_empty()) {
                card.detail = current(v);
            }
            return card;
        }
        match &check.result {
            Some(Err(reason)) => {
                card.title = w.t("update.failed").into();
                card.detail = reason.clone();
                card.button('c', w.t("word.try_again"), "check");
            }
            Some(Ok(Release::Offline(reason))) => {
                card.title = w.t("update.offline").into();
                card.button('c', w.t("word.try_again"), "check");
                if !reason.is_empty() {
                    card.notes.push(Line {
                        heading: false,
                        text: reason.clone(),
                    });
                    card.button('d', w.t("setup.details"), "notes");
                }
            }
            Some(Ok(Release::OlderCopy(path))) => {
                card.title = w.fill(
                    "update.older_copy",
                    &[("path", &crate::host::short_path(path))],
                );
                card.button('c', w.t("update.again"), "check");
            }
            Some(Ok(Release::Version {
                current: version,
                latest,
                notes,
                ..
            })) => {
                if let Some(latest) = latest {
                    card.title = current(version);
                    card.detail = w.fill("update.new", &[("version", latest)]);
                    if self
                        .commands
                        .catalog()
                        .and_then(|c| c.command("update"))
                        .is_some_and(|c| c.fields.iter().any(|f| f.name == "--apply"))
                    {
                        card.button('u', w.t("command.update.name"), "update");
                    }
                } else {
                    card.title = w.fill("update.latest", &[("version", version)]);
                }
                card.button('c', w.t("update.again"), "check");
                if !notes.is_empty() {
                    card.notes = notes.clone();
                    card.button('d', w.t("update.notes"), "notes");
                }
            }
            None => {}
        }
        card
    }
}

fn release(v: &Value, path: PathBuf, applied: Option<&str>) -> Option<Release> {
    if let Some(error) = v["error"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(Release::Offline(plain(&crate::ai::mask(error), 1024)));
    }
    let version = |s: &str| {
        let value = v[s].as_str()?.trim();
        (value.len() <= 64
            && value.bytes().any(|b| b.is_ascii_digit())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)))
        .then(|| value.to_owned())
    };
    let available = v["updateAvailable"].as_bool()?;
    let current = version("current")?;
    if available && applied == Some(&current) {
        return Some(Release::OlderCopy(path));
    }
    Some(Release::Version {
        current,
        latest: if available {
            Some(version("latest")?)
        } else {
            None
        },
        report: Box::new(v.clone()),
        notes: notes(v["notes"].as_str().unwrap_or_default()),
    })
}

fn plain(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(limit)
        .collect()
}

pub(crate) fn notes(markdown: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut heading = false;
    let mut bullet = false;
    let mut text = String::new();
    let mut title = None;
    let source = &markdown[..markdown.floor_char_boundary(markdown.len().min(128 * 1024))];
    for event in Parser::new(source).chain(std::iter::once(Event::HardBreak)) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = true,
            Event::Start(Tag::Item) => bullet = true,
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_) | TagEnd::CodeBlock,
            ) => {
                for row in text.lines() {
                    let value = plain(row.trim(), 384);
                    if value.is_empty() {
                        continue;
                    }
                    if heading {
                        title = Some(Line {
                            heading: true,
                            text: value,
                        });
                    } else if value != "None." {
                        if let Some(line) = title.take() {
                            lines.push(line);
                        }
                        lines.push(Line {
                            heading: false,
                            text: if bullet {
                                format!("• {value}")
                            } else {
                                value
                            },
                        });
                    }
                    if lines.len() >= 200 {
                        lines.truncate(200);
                        return lines;
                    }
                }
                text.clear();
                heading = false;
                bullet = false;
            }
            _ => {}
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::tests::open;
    use super::*;
    use crate::mock::Mock;
    use std::sync::atomic::Ordering;

    #[test]
    fn only_the_update_page_checks_once_an_hour_unless_asked() {
        let (host, mut session) = open(Mock::sample());
        session.open_panel("service");
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 0);
        for _ in 0..3 {
            session.open_panel("update");
        }
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 1);
        assert!(session.has_update());
        let card = session.panel("update").unwrap();
        let form = card.buttons[0]
            .form(session.commands.catalog().unwrap())
            .unwrap();
        assert!(!form.value("--apply").is_empty());
        session.check_update(true);
        session.panel.update.last.as_mut().unwrap().1 = SystemTime::UNIX_EPOCH;
        session.open_panel("update");
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_check_timestamp_in_the_future_is_not_fresh() {
        let (host, mut s) = open(Mock::sample());
        s.open_panel("update");
        s.panel.update.last.as_mut().unwrap().1 += Duration::from_secs(3600);
        s.open_panel("update");
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn applying_an_update_checks_again_even_if_a_previous_check_is_pending() {
        for busy in [false, true] {
            let (host, mut s) = open(Mock::sample());
            s.open_panel("update");
            let mut line = s.panel("update").unwrap().buttons[0]
                .form(s.commands.catalog().unwrap())
                .unwrap()
                .line();
            line.terminal = false;
            line.sudo = false;
            s.panel.update.busy = busy;
            s.run(line);
            if busy {
                assert!(!s.has_update());
                let _ = s.apply(Msg::Panel(Reply::Update(Err("old".into()))));
            }
            assert_eq!(host.update_reads.load(Ordering::Relaxed), 2);
            for _ in 0..2 {
                assert!(!s.has_update());
                let card = s.panel("update").unwrap();
                assert!(card.buttons.iter().all(|b| b.path == "check"));
                assert_eq!(
                    card.title,
                    "firecrab is an older copy of the firecrab command. Remove it or update it by hand."
                );
                s.check_update(true);
            }
        }
    }

    #[test]
    fn opening_the_update_page_after_a_sudo_terminal_bypasses_the_hourly_cache() {
        let (host, mut s) = open(Mock::sample());
        s.open_panel("update");
        let mut line = s.panel("update").unwrap().buttons[0]
            .form(s.commands.catalog().unwrap())
            .unwrap()
            .line();
        line.terminal = true;
        line.sudo = true;
        s.run(line);
        s.open_panel("update");
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_failed_check_can_be_retried_and_current_versions_need_no_install() {
        let mut mock = Mock::sample();
        mock.release = Err("Timed out\nsecond line".into());
        let (host, mut s) = open(mock);
        s.open_panel("update");
        let card = s.panel("update").unwrap();
        assert_eq!(card.detail, "Timed out");
        assert_eq!(card.buttons[0].path, "check");
        s.check_update(true);
        assert_eq!(host.update_reads.load(Ordering::Relaxed), 2);
        let mut mock = Mock::sample();
        mock.release = Ok(serde_json::json!({"current":"0.4.4","updateAvailable":false}));
        let (_, mut s) = open(mock);
        s.open_panel("update");
        assert!(!s.has_update());
        let card = s.panel("update").unwrap();
        assert!(card.title.contains("0.4.4"));
        assert!(card.buttons.iter().all(|b| b.path == "check"));
    }

    #[test]
    fn an_offline_check_keeps_the_reason_only_in_details_and_offers_a_retry() {
        for words in [crate::words::Words::EN, crate::words::Words::KO] {
            let mut mock = Mock::sample();
            mock.release = Ok(
                serde_json::json!({"error": "offline\u{202e}: contact example@example.test",
                "updateAvailable":false, "current":"0.4.3"}),
            );
            let (_, mut s) = open(mock);
            s.set_words(words);
            s.open_panel("update");
            let card = s.panel("update").unwrap();
            assert_eq!(card.title, words.t("update.offline"));
            assert!(card.detail.is_empty() && card.note.is_empty());
            assert_eq!(card.buttons[0].path, "check");
            assert_eq!(card.buttons[1].label, words.t("setup.details"));
            assert_eq!(card.buttons[1].path, "notes");
            assert_eq!(card.notes[0].text, "offline: contact [redacted]");
            assert!(!s.has_update());
        }
    }

    #[test]
    fn opening_a_terminal_alone_does_not_count_as_a_successful_update() {
        let (_, mut s) = open(Mock::sample());
        s.open_panel("update");
        s.update_terminal_opened();
        s.open_panel("update");
        assert!(s.has_update());
    }

    #[test]
    fn a_different_version_after_applying_can_offer_a_newer_release() {
        let (_, mut s) = open(Mock::sample());
        s.open_panel("update");
        s.update_applied();
        let report = serde_json::json!({"current":"0.4.4","latest":"0.5.0","updateAvailable":true});
        let check = &mut s.panel.update;
        let result = release(&report, "firecrab".into(), check.applied.as_deref()).unwrap();
        check.receive(Ok(result));
        assert!(s.has_update());
        assert!(s.panel("update").unwrap().detail.contains("0.5.0"));
    }

    #[test]
    fn notes_only_show_headings_with_content_and_plain_link_text() {
        let rows = notes(
            "### Added\n\n- None.\n\n### Changed\n\n- [One](https://example.com) **two**\u{1b}\n\n<script>bad()</script>\n",
        );
        assert_eq!(rows.len(), 2);
        assert!(rows[0].heading && rows[0].text == "Changed");
        assert_eq!(rows[1].text, "• One two");
        assert_eq!(notes(&"- row\n".repeat(400)).len(), 200);
    }
}
