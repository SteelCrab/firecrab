mod arrival;
use super::*;
use crate::news::{self, Film};
use crate::session::updates::{self, STEPS};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct State {
    arrival: arrival::Arrival,
    scroll: ScrollState,
    selected: usize,
    notes: bool,
    help: bool,
    back: Option<Page>,
    last: Option<Instant>,
    visible: Option<usize>,
    time: f64,
    paused: bool,
    pub(super) reduced: Option<bool>,
    example: Option<f64>,
    sample_busy: bool,
    usage: Option<super::film::Player>,
}

fn button(ui: &mut Ui, id: Id, r: Rect, text: &str, kind: Kind) -> bool {
    let width = look::button_width(ui, text).min(r.w);
    look::button(ui, id, r.with_w(width).with_h(30.), text, kind, true)
}

impl Desktop {
    /// Select a sample page for the offscreen picture harness.
    pub fn sample_update(&mut self, state: &str, index: usize, offset: f32) {
        if !self.session.sample {
            return;
        }
        self.open_group("update");
        self.updater = State {
            selected: index,
            example: Some(6.),
            sample_busy: matches!(state, "busy" | "wait"),
            ..Default::default()
        };
        self.updater.scroll.offset = offset;
        let u = &mut self.session.updates;
        u.done = state == "done";
        u.manual = state == "manual";
        u.waiting = state == "wait";
        u.download = state == "download";
        u.command = state == "command";
        u.automatic = state != "off";
        u.step = ["fetch", "check", "service", "app"]
            .iter()
            .position(|s| *s == state);
        u.bytes = 29_000_000;
        u.total = 59_000_000;
        u.checked = true;
        u.current = if u.done || u.manual || state == "latest" {
            "0.5.3"
        } else {
            "0.5.2"
        }
        .into();
        u.latest = (u.current != "0.5.3").then(|| "0.5.3".into());
        u.failure = match state {
            "failure" => Some(format!(
                "{} · {} {}",
                self.words.t(STEPS[0]),
                self.words.t("update.offline"),
                self.words.t("update.unchanged")
            )),
            "rollback" => Some(self.words.t("update.undo").into()),
            "denied" => Some(format!(
                "{} {}",
                self.words.t("update.denied"),
                self.words.t("update.app_kept")
            )),
            _ => None,
        };
        u.reload(self.words);
        if state == "reduced" {
            self.updater.reduced = Some(true)
        }
        self.updater.help = state == "help";
        self.updater.notes = state == "notes";
        if matches!(state, "card" | "manual") {
            self.close_commands()
        }
    }

    pub(super) fn update_sidebar(&mut self, ui: &mut Ui, side: &mut Rect) {
        let u = &self.session.updates;
        if !u.card(updates::now()) {
            return;
        }
        let w = self.words;
        let compact = side.h < 455.;
        let at = side
            .cut_bottom(if compact { 48. } else { 112. })
            .pad(9., 4.);
        ui.p.bordered(at, 9., ui.theme.page, 1., ui.theme.line);
        let mut body = at.pad(10., 7.);
        let mut row = body.cut_top(if compact { 26. } else { 22. });
        let heading = w.fill(
            if u.manual {
                "update.newin"
            } else {
                "update.new"
            },
            &[("version", u.latest.as_deref().unwrap_or(&u.current))],
        );
        let dismiss = !u.running()
            && look::icon_button(
                ui,
                Id::of("update-later"),
                row.cut_right(21.).center_v(21.),
                Icon::Close,
                w.t("update.later"),
                false,
                true,
            );
        let style = ui.style().weight(600).with_size(12.5);
        let title = if compact && u.running() {
            u.status(w)
        } else {
            heading
        };
        let label = cut(ui, &title, row.w, style);
        ui.label(row, &label, style, ui.theme.ink);
        let mut visit = sidebar::hit(ui, Id::of("update-link"), row, &title);
        if !compact {
            let status = u.status(w);
            let style = ui.style().with_size(12.);
            let text = cut(ui, &status, body.w, style);
            ui.label(body.cut_top(20.), &text, style, ui.theme.muted);
            let name = if u.running() || u.manual {
                "update.look"
            } else {
                "command.update.name"
            };
            visit |= look::button(
                ui,
                Id::of("update-card"),
                body.cut_bottom(29.),
                w.t(name),
                Kind::Strong,
                true,
            );
        }
        if dismiss {
            self.session.updates.later(updates::now());
            ui.repaint()
        } else if visit {
            self.open_group("update");
            ui.focus(None);
            ui.repaint()
        }
    }

    pub(super) fn update_frame(&mut self, ui: &mut Ui) {
        if self.updater.arrival.frame() {
            ui.repaint()
        }
        if self.session.updates.close && self.close_windows() {
            ui.p.quit();
            return;
        }
        if self.session.updates.running() {
            if !self.updater.sample_busy {
                self.session.update_tick(updates::now());
            }
            ui.repaint_at(ui.now() + Duration::from_millis(100));
        }
        if self.session.updates.done
            && self.session.state().is_some()
            && let Some(place) = self.session.updates.destination.take()
        {
            self.feature_place(ui, &place)
        }
        if self.session.updates.done
            && self.session.updates.destination.is_none()
            && !matches!(self.nav.page(),Page::Manage(key) if key=="update")
        {
            self.session.updates.done = false;
        }
        if self
            .updater
            .back
            .as_ref()
            .is_some_and(|p| p == self.nav.page())
            && self.dialog.is_none()
            && (ui.shortcut('[', false)
                || (!self.terminal_keys(ui) && ui.key_pressed(NamedKey::Escape).is_some()))
        {
            self.open_group("update");
            self.updater.back = None;
            ui.focus(None);
        }
    }

    fn feature_place(&mut self, ui: &mut Ui, place: &str) {
        let Some(place) = news::place(place) else {
            return;
        };
        match place {
            "new" => self.open_new(Size::default()),
            "containers" => self.nav.containers(crate::nav::Tab::Containers),
            "ai" => self.nav.manage("ai.all"),
            "ssh-keys" => self.open_group("ssh"),
            _ => {
                let Some(vm) = self.session.chosen().map(|v| v.id.clone()) else {
                    self.updater.back = Some(self.nav.page().clone());
                    self.open_new(Size::default());
                    return;
                };
                if matches!(place, "overview" | "terminal" | "apps") {
                    self.chats.rooms.entry(vm.clone()).or_default().work = false;
                }
                match place {
                    "chat" => self.open_chat(ui, &vm, None),
                    "work" => {
                        self.choose(vm.clone());
                        self.show_work(&vm);
                    }
                    "overview" => self.nav.show(&vm, Section::Overview),
                    "terminal" => self.nav.show(&vm, Section::Terminal),
                    "apps" => self.nav.show(&vm, Section::Apps),
                    _ => return,
                }
            }
        }
        self.updater.back = Some(self.nav.page().clone());
        ui.repaint();
    }

    pub(super) fn update_page(&mut self, ui: &mut Ui, area: Rect) {
        let mut scroll = std::mem::take(&mut self.updater.scroll);
        let mut jump = None;
        let mut install = None;
        let mut top = false;
        scroll_view(ui, Id::of("updates"), area, &mut scroll, |ui, area| {
            let mut r = area.inset(0., 12., 8., 0.);
            let w = self.words;
            let t = ui.theme;
            let warning = if self.updater.sample_busy {
                Some(format!(
                    "{} {}",
                    w.count("term.quit", 2),
                    w.count("ai.all_quit", 1)
                ))
            } else if self.updater.example.is_some() {
                None
            } else {
                self.session.unfinished()
            };
            let card = self.session.panel("update").unwrap_or_default();
            let u = &self.session.updates;
            let active = u.latest.is_some() && !u.running();
            let offer = active || u.cancellable();
            let label = if u.cancellable() {
                w.t("word.cancel")
            } else {
                u.action(w)
            };
            let width = look::button_width(ui, label);
            let beside = offer && r.w - width > 290.;
            let room = if beside { r.w - width - 16. } else { r.w };
            let start = r.y;
            let issue = self.session.update_problem() && !u.running() && !u.done;
            let title = if !u.done
                && u.latest.is_none()
                && (issue || u.automatic && card.title == w.t("update.checking"))
            {
                card.title.clone()
            } else {
                u.title(w)
            };
            r.y += look::paragraph(
                ui,
                (r.x, r.y),
                room,
                &title,
                ui.style().with_size(18.).weight(650).line_height(25.),
                t.ink,
            ) + 3.;
            let detail = u.detail(w);
            if !detail.is_empty() {
                r.y += look::paragraph(ui, (r.x, r.y), room, &detail, ui.style(), t.muted) + 6.
            }
            if offer {
                let at = if beside {
                    Rect::new(r.right() - width, start + 5., width, 31.)
                } else {
                    let at = r.with_h(31.);
                    r.y += 38.;
                    at
                };
                if u.cancellable() {
                    if button(ui, Id::of("cancel-update"), at, label, Kind::Soft) {
                        self.session.cancel_update();
                        ui.repaint();
                        return r.h;
                    }
                } else if button(ui, Id::of("install-now"), at, label, Kind::Strong) {
                    if u.download {
                        if !self.session.sample {
                            let _ = menu::page(updates::DOWNLOAD, w);
                        }
                    } else {
                        install = Some(None);
                    }
                }
            }
            if issue && u.latest.is_some() {
                r.y += look::paragraph(ui, (r.x, r.y), r.w, &card.title, ui.style(), t.amber) + 6.;
            }
            if let Some(message) = &u.failure {
                r.y += look::paragraph(ui, (r.x, r.y), r.w, message, ui.style(), t.amber) + 8.;
            }
            if u.command {
                r.y +=
                    look::paragraph(ui, (r.x, r.y), r.w, w.t("update.hand"), ui.style(), t.amber)
                        + 6.;
            }
            if let Some(command) = &u.manual_command {
                let message = format!("{} {command}", w.t("update.hand"));
                r.y += look::paragraph(ui, (r.x, r.y), r.w, &message, ui.style(), t.amber) + 6.;
            }
            if u.download {
                r.y += look::paragraph(
                    ui,
                    (r.x, r.y),
                    r.w,
                    w.t("update.location"),
                    ui.style(),
                    t.amber,
                ) + 6.;
            }
            if active && u.replacing_app() {
                r.y += look::paragraph(
                    ui,
                    (r.x, r.y),
                    r.w,
                    w.t("update.notice"),
                    ui.style(),
                    t.ink2,
                ) + 6.;
                if let Some(work) = warning {
                    r.y += look::paragraph(ui, (r.x, r.y), r.w, &work, ui.style(), t.amber) + 6.;
                    if button(ui, Id::of("wait-update"), r, w.t("update.wait"), Kind::Soft) {
                        self.session.start_update(true, None);
                        ui.repaint();
                        return r.h;
                    }
                    r.y += 36.;
                }
            }
            if let Some(step) = u.step {
                progress(ui, &mut r, w, step, u);
            }
            r.y += 10.;
            let state = &mut self.updater;
            if !u.editions.is_empty() {
                state.selected = state.selected.min(u.editions.len() - 1);
                let mut row = r.with_h(36.);
                let visible = (row.w / 72.).floor().max(1.) as usize;
                let first = state.selected.saturating_sub(visible - 1);
                for (i, edition) in u.editions.iter().enumerate().skip(first).take(visible) {
                    let id = Id::of(("edition", i));
                    let at = row.cut_left(72.);
                    let selected = i == state.selected;
                    let style = ui.style().weight(if selected { 600 } else { 400 });
                    let text = cut(ui, &edition.version, 54., style);
                    ui.label(
                        at.pad(8., 0.),
                        &text,
                        style,
                        if selected { t.ink } else { t.muted },
                    );
                    if selected {
                        ui.p.fill(at.with_h(2.).translate(0., 34.), t.ink)
                    }
                    if news::number(&edition.version) > news::number(&u.current) {
                        ui.p.rounded(Rect::new(at.right() - 12., at.y + 13., 6., 6.), 3., t.red)
                    }
                    let choose = if sidebar::press(ui, id, at) {
                        Some(i)
                    } else if ui.key_for(id, NamedKey::ArrowRight) {
                        Some((i + 1) % u.editions.len())
                    } else if ui.key_for(id, NamedKey::ArrowLeft) {
                        Some((i + u.editions.len() - 1) % u.editions.len())
                    } else {
                        None
                    };
                    if let Some(which) = choose {
                        state.selected = which;
                        state.notes = false;
                        state.visible = None;
                        state.paused = false;
                        ui.focus(Some(Id::of(("edition", which))));
                        ui.repaint();
                    }
                }
                r.y += 36.;
                let edition = &u.editions[state.selected];
                let future = news::number(&edition.version) > news::number(&u.current);
                let mut frames = vec![];
                let mut show = |ui: &mut Ui, r: &mut Rect, i: usize| {
                    let feature = edition.features.get(i).or(edition.other.as_ref()).unwrap();
                    ui.p.fill(r.with_h(1.), t.line);
                    r.y += 18.;
                    let go = w.t(if future {
                        "update.upgrade_go"
                    } else {
                        "update.go"
                    });
                    let action = feature
                        .place
                        .filter(|_| !u.running() && (!future || !u.download));
                    let width = look::button_width(ui, go);
                    let beside = action.is_some() && r.w - width > 276.;
                    let room = if beside { r.w - width - 14. } else { r.w };
                    let start = r.y;
                    r.y += look::paragraph(
                        ui,
                        (r.x, r.y),
                        room,
                        &feature.title,
                        ui.style().weight(600).with_size(14.5).line_height(21.),
                        t.ink,
                    ) + 3.;
                    r.y += look::paragraph(
                        ui,
                        (r.x, r.y),
                        room,
                        &feature.sentence,
                        ui.style().line_height(19.),
                        t.ink2,
                    );
                    if let Some(place) = action {
                        let at = if beside {
                            Rect::new(r.right() - width, start + 3., width, 30.)
                        } else {
                            let at = r.translate(0., 7.);
                            r.y += 37.;
                            at
                        };
                        if button(ui, Id::of(("go-feature", i)), at, go, Kind::Soft) {
                            if future {
                                install = Some(Some(place));
                            } else {
                                jump = Some(place)
                            }
                        }
                    }
                    r.y += 11.;
                    if let Some(film) = &feature.film {
                        let h = (r.w * 0.48).min(322.);
                        frames.push((r.with_h(h), film));
                        r.y += h;
                    }
                    r.y += 18.;
                };
                for i in 0..edition.features.len() {
                    show(ui, &mut r, i);
                }
                if edition.known && edition.features.is_empty() && edition.other.is_none() {
                    let text =
                        if state.selected == 0 && u.latest.is_some() && !card.notes.is_empty() {
                            ""
                        } else {
                            w.t("update.repairs")
                        };
                    r.y +=
                        look::paragraph(ui, (r.x, r.y + 8.), r.w, text, ui.style(), t.muted) + 14.;
                }
                let notes = if state.selected == 0 && self.session.sample && card.notes.is_empty() {
                    crate::session::panel::update::notes(w.t("update.notice"))
                } else if state.selected == 0 && !card.notes.is_empty() {
                    card.notes
                } else {
                    crate::session::panel::update::notes(
                        news::changelog(&edition.version)
                            .and_then(|s| s.split_once('\n'))
                            .map_or("", |(_, notes)| notes),
                    )
                };
                if !notes.is_empty() || edition.other.is_some() {
                    if button(
                        ui,
                        Id::of("update-other"),
                        r,
                        w.t("update.other"),
                        Kind::Quiet,
                    ) {
                        state.notes = !state.notes;
                        ui.repaint()
                    }
                    r.y += 36.;
                    if state.notes || edition.features.is_empty() {
                        if edition.other.is_some() {
                            show(ui, &mut r, edition.features.len());
                        }
                        for line in notes {
                            r.y += look::paragraph(
                                ui,
                                (r.x, r.y),
                                r.w,
                                &line.text,
                                ui.style().weight(if line.heading { 600 } else { 400 }),
                                t.ink2,
                            ) + 5.;
                        }
                    }
                }
                let dark = t.page == look::window(true).page;
                state.films(ui, &frames, w, dark, !self.hidden && self.dialog.is_none());
            }
            if button(ui, Id::of("how-update"), r, w.t("update.how"), Kind::Quiet) {
                state.help = !state.help;
                ui.repaint()
            }
            r.y += 36.;
            if state.help {
                r.y += scene::card(
                    ui,
                    r,
                    "update",
                    w,
                    &self.preferences,
                    &mut self.commands.film,
                    true,
                );
                if let Some(cmd) = self
                    .session
                    .commands
                    .catalog()
                    .and_then(|c| c.command("update"))
                {
                    let player = state
                        .usage
                        .get_or_insert_with(|| super::film::Player::new(cmd, w, &self.preferences));
                    let dark = t.page == look::window(true).page;
                    player.draw(ui, &mut r, w, dark, !self.hidden && self.dialog.is_none());
                }
            }
            if !u.running() {
                if button(
                    ui,
                    Id::of("check-update"),
                    r,
                    w.t("update.again"),
                    Kind::Soft,
                ) {
                    self.session.check_update(true);
                    top = true;
                    ui.repaint();
                }
                r.y += 42.;
            }
            let mut auto = self.session.updates.automatic;
            let mut switch = r.with_h(28.);
            if podbag_ui::widgets::switch::switch(
                ui,
                Id::of("automatic-update"),
                switch.cut_left(40.),
                &mut auto,
                true,
            ) {
                self.session.set_automatic(auto);
            }
            r.y += look::paragraph(
                ui,
                (r.x + 52., r.y + 4.),
                r.w - 52.,
                w.t("update.automatic"),
                ui.style(),
                t.ink,
            )
            .max(24.);
            r.y + 34. - area.y
        });
        if let Some(place) = install {
            self.session.start_update(false, place);
            top = true;
            ui.repaint()
        }
        if top {
            scroll.to_top()
        }
        self.updater.scroll = scroll;
        if let Some(place) = jump {
            self.feature_place(ui, place)
        }
    }
}

impl State {
    fn films(&mut self, ui: &mut Ui, frames: &[(Rect, &Film)], w: Words, dark: bool, shown: bool) {
        let clip = ui.p.current_clip();
        let middle = clip.y + clip.h / 2.;
        let nearest = frames
            .iter()
            .enumerate()
            .filter(|(_, (r, _))| shown && r.intersect(&clip).h > 0.)
            .min_by_key(|(_, (r, _))| ((r.y + r.h / 2. - middle).abs() * 10.) as u32)
            .map(|(i, _)| i);
        if nearest != self.visible {
            self.visible = nearest;
            self.last = None;
            self.paused = false;
            self.time = 0.;
        }
        let reduced = *self
            .reduced
            .get_or_insert_with(crate::settings::reduced_motion);
        for (i, (r, film)) in frames.iter().enumerate() {
            if r.intersect(&clip).h <= 0. {
                continue;
            }
            let mut time = film.scene.length;
            ui.p.rounded(*r, 10., ui.theme.sunken);
            if !reduced && Some(i) == nearest {
                if sidebar::hit(
                    ui,
                    Id::of(("news-film", i)),
                    *r,
                    w.t(if self.paused {
                        "film.play"
                    } else {
                        "film.pause"
                    }),
                ) {
                    self.paused = !self.paused;
                    self.last = None;
                    ui.repaint()
                }
                if !self.paused && self.example.is_none() {
                    if let Some(last) = self.last.replace(ui.now()) {
                        let elapsed = ui.now().saturating_duration_since(last).as_secs_f64();
                        if elapsed < 0.5 {
                            self.time = (self.time + elapsed) % film.scene.length;
                        }
                    }
                    ui.repaint_at(ui.now() + Duration::from_millis(17));
                }
                time = self.example.unwrap_or(self.time);
            }
            scene::news_frame(ui, r.center(r.h / 0.48, r.h), film, time, dark);
        }
    }
}

fn progress(ui: &mut Ui, r: &mut Rect, w: Words, step: usize, u: &updates::Updates) {
    let (bytes, total) = (u.bytes, u.total);
    let t = ui.theme;
    let mut rows = r.with_h(148.);
    ui.p.rounded(rows, 10., t.sunken);
    rows = rows.pad(15., 12.);
    for i in 0..STEPS.len() {
        let key = u.step_key(i);
        let mut line = rows.cut_top(28.);
        let ink = if i == step { t.ink } else { t.muted };
        ui.label(
            line.cut_left(22.),
            if i < step {
                "✓"
            } else if i == step {
                "›"
            } else {
                "·"
            },
            ui.style(),
            if i < step { t.green } else { ink },
        );
        if i == 0 && step == 0 {
            let size = format!("{} / {} MB", bytes / 1_000_000, total.div_ceil(1_000_000));
            let style = ui.style().with_size(12.);
            let width = ui.text(&size, style).width.ceil() + 2.;
            ui.label(line.cut_right(width), &size, style, t.muted);
            line.cut_right(12.);
        }
        ui.label(
            line,
            w.t(key),
            ui.style().weight(if step == i { 600 } else { 400 }),
            ink,
        );
    }
    let track = rows.cut_bottom(4.);
    let fraction = if step == 0 {
        bytes as f32 / total.max(1) as f32
    } else {
        0.4
    };
    ui.p.rounded(track, 2., t.line);
    ui.p.rounded(
        track.with_w(track.w * (step as f32 + fraction.min(1.)) / 4.),
        2.,
        t.ink,
    );
    r.y += 158.;
}

#[cfg(test)]
mod tests {
    use super::*;
    use podbag_ui::testing::Harness;
    use podbag_ui::ui::UiView;

    #[test]
    fn one_button_runs_in_the_background_and_cancel_survives_navigation() {
        let mut d = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        d.sample_update("ready", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 1000., 660.);
        assert!(h.shows("New version 0.5.3 is ready"));
        h.click_id(Id::of("install-now"));
        assert!(h.hitbox(Id::of("cancel-update")).is_some());
        h.view_mut().app.close_commands();
        h.repaint();
        assert!(h.view().app.session.updates.running());
        h.view_mut().app.open_group("update");
        h.repaint();
        h.click_id(Id::of("cancel-update"));
        assert!(!h.view().app.session.updates.running());
    }

    #[test]
    fn a_current_version_matches_the_first_tab() {
        let mut d = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        d.sample_update("latest", 0, 0.);
        let h = Harness::new(UiView::new(d), 500., 660.);
        assert!(h.shows("Up to date · 0.5.3"));
        assert_eq!(h.view().app.session.updates.editions[0].version, "0.5.3");
    }

    #[test]
    fn a_single_update_entry_stays_after_dismissing_the_card() {
        let mut d = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        d.sample_update("card", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 1000., 1400.);
        h.click_id(Id::of("update-later"));
        assert!(h.hitbox(Id::of("update-card")).is_none());
        assert!(h.hitbox(Id::of(("manage", "update"))).is_some());
        assert!(h.hitbox(Id::of("manage-update")).is_none());
    }

    #[test]
    fn update_links_open_work_and_ssh_without_running_a_command() {
        let host = Arc::new(crate::mock::Mock::interactive());
        let mut d = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        d.sample_update("latest", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 1000., 1800.);
        h.click_id(Id::of(("go-feature", 1usize)));
        assert!(h.view().app.work_open());
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        h.click_id(Id::of(("go-feature", 2usize)));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("ssh".into()));
        assert!(host.asked().is_empty());
    }

    #[test]
    fn selecting_a_release_and_opening_its_page_runs_no_command() {
        let host = Arc::new(crate::mock::Mock::interactive());
        let mut d = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        d.sample_update("ready", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 735., 660.);
        h.click_id(Id::of(("edition", 1usize)));
        assert!(h.shows("Terminals open inside the app"));
        h.click_id(Id::of(("go-feature", 0usize)));
        assert_eq!(h.view().app.nav.page(), &Page::Sandbox);
        assert!(host.asked().is_empty());
        assert_eq!(h.view().app.updater.selected, 1);
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        assert!(h.shows("Terminals open inside the app"));
        h.click_id(Id::of(("edition", 1usize)));
        h.press_key(podbag_ui::KeyPress::named(NamedKey::ArrowRight));
        assert_eq!(h.view().app.updater.selected, 2);
    }
}
