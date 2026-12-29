//! The three agent pages share the sandbox's chats, questions and permissions.

mod accounts;

use super::*;
use crate::ai::{self, Availability, Head, Provider, View, view};
use crate::look::grid::Caption;
use crate::scene::Films;
use crate::session::AccountAction;
use chat::{Setup, choices, mark, right, tone};
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub(super) struct Pages {
    pub all: Option<scene::Card>,
    pub new: Option<scene::Card>,
    pub scope: Option<scene::Card>,
    scope_folders: bool,
    scope_notes: bool,
    screen_notes: bool,
    pub accounts: Option<scene::Card>,
    form: accounts::Form,
    scroll: ScrollState,
    page: Option<Text>,
    results: ScrollState,
}

fn quiet(ui: &mut Ui, r: &mut Rect, text: &str) {
    let style = ui.style().with_size(12.5).line_height(19.);
    r.y += look::paragraph(ui, (r.x, r.y), r.w, text, style, ui.theme.muted) + 7.;
}

fn info(ui: &mut Ui, id: Id, at: Rect, tip: &str) -> bool {
    let circle = at.with_w(15.).center_v(15.);
    ui.p.bordered(
        circle,
        7.5,
        podbag_ui::Color::TRANSPARENT,
        1.,
        ui.theme.muted,
    );
    ui.caption(
        circle.center(4., 15.),
        "i",
        ui.style().with_size(11.).weight(600),
        ui.theme.muted,
    );
    sidebar::hit(ui, id, circle.pad(-5., -5.), tip)
}

fn login_key(p: Provider) -> Text {
    if p.first() == Provider::Codex {
        "ai.login_browser"
    } else {
        "ai.login"
    }
}

fn reach_icon(reach: ai::Reach) -> Icon {
    match reach {
        ai::Reach::Screen => Icon::Monitor,
        ai::Reach::Command => Icon::Prompt,
        ai::Reach::File => Icon::Doc,
        ai::Reach::Container => Icon::Box,
        ai::Reach::App => Icon::Win,
        ai::Reach::Internet => Icon::Globe,
        ai::Reach::Port => Icon::Plug,
        ai::Reach::Sandbox => Icon::Power,
    }
}

fn text(ui: &mut Ui, r: &mut Rect, value: &str) {
    r.y += look::paragraph(
        ui,
        (r.x, r.y),
        r.w,
        value,
        ui.style().line_height(19.),
        ui.theme.ink2,
    ) + 6.;
}

fn flat_action(ui: &mut Ui, id: Id, r: Rect, label: &str) -> bool {
    let width = look::button_width(ui, label);
    let at = r.with_w(width).with_h(28.).translate(-12., 0.);
    look::button(ui, id, at, label, Kind::Quiet, true)
}

fn install_notice(ui: &mut Ui, r: &mut Rect, info: &ai::setup::Install, w: Words) {
    text(
        ui,
        r,
        &w.fill(
            "ai.install.notice",
            &[("size", info.size), ("url", info.host)],
        ),
    );
}

fn address(ui: &mut Ui, r: &mut Rect, id: Id, value: &str) {
    r.y += selectable_text(
        ui,
        id,
        Point::new(r.x, r.y),
        r.w,
        value,
        ui.style().with_size(12.),
        ui.theme.ink2,
    ) + 6.;
}

impl Desktop {
    pub(super) fn agent_page(&self) -> Option<Text> {
        if let Page::Manage(group) = self.nav.page() {
            ["ai.all", "ai.scope", "ai.accounts"]
                .into_iter()
                .find(|key| key == group)
        } else {
            None
        }
    }

    pub(super) fn agent_links(&mut self, ui: &mut Ui, list: &mut Rect, narrow: bool) {
        let dark = self.dark(ui);
        let count = self.session.ai.as_ref().map_or(0, ai::Desk::waiting);
        for (key, icon) in [
            ("ai.all", Icon::BulletList),
            ("ai.scope", Icon::Shield),
            ("ai.accounts", Icon::Account),
        ] {
            let id = Id::of(("ai", key));
            let text = self.words.t(key);
            let row = if narrow {
                list.with_h(34.).center(36., 34.)
            } else {
                list.with_h(30.).pad(10., 0.)
            };
            let lit = self.agent_page() == Some(key);
            let ink = sidebar::highlight(ui, id, row, lit, dark);
            let mut line = row.pad(10., 0.);
            let icon_area = if narrow {
                row.center(18., 18.)
            } else {
                line.cut_left(15.).center_v(15.)
            };
            ui.p.icon(icon.id(), icon_area, ink);
            if key == "ai.all" && count > 0 {
                if narrow {
                    ui.p.rounded(
                        Rect::new(row.right() - 9., row.y + 3., 7., 7.),
                        4.,
                        ui.theme.amber,
                    );
                } else {
                    let badge = line.cut_right(24.).center(19., 17.);
                    ui.p.rounded(badge, 8., ui.theme.amber);
                    let label = count.to_string();
                    let style = ui.style().with_size(11.);
                    let width = ui.text(&label, style).width.ceil();
                    ui.label(badge.center(width, 17.), &label, style, ui.theme.page);
                }
            }
            let style = ui.style().weight(if lit { 500 } else { 400 });
            let tip = sidebar::row_label(
                ui,
                (!narrow).then(|| line.inset(9., 0., 0., 0.)),
                text,
                style,
                ink,
            );
            if sidebar::hit(ui, id, row, tip) {
                self.nav.manage(key);
                ui.open_popup(None);
                ui.focus(None);
                ui.repaint();
            }
            list.y += if narrow { 37. } else { 31. };
        }
    }

    fn guide_card(&mut self, key: Text) -> Option<&mut scene::Card> {
        let films = Films {
            accounts: self.session.film_accounts(),
            folder: self.session.snapshot().is_some_and(|s| s.abilities.folder),
        };
        let pages = &mut self.chats.pages;
        if pages.scope_folders != films.folder {
            pages.scope = None;
            pages.scope_folders = films.folder;
        }
        let (name, other, slot) = match key {
            "ai.scope" => ("ai/ctl", "use/ctl", &mut pages.scope),
            "ai.accounts" => ("ai/acct", "use/acct", &mut pages.accounts),
            "ai.new_chat" => ("ai/all", "use/all", &mut pages.new),
            _ => ("ai/all", "use/all", &mut pages.all),
        };
        if slot.is_none()
            && let Some(scene) = films.scene(name, false)
        {
            *slot = Some(scene::Card::new(
                scene,
                films.scene(other, false),
                &self.preferences,
            ));
            if key == "ai.new_chat"
                && !self.preferences.open_films.contains("scene.all")
                && let Some(card) = slot
            {
                card.folded = true;
            }
        }
        slot.as_mut()
    }

    pub(super) fn guide_title(&mut self, ui: &mut Ui, head: &mut Rect, key: Text) -> bool {
        let words = self.words;
        if self.chats.lack.is_none()
            && let Some(card) = self.guide_card(key)
        {
            let folded = card.folded;
            card.title_button(ui, head, words);
            return folded && !card.folded;
        }
        false
    }

    // Allow the last controls to scroll above the question card.
    pub(super) fn guide_tail(&self) -> f32 {
        if self.agent_page() != Some("ai.all")
            && self.session.ai.as_ref().is_some_and(|d| d.waiting() != 0)
        {
            110.
        } else {
            18.
        }
    }

    pub(super) fn ai_guide(&mut self, ui: &mut Ui, r: &mut Rect, key: Text) {
        let dark = self.dark(ui);
        let words = self.words;
        let visible = !self.hidden && !self.quitting && self.dialog.is_none();
        let Some(card) = self.guide_card(key) else {
            return;
        };
        let height = card.draw(ui, *r, words, dark, visible);
        if height > 0. {
            r.y += height + 14.;
        }
        let fold = card.take_fold();
        if let Some(key) = card.take_seen() {
            self.save(menu::Preference::Watched(key));
        }
        if let Some((key, folded)) = fold {
            self.save(menu::Preference::Fold(key, folded));
        }
    }

    fn live_chats(&self) -> Vec<Head> {
        let Some(d) = &self.session.ai else {
            return vec![];
        };
        let mut heads = self
            .session
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .flat_map(|vm| d.chats(&vm.id))
            .filter(|h| h.phase.running())
            .cloned()
            .collect::<Vec<_>>();
        heads.sort_by_key(|h| (h.asks == 0, std::cmp::Reverse(h.changed)));
        heads
    }

    pub(super) fn stop_chats(&mut self, ui: &mut Ui) -> Option<Dialog> {
        let ids = self.chats.stop_all.take()?;
        let w = self.words;
        let mut answer = (false, false);
        let escape = dialog(ui, Id::of("stop-chats-dialog"), 420., |ui, r| {
            let y = r.y + title(ui, r, &w.count("ai.all.confirm", ids.len() as u64));
            answer = self.confirm(ui, r, y, w.t("ai.all.stop"), Kind::Danger, true);
            y - r.y + 34.
        });
        if answer.0 {
            for id in ids {
                self.tell(|d| d.stop(&id));
            }
        } else if !answer.1 && !escape {
            self.chats.stop_all = Some(ids);
            return Some(Dialog::StopChats);
        }
        None
    }

    pub(super) fn paint_agents(&mut self, ui: &mut Ui, mut area: Rect, key: Text) {
        let w = self.words;
        let mut head = column(area.cut_top(TABS));
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(CAPTION * 3.);
        }
        let reveal = self.guide_title(ui, &mut head, key);
        if key == "ai.all" {
            let ids = self
                .session
                .ai
                .as_ref()
                .map_or_else(Vec::new, ai::Desk::quit);
            if right(
                ui,
                &mut head,
                Id::of("ai.all.stop"),
                w.t("ai.all.stop"),
                Kind::Soft,
                !ids.is_empty(),
            ) {
                self.chats.stop_all = Some(ids);
                self.dialog = Some(Dialog::StopChats);
                ui.focus(None);
                ui.repaint();
            }
        } else if matches!(key, "ai.scope" | "ai.accounts")
            && let Some(s) = self.session.snapshot()
            && !s.vms.is_empty()
        {
            let mut vms = s.vms.iter().collect::<Vec<_>>();
            vms.sort_by_key(|v| v.state != VmState::Running);
            let items = vms
                .iter()
                .map(|v| Item::Option(&v.name))
                .collect::<Vec<_>>();
            let i = vms
                .iter()
                .position(|v| self.is_chosen(v))
                .unwrap_or_default();
            if let Some(pick) = podbag_ui::widgets::select::select_with(
                ui,
                Id::of(if key == "ai.scope" {
                    "scope-sandbox"
                } else {
                    "provider-sandbox"
                }),
                head.cut_right(146.).center_v(28.),
                &items,
                i,
                true,
                |ui, i, line| {
                    self.sandbox_logo(ui, line.cut_left(24.).with_w(16.).center_v(16.), vms[i])
                },
            ) {
                let vm = vms[pick].id.clone();
                self.session.choose(vm);
                ui.repaint();
            }
        }
        if key == "ai.accounts" {
            head.cut_right(8.);
            let filter = self.chats.pages.form.filter.get_or_insert_with(|| {
                TextInput::new(
                    Id::of("provider-search"),
                    w.t("ai.find_provider"),
                    ui.style(),
                    ui.theme.ink,
                )
            });
            let width = ui
                .text(
                    &look::isolate(w.t(key)),
                    ui.style().with_size(14.).weight(600),
                )
                .width
                .ceil()
                + 1.;
            let search = if head.w < width + 32. + 165. {
                column(area.cut_top(38.)).center_v(29.)
            } else {
                head.cut_right((head.w - width - 32.).min(220.))
                    .center_v(29.)
            };
            if text_field(ui, filter, search, Some(Icon::Search.id()), true) {
                self.chats.pages.scroll.to_top();
                ui.repaint();
            }
            head.w = width.min((head.w - 32.).max(0.));
            let lock = head.translate(head.w + 8., 0.).with_w(18.).center_v(15.);
            if let Some(mark) = crate::marks::Mark::named("lock") {
                mark.paint(ui.p, lock, self.dark(ui), ui.theme.muted);
            }
            ui.tooltip(Id::of("account-lock"), lock, w.t("ai.sandbox_keys"));
            ui.tooltip(Id::of("account-title"), head, w.t("ai.sandbox_keys"));
        }
        ui.caption(
            head,
            w.t(key),
            ui.style().with_size(14.).weight(600),
            ui.theme.ink,
        );
        if self.chats.pages.page != Some(key) {
            self.chats.pages.scroll.to_top();
            self.chats.pages.page = Some(key);
        }
        let mut scroll = std::mem::take(&mut self.chats.pages.scroll);
        scroll_view(ui, Id::of(("agents", key)), area, &mut scroll, |ui, r| {
            let mut at = column(r);
            at.y += 14.;
            if let Some(lack) = &self.chats.lack {
                text(ui, &mut at, &lack.message(w));
            } else {
                match key {
                    "ai.scope" => self.scope(ui, &mut at),
                    "ai.accounts" => self.accounts(ui, &mut at),
                    _ => self.all_chats(ui, &mut at),
                }
                self.ai_guide(ui, &mut at, key);
            }
            at.y - r.y + self.guide_tail() + self.foot
        });
        if reveal {
            scroll.to_bottom();
            ui.repaint();
        }
        self.chats.pages.scroll = scroll;
    }

    fn all_chats(&mut self, ui: &mut Ui, r: &mut Rect) {
        let w = self.words;
        let dark = self.dark(ui);
        let heads = self.live_chats();
        if heads.is_empty() {
            text(ui, r, w.t("ai.all.empty"));
            return;
        }
        let waiting = heads.iter().filter(|h| h.asks != 0).count();
        let mut count = r.with_h(34.);
        let style = ui.style().weight(500);
        ui.label(
            count.cut_left(148.),
            &w.count("ai.all.waiting", waiting as u64),
            style,
            ui.theme.amber,
        );
        ui.label(
            count,
            &w.count("ai.all.active", (heads.len() - waiting) as u64),
            style,
            ui.theme.muted,
        );
        r.y += 38.;
        let mut grid = *r;
        let columns = if r.w >= 676. { 2 } else { 1 };
        grid.w = (r.w - 12. * (columns - 1) as f32) / columns as f32;
        for group in heads.chunks(columns) {
            grid.y = r.y;
            for (i, h) in group.iter().enumerate() {
                let at = grid.translate((grid.w + 12.) * i as f32, 0.);
                let mut body = at.pad(12., 8.);
                let Some(d) = self.session.ai.as_ref() else {
                    continue;
                };
                let Some(vm) = self.session.vm(&h.vm) else {
                    continue;
                };
                let mut head = body.with_h(34.);
                mark(ui, head.cut_left(24.).with_w(16.), h.provider, dark);
                let open = right(
                    ui,
                    &mut head,
                    Id::of(("open-chat", &h.chat)),
                    w.t("ai.open_chat"),
                    Kind::Quiet,
                    true,
                );
                let style = ui.style().weight(600);
                self.sandbox_logo(ui, head.cut_left(24.).with_w(16.).center_v(16.), vm);
                let label = cut(ui, &vm.name, head.w, style);
                ui.caption(head, &label, style, ui.theme.ink);
                if label != vm.name {
                    ui.tooltip(Id::of(("ai-name", &vm.id)), head, &vm.name);
                }
                body.y += 36.;
                let shown = d.shown(&h.chat);
                let row = view::row(h, shown, w);
                text(ui, &mut body, &row.title);
                let mut selected = None;
                let mut answer = None;
                if let Some(shown) = shown {
                    if h.asks > 0 {
                        for (i, item) in shown.items.iter().enumerate() {
                            let ai::Item::Ask(ask) = item else { continue };
                            if ask.state != ai::AskState::Open {
                                continue;
                            }
                            let gate = chat::question::Gate {
                                id: Id::of(("ask", &h.chat, &ask.id, i)),
                                ask,
                                vm: &vm.name,
                                words: w,
                                live: shown.following.is_none(),
                            };
                            let (height, choice) = self.chats.questions.paint(ui, body, gate);
                            body.y += height;
                            if let Some(c) = choice {
                                answer = Some((ask.id.clone(), c));
                            }
                        }
                    } else {
                        text(ui, &mut body, &row.line);
                        for item in shown
                            .items
                            .iter()
                            .rev()
                            .filter_map(|i| {
                                if let ai::Item::Step(step) = i {
                                    Some(step)
                                } else {
                                    None
                                }
                            })
                            .take(3)
                        {
                            if work::step_row(ui, body.with_h(33.), &h.chat, item, w, dark, false) {
                                selected = Some(item.id.clone());
                            }
                            body.y += 34.;
                        }
                    }
                } else {
                    text(ui, &mut body, &row.line);
                }
                let height = body.y - at.y + 9.;
                ui.p.bordered(
                    at.with_h(height),
                    11.,
                    podbag_ui::Color::TRANSPARENT,
                    1.,
                    ui.theme.line,
                );
                r.y = r.y.max(at.y + height + 12.);
                if open || selected.is_some() {
                    self.open_chat(ui, &h.vm, Some(h.chat.clone()));
                    if let Some(id) = selected {
                        self.show_step(h, &id);
                    }
                }
                if let Some((ask, choice)) = answer {
                    self.tell(|d| d.answer(&h.chat, &ask, choice));
                    ui.repaint();
                }
            }
        }
    }

    fn scope(&mut self, ui: &mut Ui, r: &mut Rect) {
        let w = self.words;
        let Some(vm) = self.session.chosen().cloned() else {
            text(ui, r, w.t("containers.none"));
            return;
        };
        let installed = self.session.screen_in_scope(&vm.id);
        let Some(d) = &self.session.ai else { return };
        let t = ui.theme;
        let old = d.rights(&vm.id);
        let mut rights = old;
        let presets = choices::PRESETS;
        let parts = std::array::from_fn::<_, 4, _>(|i| {
            (
                Id::of(("preset", &vm.id, i)),
                view::preset(Some(presets[i]), w).0,
                None,
            )
        });
        let selected = presets.iter().position(|p| Some(*p) == old.preset());
        let width = choices::width(ui, &parts, selected).min(r.w);
        let bar = r.with_h(29.).with_w(width);
        if let Some(i) = choices::segments(ui, bar, &parts, selected, choices::Mode::Presets(w)) {
            rights = presets[i].rights();
        }
        r.y += 37.;
        if rights.preset().is_none() {
            quiet(ui, r, view::preset(None, w).0);
        }

        let small = ui.style().with_size(12.).weight(500);
        let rules = view::rules(ai::Reach::Command);
        let labels = rules.map(|rule| view::rule_of(ai::Reach::Command, rule, w));
        let cell = labels
            .iter()
            .map(|label| ui.text(label, small).width.ceil() + 18.)
            .fold(60_f32, f32::max)
            .min((r.w - 128.) / 3.);
        let provider = self
            .selected_chat(&vm.id)
            .map(|h| h.provider)
            .or_else(|| d.chats(&vm.id).first().map(|h| h.provider));
        for reach in ai::Reach::ALL {
            let screen = reach == ai::Reach::Screen;
            if reach == ai::Reach::Command {
                let mut head = r.with_h(grid::HEAD).cut_right(3. * cell);
                for label in labels {
                    let at = head.cut_left(cell);
                    let width = ui.text(label, small).width.ceil();
                    ui.caption(at.center(width, at.h), label, small, t.muted);
                }
                r.y += grid::HEAD;
            }
            let rules = view::rules(reach);
            let parts = std::array::from_fn::<_, 3, _>(|i| {
                (
                    Id::of(("rule", &vm.id, reach, i)),
                    view::rule_of(reach, rules[i], w),
                    None,
                )
            });
            let selected = rules.iter().position(|rule| *rule == rights[reach]);
            let (label, meaning) = view::reach(reach, w);
            let mut line = r.with_h(grid::ROW);
            if !screen {
                ui.p.fill(line.with_h(1.), t.line);
            }
            r.y += grid::ROW;
            let width = if screen {
                choices::width(ui, &parts, selected)
                    .max(3. * cell)
                    .min(line.w - 128.)
            } else {
                3. * cell
            };
            let mut controls = line.cut_right(width);
            let icon = line.cut_left(grid::FIRST).with_w(16.).center_v(16.);
            ui.p.icon(reach_icon(reach).id(), icon, t.ink2);
            let dot = line.cut_right(24.).center(7., 7.);
            if let Some(p) = provider
                && p.program().silent.contains(&reach)
            {
                let hint = w.fill("ai.without_asking", &[("agent", p.title(w))]);
                let color = if rights[reach] == ai::Rule::Block {
                    t.amber
                } else {
                    t.muted
                };
                ui.p.rounded(dot, 3.5, color);
                ui.tooltip(Id::of(("implicit", reach)), dot.pad(-6., -6.), &hint);
            }
            let style = ui.style().weight(500);
            let name = cut(ui, label, line.w, style);
            ui.caption(line, &name, style, t.ink);
            ui.tooltip(
                Id::of(("meaning", reach)),
                line,
                &format!("{label} · {meaning}"),
            );
            if !screen {
                for (i, (id, choice, _)) in parts.into_iter().enumerate() {
                    let cell = controls.cut_left(cell);
                    let radio = cell.center(14., 14.);
                    if ui.hovered(id) {
                        ui.p.rounded(cell.center(30., 30.), 15., t.hover);
                    }
                    ui.p.bordered(radio, 7., podbag_ui::Color::TRANSPARENT, 1., t.muted);
                    if selected == Some(i) {
                        ui.p.rounded(radio.center(8., 8.), 4., t.ink);
                    }
                    if sidebar::hit(ui, id, cell, &format!("{label} · {choice}")) {
                        rights[reach] = rules[i];
                    }
                }
                continue;
            }
            if let Some(i) = choices::segments(
                ui,
                controls.center_v(28.),
                &parts,
                selected,
                choices::Mode::Bar,
            ) {
                rights[reach] = rules[i];
            }
            let mut extra = *r;
            let tip = extra.cut_left(grid::FIRST).with_h(19.);
            if info(ui, Id::of("screen-info"), tip, w.t(ai::screen::KEPT)) {
                self.chats.pages.screen_notes ^= true;
            }
            let note = if self.chats.pages.screen_notes {
                ai::screen::KEPT
            } else {
                "ai.screen.password"
            };
            quiet(ui, &mut extra, w.t(note));
            if let Some(kept) = d.screens.kept(&vm.id, w) {
                quiet(ui, &mut extra, &kept);
            }
            if installed {
                let removal = d.screens.removal(&vm.id, w);
                let running = removal.as_ref().is_some_and(ai::screen::Removal::busy);
                if let Some(message) = removal.as_ref().and_then(|state| state.message(w)) {
                    quiet(ui, &mut extra, message);
                }
                let label = w.t(if running {
                    "screen.removing"
                } else {
                    "screen.remove"
                });
                let width = look::button_width(ui, label).min(extra.w);
                let mut warning = extra;
                let mut remove = warning.cut_right(width).with_h(28.);
                if warning.w < 240. {
                    quiet(ui, &mut extra, w.t(ai::screen::SIGNOUT));
                    remove.y = extra.y;
                } else {
                    warning.y += 4.;
                    warning.cut_right(8.);
                    quiet(ui, &mut warning, w.t(ai::screen::SIGNOUT));
                    extra.y = warning.y;
                }
                if look::button(
                    ui,
                    Id::of(("screen-remove", &vm.id)),
                    remove,
                    label,
                    Kind::Soft,
                    !running,
                ) {
                    self.dialog = Some(Dialog::RemoveScreen(vm.id.clone(), None));
                    ui.focus(None);
                    ui.repaint();
                }
                extra.y = extra.y.max(remove.bottom() + 5.);
            }
            r.y = extra.y;
        }
        r.y += 8.;
        let mut notes = *r;
        let tip = notes.cut_left(grid::FIRST).with_h(19.);
        let rules = format!("{}\n{}", w.t("ai.rules.scope"), w.t("ai.rules.read"));
        if info(ui, Id::of("permissions-info"), tip, &rules) {
            self.chats.pages.scope_notes ^= true;
        }
        quiet(
            ui,
            &mut notes,
            &w.fill("ai.change_scope", &[("vm", &vm.name)]),
        );
        if self.chats.pages.scope_notes {
            quiet(ui, &mut notes, w.t("ai.rules.scope"));
            quiet(ui, &mut notes, w.t("ai.rules.read"));
        }
        r.y = notes.y;
        if rights != old {
            let id = vm.id.clone();
            self.tell(|d| d.set_rights(&id, rights));
            ui.repaint();
        }
    }

    pub(super) fn account_action(&mut self, vm: &str, p: Provider, action: AccountAction) {
        for event in self.session.account_action(vm, p, action) {
            self.chat_news(event);
        }
        self.show_tray();
    }

    fn setup_action(&mut self, ui: &mut Ui, vm: &Vm, p: Provider, state: &Availability) {
        match state {
            Availability::Unchecked | Availability::NoLogin => {
                self.account_action(&vm.id, p, AccountAction::Login)
            }
            Availability::Missing | Availability::Old => {
                self.offer_install(ui, vm, p, *state == Availability::Old);
            }
            Availability::Unsupported | Availability::Ready(_) => return,
        }
        ui.repaint();
    }

    fn offer_install(&mut self, ui: &mut Ui, vm: &Vm, provider: Provider, update: bool) {
        self.dialog = Some(Dialog::InstallAgent {
            vm: vm.id.clone(),
            provider,
            update,
            details: false,
        });
        ui.open_popup(None);
        ui.focus(None);
        ui.repaint();
    }

    pub(super) fn install_dialog(
        &mut self,
        ui: &mut Ui,
        vm: String,
        provider: Provider,
        update: bool,
        mut details: bool,
    ) -> Option<Dialog> {
        let info = ai::setup::install(provider)?;
        let w = self.words;
        let name = view::name(&self.session.vm(&vm)?.name, w);
        let View::Ready(rows) = self.session.ai.as_mut()?.agents(&vm) else {
            return None;
        };
        let agent = rows.iter().find(|a| a.provider == provider)?;
        let label = match (&agent.state, update) {
            (Availability::Missing, false) => w.t("ai.install"),
            (Availability::Ready(_) | Availability::NoLogin | Availability::Old, true) => {
                w.t("ai.update")
            }
            _ => return None,
        };
        let mut answer = (false, false);
        let escape = dialog(ui, Id::of("agent-install"), 440., |ui, r| {
            let mut at = r;
            let heading = format!("{} {}  ·  {name}", info.program, info.version);
            at.y += title(ui, r, &heading);
            install_notice(ui, &mut at, &info, w);
            address(ui, &mut at, Id::of("agent-terms"), info.terms);
            let more = w.t(if details {
                "scene.card.fold"
            } else {
                "word.more"
            });
            if flat_action(ui, Id::of("agent-source"), at, more) {
                details = !details;
                ui.repaint();
            }
            at.y += 33.;
            if details {
                address(ui, &mut at, Id::of("agent-url"), info.url);
            }
            answer = self.confirm(ui, r, at.y + 6., label, Kind::Strong, true);
            at.y - r.y + 40.
        });
        if answer.0 {
            if self
                .session
                .ai
                .as_ref()
                .is_some_and(|d| d.preparing(&vm, provider))
            {
                return None;
            }
            self.chats
                .setup
                .insert((vm.clone(), provider), Setup::Installing(vec![]));
            self.account_action(&vm, provider, AccountAction::Install);
            return None;
        }
        (!escape && !answer.1).then_some(Dialog::InstallAgent {
            vm,
            provider,
            update,
            details,
        })
    }

    pub(super) fn preparation(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, p: Provider) {
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let w = self.words;
        let agents = match d.agents(&vm.id) {
            View::Off => {
                text(ui, r, w.t(ai::AGENT_OFF));
                return;
            }
            View::Loading => {
                text(ui, r, w.t("guest.checking"));
                return;
            }
            View::Failed(reason) => {
                text(ui, r, &reason);
                return;
            }
            View::Ready(a) => a,
        };
        let Some(a) = agents.iter().find(|a| a.provider == p) else {
            return;
        };
        if self.setup_progress(ui, r, vm, p) {
            return;
        }
        let id = Id::of(("setup", &vm.id, p));
        let key = match a.state {
            Availability::Unchecked => {
                text(ui, r, &view::agent(a, w).0);
                login_key(p)
            }
            Availability::Missing | Availability::Old => {
                text(
                    ui,
                    r,
                    &w.fill("ai.install_here", &[("agent", view::provider(p))]),
                );
                if let Some(info) = ai::setup::install(p) {
                    install_notice(ui, r, &info, w);
                }
                if a.state == Availability::Old {
                    "ai.update"
                } else {
                    "ai.install"
                }
            }
            Availability::NoLogin => {
                text(ui, r, w.t("ai.accounts.where"));
                login_key(p)
            }
            Availability::Unsupported | Availability::Ready(_) => return,
        };
        let width = look::button_width(ui, w.t(key));
        if look::button(
            ui,
            id.with(key),
            r.with_h(29.).with_w(width),
            w.t(key),
            Kind::Soft,
            true,
        ) {
            self.setup_action(ui, vm, p, &a.state);
        }
        r.y += 37.;
        if a.state == Availability::Unchecked {
            self.retry_account(ui, r, vm, id);
        }
    }

    fn retry_account(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, id: Id) {
        if flat_action(
            ui,
            id.with(ai::AGENT_RETRY),
            *r,
            self.words.t(ai::AGENT_RETRY),
        ) {
            self.tell(|d| d.refresh_agents(&vm.id));
        }
        r.y += 34.;
    }

    fn setup_progress(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, p: Provider) -> bool {
        let w = self.words;
        let pair = (vm.id.clone(), p);
        let id = Id::of(("setup", &vm.id, p));
        let mut pending = false;
        match self.chats.setup.get(&pair) {
            Some(Setup::Login(url, code)) => {
                text(ui, r, w.t("ai.login.enter"));
                for (i, value) in [Some(url), code.as_ref()].into_iter().enumerate() {
                    let Some(value) = value else { continue };
                    let mut row = r.with_h(34.);
                    if right(
                        ui,
                        &mut row,
                        id.with(i),
                        w.t(if i == 0 {
                            "sandbox.copy_address"
                        } else {
                            "ai.login.copy"
                        }),
                        Kind::Soft,
                        true,
                    ) {
                        ui.p.clipboard().write(value.clone());
                        self.messages.push(self.words.copied(None), false);
                    }
                    r.y += selectable_text(
                        ui,
                        id.with(("login", i)),
                        Point::new(row.x, row.y),
                        row.w,
                        value,
                        ui.style().mono(),
                        ui.theme.ink,
                    )
                    .max(36.);
                }
                text(ui, r, w.t("ai.login.wait"));
                pending = true;
            }
            Some(Setup::Installing(steps)) => {
                for step in steps {
                    if let Some(progress) = step.download_line(w) {
                        super::meter::line(ui, r.with_h(30.), &progress);
                        r.y += 36.;
                        continue;
                    }
                    let line = view::line(step, w);
                    let mut row = *r;
                    if let Some(took) = line.took {
                        let style = ui.style().with_size(12.);
                        let width = ui.text(&took, style).width.ceil() + 2.;
                        ui.label(
                            row.cut_right(width).with_h(19.),
                            &took,
                            style,
                            ui.theme.muted,
                        );
                        row.cut_right(10.);
                    }
                    text(ui, &mut row, &line.label);
                    r.y = row.y;
                    if step.state.active() {
                        ui.repaint_at(ui.now() + Duration::from_secs(1));
                    }
                }
                pending = steps.last().is_none_or(|s| {
                    s.state.active()
                        || !matches!(s.what, ai::What::Setup(ai::SetupPhase::Install))
                            && s.state != ai::StepState::Failed
                });
            }
            Some(Setup::Failed(reason)) => {
                text(ui, r, w.t("ai.login.failed"));
                text(
                    ui,
                    r,
                    if reason == "ai.login.timeout" {
                        w.t("ai.login.timeout")
                    } else {
                        reason
                    },
                );
            }
            None => (),
        }
        if pending {
            if flat_action(ui, id.with("cancel"), *r, w.t("word.cancel")) {
                self.account_action(&vm.id, p, AccountAction::Cancel);
                self.chats.setup.remove(&(vm.id.clone(), p));
                ui.repaint();
            }
            r.y += 34.;
        }
        pending
    }

    pub(super) fn chat_results(&mut self, ui: &mut Ui, body: &mut Rect, query: &str) -> bool {
        let Some(d) = &self.session.ai else {
            return false;
        };
        let hits = d.find(query, 40);
        if hits.is_empty() {
            return false;
        }
        let dark = self.dark(ui);
        let w = self.words;
        ui.label(
            body.cut_top(28.),
            w.t("ai.chat_search"),
            ui.style().with_size(12.),
            ui.theme.muted,
        );
        let mut choice = None;
        let now = SystemTime::now();
        let row_height = |hit: &ai::Hit| if hit.piece.is_empty() { 39. } else { 58. };
        let height = hits.iter().map(row_height).sum::<f32>().min(body.h * 0.45);
        scroll_view(
            ui,
            Id::of("chat-find"),
            body.cut_top(height),
            &mut self.chats.pages.results,
            |ui, mut row| {
                let y = row.y;
                for hit in &hits {
                    let h = &hit.head;
                    let mut at = row.with_h(row_height(hit));
                    let id = Id::of(("chat-hit", &h.chat));
                    let tip = if hit.piece.is_empty() {
                        &h.title
                    } else {
                        &hit.piece
                    };
                    if sidebar::hit(ui, id, at, &view::detail(tip)) {
                        choice = Some((h.vm.clone(), h.chat.clone()));
                    }
                    if ui.hovered(id) {
                        ui.p.rounded(at, 7., ui.theme.hover);
                    }
                    mark(ui, at.cut_left(30.), h.provider, dark);
                    search_line(ui, at.cut_top(19.), &h.title, &hit.title_ranges, true);
                    if !hit.piece.is_empty() {
                        search_line(ui, at.cut_top(19.), &hit.piece, &hit.ranges, false);
                    }
                    if let Some(vm) = self.session.vm(&h.vm) {
                        self.hints
                            .icons()
                            .get(&crate::identity::Target::sandbox(vm))
                            .paint(
                                ui,
                                at.cut_left(19.).center(13., 13.),
                                ui.theme.page,
                                lit(vm),
                            );
                    }
                    let vm = self
                        .session
                        .vm(&h.vm)
                        .map_or(h.vm.as_str(), |v| v.name.as_str());
                    let time = crate::commands::search::hit_time(hit, now, w);
                    let detail = if time.is_empty() {
                        vm.into()
                    } else {
                        format!("{vm}  ·  {time}")
                    };
                    ui.label(at, &detail, ui.style().with_size(11.), ui.theme.muted);
                    row.y += row_height(hit);
                }
                row.y - y
            },
        );
        body.cut_top(12.);
        if let Some((vm, id)) = choice {
            self.open_chat(ui, &vm, Some(id));
            return true;
        }
        false
    }
}

fn search_line(
    ui: &mut Ui,
    mut area: Rect,
    text: &str,
    ranges: &[std::ops::Range<usize>],
    title: bool,
) {
    let mut start = 0;
    for range in ranges
        .iter()
        .chain(std::iter::once(&(text.len()..text.len())))
    {
        for (span, matched) in [(start..range.start, false), (range.clone(), true)] {
            let Some(piece) = text.get(span).filter(|s| !s.is_empty()) else {
                continue;
            };
            if area.w <= 0. {
                return;
            }
            let piece = view::detail(piece);
            let style = ui.style().weight(if matched {
                650
            } else if title {
                500
            } else {
                400
            });
            let piece = if title {
                cut(ui, &piece, area.w, style)
            } else {
                piece
            };
            let width = ui.text(&piece, style).width.ceil() + 0.5;
            let segment = area.cut_left(width.min(area.w));
            if matched {
                ui.p.rounded(segment, 3., ui.theme.accent_soft);
            }
            ui.label(
                segment,
                &piece,
                style,
                if title || matched {
                    ui.theme.ink
                } else {
                    ui.theme.ink2
                },
            );
        }
        start = range.end;
    }
}
