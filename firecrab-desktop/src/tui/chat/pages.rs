use super::rows::Rows;
use super::transcript::exact;
use super::*;
use ai::{Preset, Reach};

pub(super) const MODES: [Preset; 4] = [Preset::LookOnly, Preset::Ask, Preset::Approve, Preset::All];

impl Tui {
    pub(in crate::tui) fn open_ai_page(&mut self, page: Page) {
        self.pause_film();
        if self.ai_page() != Some(page) {
            self.chat.origin = Some((self.nav.clone(), self.cmd.active, self.chat.focus));
            self.chat.page_at = 0;
            self.chat.actions.clear();
        }
        self.nav.manage(page.route());
        self.cmd.active = false;
        self.bar.focus = None;
        self.chat.focus = false;
        self.chat.gate = None;
        self.hits.clear();
    }

    pub(in crate::tui) fn draw_ai_page(&mut self, s: &mut Screen<'_>) {
        let Some(page) = self.ai_page() else { return };
        let w = self.words;
        let y = if self.bar.width > 5 {
            0
        } else if page == Page::All && s.h < 16 {
            1
        } else {
            2
        };
        if y == 1 {
            s.put(0, y, &" ".repeat(s.w), NORMAL);
        }
        let x = s.put(2, y, w.t(page.key()), BOLD) + 3;
        if let Some(key) = self.chat.unavailable {
            for (i, line) in exact(w.t(key), s.w - 4).iter().enumerate() {
                s.put(2, y + 2 + i, line, NORMAL);
            }
            return;
        }
        if let Some(vm) = self
            .session
            .chosen()
            .filter(|_| matches!(page, Page::Scope | Page::Accounts))
        {
            let name = crate::cells::shorten(&vm.name, s.w.saturating_sub(x + 13));
            button(s, x, y, &format!("f ‹ {name} ›"), DIM, Act::Sandboxes);
        }
        let top = y + if s.h < 16 { 1 } else { 2 };
        let mut top = self.scene_card(s, page.route(), y, top, s.h.saturating_sub(top + 10));
        let mut rows = Rows::default();
        match page {
            Page::All => self.all_chats(s, &mut rows, &mut top),
            Page::Scope => self.scope(s, &mut rows),
            Page::Accounts => self.accounts(s, &mut rows),
        }
        rows.show(self, s, top, page);
    }

    fn all_chats(&self, s: &mut Screen<'_>, rows: &mut Rows, top: &mut usize) {
        let w = self.words;
        let (Some(d), Some(snapshot)) = (&self.session.ai, self.session.snapshot()) else {
            return;
        };
        let mut heads = vec![];
        for vm in &snapshot.vms {
            heads.extend(
                d.chats(&vm.id)
                    .iter()
                    .filter(|h| h.phase.running())
                    .map(|h| (vm, h)),
            );
        }
        heads.sort_by_key(|(_, h)| h.asks == 0);
        if heads.is_empty() {
            rows.text(2, w.t("ai.all.empty"), DIM);
            return;
        }
        let n = d.waiting();
        let counts = format!(
            "{}   {}",
            w.count("ai.all.waiting", n as u64),
            w.count("ai.all.active", heads.len().saturating_sub(n) as u64)
        );
        let stop = format!("S {}", w.t("ai.all.stop"));
        let right = (s.w - 1).saturating_sub(stop.width()).max(3);
        s.fit(1, *top, right - 2, &counts, BOLD);
        button(s, right, *top, &stop, BOLD, Act::StopAll);
        *top += if s.h >= 22 { 2 } else { 1 };
        let name_width = heads
            .iter()
            .map(|(vm, h)| vm.name.width() + 3 + view::provider(h.provider).width())
            .max()
            .unwrap_or(0)
            .min(s.w / 3);
        for (vm, h) in heads {
            let shown = d.shown(&h.chat);
            let info = view::row(h, shown, w);
            let open = Act::Select(vm.id.clone(), h.chat.clone());
            let line = rows.row(
                "word.open",
                open.clone(),
                vec![
                    (w.t("ai.open_chat").into(), open.clone()),
                    (
                        w.t("ai.work").into(),
                        Act::Inspect(vm.id.clone(), h.chat.clone()),
                    ),
                ],
                false,
            );
            let name = format!("{} · {}", vm.short_name(), view::provider(h.provider));
            line.put(2, crate::cells::shorten(&name, name_width), NORMAL);
            let title = name_width + 4;
            let right = if s.left + s.w >= 60 {
                (s.w - 6).saturating_sub(w.t("word.open").width())
            } else {
                s.w - 2
            };
            let state = info.line.width().min(s.w / 3);
            let end = if right > title + state + 9 {
                line.put(right - state, middle(&info.line, state), ink(s, info.tone));
                right - state - 2
            } else {
                right
            };
            line.put(
                title,
                crate::cells::shorten(&info.title, end.saturating_sub(title)),
                NORMAL,
            );
            let Some(shown) = shown else { continue };
            if let Some(ask) = shown.asks().next() {
                let card = view::card(ask, &vm.name, w);
                let x = if s.w < 60 { 1 } else { 3 };
                let room = s.w - x - usize::from(s.w >= 60);
                let body = column::body(&card, room, 0, &[]);
                for (i, label) in body.iter().enumerate().take(5) {
                    let style = if i == 0 {
                        s.colors.attention().patch(BOLD)
                    } else if card.always.as_ref() == Some(label)
                        || matches!(&card.body,view::Body::Command{folder,..} if folder==label)
                    {
                        DIM
                    } else {
                        NORMAL
                    };
                    let line = rows.next();
                    line.question();
                    line.button(x, label, style, open.clone());
                }
                if body.len() > 5 {
                    let line = rows.next();
                    line.question();
                    line.button(x, format!("… {}", w.t("word.more")), DIM, open.clone());
                }
                if shown.following.is_none() && shown.phase.running() && !card.buttons.is_empty() {
                    let mut pos = x;
                    let mut line = rows.next();
                    line.question();
                    for (i, (_, label)) in card.buttons.into_iter().enumerate() {
                        let label = format!("[{}] {label}", i + 1);
                        if pos > x && pos + label.width() > s.w - 1 {
                            line = rows.next();
                            line.question();
                            pos = x;
                        }
                        line.button(
                            pos,
                            &label,
                            BOLD,
                            Act::Choose(vm.id.clone(), h.chat.clone(), ask.id.clone(), i),
                        );
                        pos += label.width() + 2;
                    }
                }
            } else {
                for step in shown
                    .items
                    .iter()
                    .rev()
                    .filter_map(|item| {
                        if let Item::Step(step) = item {
                            Some(step)
                        } else {
                            None
                        }
                    })
                    .take(3)
                {
                    let line = view::line(step, w);
                    rows.text(
                        5,
                        line.label,
                        if line.tone == view::Tone::Now {
                            s.colors.agent()
                        } else {
                            DIM
                        },
                    );
                }
            }
            if s.h >= 24 {
                rows.next();
            }
        }
    }

    fn scope(&mut self, s: &Screen<'_>, rows: &mut Rows) {
        let Some(vm) = self.session.chosen().cloned() else {
            return;
        };
        let installed = self.session.screen_in_scope(&vm.id);
        let Some(d) = &self.session.ai else { return };
        let w = self.words;
        let rights = d.rights(&vm.id);
        let mode = w.t("ai.scope.preset");
        let label = Reach::ALL
            .iter()
            .map(|r| view::reach(*r, w).0.width())
            .max()
            .unwrap_or(0)
            .max(mode.width())
            + 3;
        let start = 2 + label.min(s.w / 3);
        let modes = MODES.map(|p| view::preset(Some(p), w).0);
        let room = s.w - start - 2;
        let step = |words: &[&str]| {
            (words.iter().map(|v| v.width()).max().unwrap_or(0) + 3).min(room / words.len())
        };
        let col = step(&modes);
        let rule = [Reach::Screen, Reach::Command]
            .map(|reach| step(&view::rules(reach).map(|r| view::rule_of(reach, r, w))))
            .into_iter()
            .max()
            .unwrap_or_default();
        rows.wrap(
            2,
            s.w - 4,
            &w.fill("ai.change_scope", &[("vm", &vm.short_name())]),
        );
        if s.h > 24 {
            rows.next();
        }
        let line = rows.row("word.change", Act::Presets, vec![], false);
        line.put(2, mode, NORMAL);
        let (current, summary) = view::preset(rights.preset(), w);
        if modes.iter().any(|label| label.width() >= col) {
            line.button(
                start,
                format!("‹ {} ›", middle(current, room.saturating_sub(4))),
                REVERSE,
                Act::Presets,
            );
        } else {
            for (i, p) in MODES.into_iter().enumerate() {
                let style = if Some(p) == rights.preset() {
                    REVERSE
                } else {
                    DIM
                };
                line.button(start + i * col, modes[i], style, Act::Preset(p));
            }
        }
        if rights.preset().is_none() && modes.iter().all(|label| label.width() < col) {
            rows.wrap(start, room, &format!("{current}  {summary}"));
        } else {
            rows.wrap(start, room, summary);
        }
        if s.h > 24 {
            rows.next();
        }
        for reach in Reach::ALL {
            let (name, meaning) = view::reach(reach, w);
            if reach == Reach::Command {
                let titles = rows.next();
                for (i, r) in view::rules(reach).into_iter().enumerate() {
                    titles.put(
                        start + i * rule,
                        middle(view::rule_of(reach, r, w), rule - 1),
                        DIM,
                    );
                }
            }
            let line = rows.row("word.change", Act::Rules(reach), vec![], false);
            line.put(2, middle(name, start - 3), NORMAL);
            if self
                .head()
                .is_some_and(|h| h.provider.program().silent.contains(&reach))
            {
                line.put(
                    0,
                    "●",
                    if rights[reach] == ai::Rule::Block {
                        s.colors.attention()
                    } else {
                        DIM
                    },
                );
            }
            for (i, r) in view::rules(reach).into_iter().enumerate() {
                let style = if rights[reach] == r { REVERSE } else { DIM };
                let label = if reach == Reach::Screen {
                    middle(view::rule_of(reach, r, w), rule - 1)
                } else if rights[reach] == r {
                    " ● ".into()
                } else {
                    " ○ ".into()
                };
                line.button(start + i * rule, label, style, Act::Rule(reach, r));
            }
            let x = start + rule * 3 + 2;
            if s.w + s.left >= 100 && x + meaning.width() + 2 <= s.w {
                line.put(x, meaning, DIM);
            }
        }
        if s.h > 24 {
            rows.next();
        }
        rows.wrap(2, s.w - 4, w.t("ai.screen.password"));
        if let Some(kept) = d.screens.kept(&vm.id, w) {
            rows.wrap(2, s.w - 4, &kept);
        }
        if installed {
            rows.wrap(2, s.w - 4, w.t(ai::screen::SIGNOUT));
            let removal = d.screens.removal(&vm.id, w);
            if let Some(message) = removal.as_ref().and_then(|state| state.message(w)) {
                rows.wrap(2, s.w - 4, message);
            }
            if removal.as_ref().is_some_and(ai::screen::Removal::busy) {
                rows.wrap(2, s.w - 4, w.t("screen.removing"));
            } else {
                let action = Act::RemoveScreen(vm.id.clone());
                let line = rows.row("screen.remove", action.clone(), vec![], false);
                line.button(2, w.t("screen.remove"), NORMAL, action);
            }
        }
        for key in ["ai.rules.scope", "ai.rules.read"] {
            rows.wrap(2, s.w - 4, w.t(key));
        }
    }

    pub(super) fn login_terminal(&mut self, vm: String, command: String) {
        self.chat.terminal = Some((vm, command));
    }

    pub(super) fn page_question(&mut self, visible: bool) {
        let g = &mut self.chat.gate;
        let Some(Act::Select(vm, id)) = self
            .chat
            .actions
            .get(self.chat.page_at)
            .map(|a| &a.run)
            .filter(|_| visible)
        else {
            *g = None;
            return;
        };
        let Some(ask) = self
            .session
            .ai
            .as_ref()
            .and_then(|d| d.shown(id))
            .filter(|sh| sh.following.is_none() && sh.phase.running())
            .and_then(|sh| sh.asks().next())
        else {
            *g = None;
            return;
        };
        if g.as_ref()
            .is_none_or(|g| !g.visible || g.chat != *id || g.ask != ask.id)
        {
            let mut next = Gate::new(vm, id, ask, self.now);
            next.visible = true;
            *g = Some(next);
        }
    }

    pub(in crate::tui) fn overview_number(&mut self, key: KeyEvent) -> Option<Effect> {
        let g = self.chat.gate.as_ref()?;
        if !g.visible
            || self.covered
            || key.kind != ratatui::crossterm::event::KeyEventKind::Press
            || !key.modifiers.is_empty()
            || self.now.saturating_duration_since(g.since) < Duration::from_millis(400)
            || self
                .chat
                .columns
                .get(&g.vm)
                .is_some_and(|c| !c.draft.edit.text.is_empty())
        {
            return None;
        }
        let Char(n @ '1'..='9') = key.code else {
            return None;
        };
        let index = n as usize - '1' as usize;
        let shown = self.session.ai.as_ref()?.shown(&g.chat)?;
        let ask = shown.asks().next()?;
        if ask.id != g.ask || shown.following.is_some() || !shown.phase.running() {
            return None;
        }
        if let What::Question(q) = &ask.what {
            if index >= q.first()?.options.len() {
                return None;
            }
            if q.len() != 1 || q[0].many {
                let (vm, id) = (g.vm.clone(), g.chat.clone());
                let gate = self.chat.gate.take();
                self.open_chat(&vm, Some(id));
                self.chat.gate = gate;
            }
            return self.chat_action(Act::Query(index));
        }
        self.chat_action(Act::Choose(
            g.vm.clone(),
            g.chat.clone(),
            g.ask.clone(),
            index,
        ))
    }

    fn change_scope(&mut self, key: KeyCode) -> Option<Effect> {
        let rights = self.session.ai.as_ref()?.rights(self.chat_vm()?);
        let next = |at: Option<usize>, n| match (at, key) {
            (Some(i), Left) => (i + n - 1) % n,
            (Some(i), _) => (i + 1) % n,
            (None, Left) => n - 1,
            _ => 0,
        };
        let action = match self.chat.actions.get(self.chat.page_at)?.run {
            Act::Presets => Act::Preset(
                MODES[next(
                    MODES.iter().position(|&p| Some(p) == rights.preset()),
                    MODES.len(),
                )],
            ),
            Act::Rules(r) => Act::Rule(
                r,
                view::rules(r)[next(
                    view::rules(r).iter().position(|&rule| rule == rights[r]),
                    view::rules(r).len(),
                )],
            ),
            _ => return None,
        };
        self.chat_action(action)
    }

    pub(in crate::tui) fn ai_page_key(&mut self, key: KeyCode) -> Option<Effect> {
        if let Some(page) = self.ai_page() {
            if page == Page::Accounts {
                if let Some(query) = self.chat.provider_find.as_mut()
                    && matches!(key, Esc | Backspace | Char(_))
                {
                    match key {
                        Esc => self.chat.provider_find = None,
                        Backspace => {
                            query.pop();
                        }
                        Char(c) => query.push(c),
                        _ => {}
                    }
                    self.chat.page_at = 0;
                    return Some(Effect::Redraw);
                }
                if key == Char('/') {
                    self.chat.provider_find = Some(String::new());
                    return Some(Effect::Redraw);
                }
            }
            match key {
                Esc => {
                    self.chat.gate = None;
                    self.chat.actions.clear();
                    self.hits.clear();
                    if let Some((nav, active, focus)) = self.chat.origin.take() {
                        self.nav = nav;
                        self.cmd.active = active;
                        self.chat.focus = focus;
                    } else {
                        self.nav.back();
                    }
                }
                Up | Down | Home | End | PageUp | PageDown => {
                    let next = super::super::commands::moved(
                        key,
                        self.chat.page_at,
                        self.chat.actions.len(),
                    );
                    if next != self.chat.page_at {
                        self.chat.gate = None;
                        self.chat.page_at = next;
                    }
                }
                Char(' ')
                    if matches!(
                        self.chat.actions.get(self.chat.page_at).map(|a| &a.run),
                        Some(Act::OffList(..))
                    ) =>
                {
                    return self.chat_action(self.chat.actions.get(self.chat.page_at)?.run.clone());
                }
                Char('S') if page == Page::All => return self.chat_action(Act::StopAll),
                Char('f') if matches!(page, Page::Scope | Page::Accounts) => {
                    return self.chat_action(Act::Sandboxes);
                }
                Left | Right if page == Page::Scope => return self.change_scope(key),
                Enter => {
                    let row = self.chat.actions.get(self.chat.page_at)?;
                    let act = if row.menu_only() {
                        Act::RowMenu(self.chat.page_at)
                    } else {
                        row.run.clone()
                    };
                    return self.chat_action(act);
                }
                Char(' ')
                    if self
                        .chat
                        .actions
                        .get(self.chat.page_at)
                        .is_some_and(|a| !a.extra.is_empty()) =>
                {
                    return self.chat_action(Act::RowMenu(self.chat.page_at));
                }
                Char(' ') => {
                    if let Some(c) = &mut self.scene {
                        c.toggle_pause();
                    }
                }
                _ => return None,
            }
            return Some(Effect::Redraw);
        }
        if self.nav.page() != &Place::Sandbox || self.cmd.active {
            return None;
        }
        if matches!(key, Char(c) if WORK_KEY.starts_with(c)) && self.has_chat() {
            return self.chat_action(Act::Work);
        }
        if !self.work_open() {
            return None;
        }
        match key {
            Esc => {
                self.chat.leave_work();
                self.chat.focus = self.chat_open();
            }
            Char('x') => return self.chat_action(Act::Stop),
            Char('l') | Home => return self.chat_action(Act::Live),
            Left | Right => {
                let i = self
                    .chat
                    .tab
                    .or_else(|| self.conversation()?.1.touching.as_ref().map(work::tab))
                    .unwrap_or_default();
                self.chat.tab = Some((i + if key == Left { 2 } else { 1 }) % 3);
                self.chat.step = None;
                self.chat.scroll = 0;
            }
            Up | Down => {
                let steps = work::steps(self.conversation()?.1);
                let at = self
                    .chat
                    .step
                    .as_ref()
                    .and_then(|id| steps.iter().position(|s| &s.id == id))
                    .unwrap_or_default();
                let next = super::super::commands::moved(key, at, steps.len());
                return self.chat_action(Act::Step(steps.get(next)?.id.clone()));
            }
            PageUp => self.chat.scroll = self.chat.scroll.saturating_sub(2),
            PageDown => self.chat.scroll = self.chat.scroll.saturating_add(2),
            _ => return None,
        }
        Some(Effect::Redraw)
    }
}
