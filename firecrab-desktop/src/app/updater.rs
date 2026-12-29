mod arrival;
use super::*;
use crate::look::grid::Caption;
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

fn progress(ui: &mut Ui, at: Rect, u: &updates::Updates) {
    if let Some(fraction) = u.progress() {
        super::meter::bar(ui, at, Some(fraction), u.step != Some(0));
    }
}

impl Desktop {
    /// Select a sample page for the offscreen picture harness.
    pub fn sample_update(&mut self, state: &str, index: usize, offset: f32) {
        if !self.session.sample {
            return;
        }
        self.open_group("update");
        let live = state.strip_suffix("-busy");
        let state = live.unwrap_or(state);
        self.updater = State {
            selected: index,
            example: Some(6.),
            sample_busy: matches!(state, "busy" | "wait") || live.is_some() && state != "app",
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
            news::CURRENT
        } else {
            "0.5.3"
        }
        .into();
        u.latest = (u.current != news::CURRENT).then(|| news::CURRENT.into());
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

    fn update_work(&self) -> Option<String> {
        if self.updater.sample_busy {
            updates::work(self.words, (2, 1, 0), self.session.updates.waiting)
        } else if self.updater.example.is_some() {
            None
        } else {
            self.session.update_work()
        }
    }

    pub(super) fn update_sidebar(&mut self, ui: &mut Ui, side: &mut Rect) {
        let u = &self.session.updates;
        if !u.card(updates::now()) {
            return;
        }
        let w = self.words;
        let compact = side.h < 455.;
        let at = side.cut_bottom(if compact { 48. } else { 86. }).pad(9., 4.);
        ui.p.bordered(at, 9., ui.theme.page, 1., ui.theme.line);
        let mut body = at.pad(10., 7.);
        let mut row = body.cut_top(24.);
        let dismiss = !u.running()
            && look::icon_button(
                ui,
                Id::of("update-later"),
                row.cut_right(22.).center_v(22.),
                Icon::Close,
                w.t("update.later"),
                false,
                true,
            );
        let version = u.latest.as_deref().unwrap_or(&u.current);
        let status = if u.running() {
            u.status_with_work(w, self.update_work().as_deref())
        } else {
            String::new()
        };
        let title = if compact && u.running() {
            &status
        } else {
            version
        };
        let style = ui.style().weight(600).with_size(13.);
        let tip = sidebar::row_label(ui, Some(row), title, style, ui.theme.ink);
        let mut visit = sidebar::hit(ui, Id::of("update-link"), row, tip);
        if !compact {
            let at = body.cut_bottom(30.);
            if u.running() {
                let style = ui.style().with_size(12.);
                let tip = sidebar::row_label(ui, Some(at), &status, style, ui.theme.muted);
                visit |= sidebar::hit(ui, Id::of("update-card"), at, tip);
            } else {
                let label = if u.manual {
                    "update.look"
                } else {
                    "command.update.name"
                };
                let selected = matches!(self.nav.page(), Page::Manage(key) if key == "update");
                visit |= look::button(
                    ui,
                    Id::of("update-card"),
                    at,
                    w.t(label),
                    if selected { Kind::Quiet } else { Kind::Strong },
                    true,
                );
            }
        }
        progress(ui, at.pad(7., 0.), u);
        if dismiss {
            self.session.updates.later(updates::now());
            ui.repaint()
        } else if visit {
            self.open_group("update");
            ui.focus(None);
            ui.repaint()
        }
    }

    pub(super) fn newest_edition(&mut self) {
        self.updater.selected = 0;
        self.updater.notes = false;
        self.updater.scroll.to_top();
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
            "accounts" => self.nav.manage("ai.accounts"),
            "ssh-keys" => self.open_group("ssh"),
            "usage" => self.nav.usage(),
            "kernels" => self.open_group("kernel"),
            "images" => self.open_group("image"),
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

    fn update_menu(&mut self, ui: &mut Ui, at: Rect) {
        let w = self.words;
        let u = &self.session.updates;
        let check = Id::of("check-update");
        let auto = Id::of("automatic-update");
        let other = Id::of("update-other");
        let help = Id::of("how-update");
        let entries = [
            Entry::new(check, w.t("update.again"), !u.running()),
            Entry {
                checked: Some(u.automatic),
                ..Entry::new(auto, w.t("update.automatic"), true)
            },
            Entry {
                line_above: true,
                checked: Some(self.updater.notes),
                ..Entry::new(other, w.t("update.other"), !u.editions.is_empty())
            },
            Entry {
                checked: Some(self.updater.help),
                ..Entry::new(help, w.t("update.how"), true)
            },
        ];
        if let Some(choice) = look::menu(
            ui,
            Id::of("update-menu"),
            at,
            (Icon::More, w.t("word.more")),
            &entries,
            self.appearance,
            &mut self.menu,
        ) {
            if choice == check {
                self.session.check_update(true);
            } else if choice == auto {
                self.session.set_automatic(!u.automatic);
            } else if choice == other {
                self.updater.notes = !self.updater.notes;
                self.updater.help = false;
            } else if choice == help {
                self.updater.help = !self.updater.help;
                self.updater.notes = false;
            }
            ui.repaint();
        }
    }

    fn update_heading(&mut self, ui: &mut Ui, r: &mut Rect, check: &str) {
        let w = self.words;
        let t = ui.theme;
        let menu = Rect::new(r.right() - 28., r.y + 16., 28., 28.);
        self.update_menu(ui, menu);
        let u = &self.session.updates;
        let active = u.latest.is_some() && !u.running();
        let cancel = u.cancellable();
        let work = self.update_work().filter(|_| u.latest.is_some());
        let wait = active && work.is_some();
        let label = if cancel {
            w.t("word.cancel")
        } else {
            u.action(w)
        };
        let title = u.title(w);
        let title_style = ui.style().with_size(16.).weight(650);
        let title_width = ui.text(&title, title_style).width.ceil() + 2.;
        let mut at = r.with_h(60.);
        let mut line = at;
        line.cut_right(40.);
        let action_width = if active || cancel {
            look::button_width(ui, label)
        } else {
            0.
        };
        let wait_width = if wait {
            look::button_width(ui, w.t("update.wait")) + 6.
        } else {
            0.
        };
        let below = line.w < title_width + action_width + wait_width + 8.;
        let status = u.status_with_work(w, work.as_deref());
        let width = ui.text(&status, ui.style()).width.ceil();
        let inline =
            line.w > title_width + width + 24. + if below { 0. } else { action_width + wait_width };
        ui.caption(line.cut_left(title_width), &title, title_style, t.ink);
        let color = if work.is_some() { t.amber } else { t.muted };
        if inline {
            line.cut_left(12.);
            ui.caption(line, &status, ui.style(), color);
        } else if !status.is_empty() {
            let text = look::paragraph(
                ui,
                (at.x, at.bottom() - 6.),
                at.w,
                &status,
                ui.style(),
                color,
            );
            at.h += text + 6.;
        }
        let mut actions = if below {
            at.h += 38.;
            Rect::new(at.x, at.bottom() - 38., at.w, 30.)
        } else {
            r.with_h(60.).inset(0., 0., 40., 0.).center_v(30.)
        };
        let button = actions.cut_right(action_width);
        let later = wait.then(|| actions.cut_right(wait_width).inset(0., 0., 6., 0.));
        progress(ui, at, u);
        r.y = at.bottom();
        if !check.is_empty() {
            r.y += look::paragraph(
                ui,
                (r.x, r.y),
                r.w,
                check,
                ui.style(),
                if self.session.update_problem() {
                    t.red
                } else {
                    t.muted
                },
            ) + 6.;
        }
        if let Some(message) = &u.failure {
            r.y += look::paragraph(ui, (r.x, r.y), r.w, message, ui.style(), t.red) + 6.;
        }
        if u.command || u.manual_command.is_some() {
            let message = if let Some(command) = &u.manual_command {
                format!("{} {command}", w.t("update.hand"))
            } else {
                w.t("update.hand").to_owned()
            };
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
        if cancel {
            if look::button(
                ui,
                Id::of("cancel-update"),
                button,
                label,
                Kind::Quiet,
                true,
            ) {
                self.session.cancel_update();
                ui.repaint();
            }
        } else if active {
            let id = Id::of("install-now");
            if u.replacing_app() {
                ui.tooltip(id, button, w.t("update.notice"));
            }
            if look::button(ui, id, button, label, Kind::Strong, true) {
                if u.download {
                    if !self.session.sample {
                        let _ = menu::page(updates::DOWNLOAD, w);
                    }
                } else {
                    self.session.start_update(false);
                }
                ui.repaint();
            } else if later.is_some_and(|at| {
                look::button(
                    ui,
                    Id::of("wait-update"),
                    at,
                    w.t("update.wait"),
                    Kind::Quiet,
                    true,
                )
            }) {
                self.session.start_update(true);
                ui.repaint();
            }
        }
    }

    pub(super) fn update_page(&mut self, ui: &mut Ui, area: Rect) {
        let mut scroll = std::mem::take(&mut self.updater.scroll);
        let mut jump = None;
        scroll_view(ui, Id::of("updates"), area, &mut scroll, |ui, area| {
            let mut r = area;
            let w = self.words;
            let t = ui.theme;
            let card = self.session.panel("update").unwrap_or_default();
            let u = &self.session.updates;
            let show_check = !u.running()
                && !u.done
                && (self.session.update_problem()
                    || u.automatic && card.title == w.t("update.checking"));
            self.update_heading(ui, &mut r, if show_check { &card.title } else { "" });
            let u = &self.session.updates;
            let state = &mut self.updater;
            if state.help {
                let mut head = r.with_h(36.);
                scene::title(
                    ui,
                    &mut head,
                    "update",
                    w,
                    &self.preferences,
                    &mut self.commands.film,
                );
                if let Some(cmd) = self
                    .session
                    .commands
                    .catalog()
                    .and_then(|c| c.command("update"))
                {
                    state
                        .usage
                        .get_or_insert_with(|| super::film::Player::new(cmd, w, &self.preferences))
                        .title_button(ui, &mut head, w);
                }
                ui.label(head, w.t("update.how"), ui.style().weight(600), t.ink);
                r.y += head.h;
                r.y += scene::card(ui, r, w, &mut self.commands.film, true);
                if let Some(player) = &mut state.usage {
                    let dark = t.page == look::window(true).page;
                    player.draw(ui, &mut r, w, dark, !self.hidden && self.dialog.is_none());
                }
            }
            if !u.editions.is_empty() {
                state.selected = state.selected.min(u.editions.len() - 1);
                let mut row = r.with_h(42.);
                let visible = (row.w / 72.).floor().max(1.) as usize;
                let first = state.selected.saturating_sub(visible - 1);
                for (i, edition) in u.editions.iter().enumerate().skip(first).take(visible) {
                    let id = Id::of(("edition", i));
                    let at = row.cut_left(72.);
                    let selected = i == state.selected;
                    let style = ui.style().weight(if selected { 600 } else { 400 });
                    let text = cut(ui, &edition.version, 54., style);
                    let text_width = ui.text(&text, style).width.ceil();
                    ui.label(at, &text, style, if selected { t.ink } else { t.muted });
                    if selected {
                        ui.p.fill(at.with_w(text_width).with_h(2.).translate(0., 40.), t.ink)
                    }
                    if news::number(&edition.version) > news::number(&u.current) {
                        ui.p.rounded(
                            Rect::new(at.x + text_width + 5., at.y + 15., 6., 6.),
                            3.,
                            t.red,
                        )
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
                r.y += 42.;
                let edition = &u.editions[state.selected];
                let future = news::number(&edition.version) > news::number(&u.current);
                let mut frames = vec![];
                let mut show = |ui: &mut Ui, r: &mut Rect, i: usize| {
                    let feature = edition.features.get(i).or(edition.other.as_ref()).unwrap();
                    ui.p.fill(r.with_h(1.), t.line);
                    r.y += 18.;
                    let go = w.t("update.go");
                    let action = feature.place.filter(|_| !u.running() && !future);
                    let mut line = r.with_h(30.);
                    let right = action.map(|_| line.cut_right(look::button_width(ui, go)));
                    let style = ui.style().weight(600).with_size(14.5).line_height(21.);
                    let height = look::paragraph(
                        ui,
                        (line.x, line.y + 4.),
                        line.w,
                        &feature.title,
                        style,
                        t.ink,
                    );
                    let tip = Id::of(("feature-title", state.selected, i));
                    let title = line.with_h(height.max(30.));
                    ui.p.hitbox(title, tip, CursorIcon::Default);
                    ui.tooltip(tip, title, &feature.sentence);
                    if let (Some(at), Some(place)) = (right, action)
                        && look::button(ui, Id::of(("go-feature", i)), at, go, Kind::Quiet, true)
                    {
                        jump = Some(place);
                    }
                    r.y += (height + 8.).max(30.) + 8.;
                    if let Some(film) = &feature.film {
                        let h = (r.w * 0.48).min(322.);
                        frames.push((r.with_h(h), film));
                        r.y += h;
                    }
                    r.y += 18.;
                };
                let has_notes = state.selected == 0 && !card.notes.is_empty();
                let notes = if has_notes {
                    card.notes
                } else {
                    crate::session::panel::update::notes(
                        news::changelog(&edition.version)
                            .and_then(|s| s.split_once('\n'))
                            .map_or("", |(_, notes)| notes),
                    )
                };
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
                for i in 0..edition.features.len() {
                    show(ui, &mut r, i);
                }
                if edition.known && edition.features.is_empty() && edition.other.is_none() {
                    let text = if has_notes && u.latest.is_some() {
                        ""
                    } else {
                        w.t("update.repairs")
                    };
                    r.y +=
                        look::paragraph(ui, (r.x, r.y + 8.), r.w, text, ui.style(), t.muted) + 14.;
                }
                let dark = t.page == look::window(true).page;
                state.films(ui, &frames, w, dark, !self.hidden && self.dialog.is_none());
            }
            r.y + 30. - area.y + self.foot
        });
        self.updater.scroll = scroll;
        if self.updater.help {
            self.save_command_guide();
            if let Some(folded) = self.updater.usage.as_mut().and_then(|p| p.choice.take()) {
                self.save(menu::Preference::Fold("update".into(), folded));
            }
        }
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
        assert!(h.shows(&format!("0.5.3 → {}", news::CURRENT)));
        assert!(h.shows("59 MB"));
        assert!(h.hitbox(Id::of(("go-feature", 0usize))).is_none());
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
    fn the_update_menu_keeps_all_four_controls_and_the_explicit_wait_choice() {
        let mut d = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        d.sample_update("busy", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 500., 850.);
        assert!(h.shows("2 terminals and 1 AI task will end"));
        assert!(h.hitbox(Id::of("check-update")).is_none());
        h.click_id(Id::of("update-menu"));
        for key in [
            "check-update",
            "automatic-update",
            "update-other",
            "how-update",
        ] {
            assert!(h.hitbox(Id::of(key)).is_some(), "{key}");
        }
        h.click_id(Id::of("automatic-update"));
        assert!(!h.view().app.session.updates.automatic);
        h.click_id(Id::of("update-menu"));
        h.click_id(Id::of("update-other"));
        assert!(h.view().app.updater.notes);
        let wait = h.hitbox(Id::of("wait-update")).unwrap();
        let install = h.hitbox(Id::of("install-now")).unwrap();
        assert!(wait.right() <= install.x);
        h.click_id(Id::of("wait-update"));
        assert!(h.view().app.session.updates.waiting);
        assert!(h.hitbox(Id::of("cancel-update")).is_some());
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
        assert!(h.shows(news::CURRENT));
        assert!(h.shows("Newest version"));
        assert!(h.hitbox(Id::of("install-now")).is_none());
        assert_eq!(
            h.view().app.session.updates.editions[0].version,
            news::CURRENT
        );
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
    fn update_links_open_usage_kernels_and_images_without_a_sandbox_and_return() {
        let host = Arc::new(crate::mock::Mock::new(Ok(Snapshot::default())));
        let mut d = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        d.sample_update("latest", 0, 0.);
        let mut h = Harness::new(UiView::new(d), 1000., 1600.);
        for (i, page) in [
            Page::Usage,
            Page::Manage("kernel".into()),
            Page::Manage("image".into()),
        ]
        .into_iter()
        .enumerate()
        {
            h.click_id(Id::of(("go-feature", i)));
            assert_eq!(h.view().app.nav.page(), &page);
            h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
            assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        }
        assert!(host.asked().is_empty());
    }

    #[test]
    fn update_links_open_work_and_ssh_without_running_a_command() {
        let host = Arc::new(crate::mock::Mock::interactive());
        let mut d = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        d.sample_update("latest", 0, 0.);
        d.session.updates.current = "0.5.3".into();
        d.session.updates.reload(Words::EN);
        let link = |place| {
            let index = d.session.updates.editions[0]
                .features
                .iter()
                .position(|feature| feature.place == Some(place))
                .unwrap();
            Id::of(("go-feature", index))
        };
        let (overview, accounts, ssh, terminal) = (
            link("overview"),
            link("accounts"),
            link("ssh-keys"),
            link("terminal"),
        );
        // Earlier release documents can still link directly to Work.
        d.session.updates.editions[0].features[0].place = Some("work");
        let work = Id::of(("go-feature", 0usize));
        let mut h = Harness::new(UiView::new(d), 1000., 2400.);
        h.click_id(accounts);
        assert_eq!(h.view().app.nav.page(), &Page::Manage("ai.accounts".into()));
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        h.click_id(terminal);
        assert_eq!(h.view().app.nav.section("1"), Section::Terminal);
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        h.click_id(overview);
        assert_eq!(h.view().app.nav.page(), &Page::Sandbox);
        assert_eq!(h.view().app.nav.section("1"), Section::Overview);
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        h.click_id(work);
        assert!(h.view().app.work_open());
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        h.click_id(ssh);
        assert_eq!(h.view().app.nav.page(), &Page::Manage("ssh".into()));
        assert!(host.asked().is_empty());
    }

    #[test]
    fn selecting_a_release_and_opening_its_page_runs_no_command() {
        let host = Arc::new(crate::mock::Mock::interactive());
        let mut d = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
        d.sample_update("ready", 0, 0.);
        let terminals = d
            .session
            .updates
            .editions
            .iter()
            .position(|e| e.version == "0.5.2")
            .unwrap();
        let mut h = Harness::new(UiView::new(d), 735., 660.);
        h.click_id(Id::of(("edition", terminals)));
        assert!(h.shows("Terminals open inside the app"));
        h.click_id(Id::of(("go-feature", 0usize)));
        assert_eq!(h.view().app.nav.page(), &Page::Sandbox);
        assert!(host.asked().is_empty());
        assert_eq!(h.view().app.updater.selected, terminals);
        h.press_key(podbag_ui::KeyPress::named(NamedKey::Escape));
        assert_eq!(h.view().app.nav.page(), &Page::Manage("update".into()));
        assert!(h.shows("Terminals open inside the app"));
        h.click_id(Id::of(("edition", terminals)));
        h.press_key(podbag_ui::KeyPress::named(NamedKey::ArrowRight));
        assert_eq!(h.view().app.updater.selected, terminals + 1);
    }
}
