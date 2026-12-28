use super::transcript::exact;
use super::*;
use ratatui::style::Modifier;

pub(super) const SUGGESTIONS: [&str; 3] = [
    "ai.suggest.contents",
    "ai.suggest.disk",
    "ai.suggest.stopped",
];

pub(super) fn body(card: &view::Card, room: usize, index: usize, picked: &[String]) -> Vec<String> {
    let mut lines = exact(&card.title, room);
    let mut add = |text: &str| lines.extend(exact(text, room));
    if let Some(detail) = &card.detail {
        add(detail);
    }
    match &card.body {
        view::Body::None => {}
        view::Body::Command { line, folder } => {
            add(line);
            if !folder.is_empty() {
                add(folder);
            }
        }
        view::Body::Grant(lines) => {
            for line in lines {
                add(line);
            }
        }
        view::Body::Files(files) => {
            for f in files {
                add(&format!("{}  +{} −{}", f.name, f.plus, f.minus));
                if !f.folder.is_empty() {
                    add(&f.folder);
                }
                for change in &f.lines {
                    add(&change.text);
                }
                if f.cut {
                    add("…");
                }
            }
        }
        view::Body::Address(url) => add(url),
        view::Body::Choices(q) => {
            if let Some(q) = q.get(index) {
                if !q.head.is_empty() {
                    add(&q.head);
                }
                if q.text != card.title {
                    add(&q.text);
                }
                for (i, (opt, desc)) in q.options.iter().enumerate() {
                    let mark = if picked.iter().any(|s| view::detail(s) == *opt) {
                        "✓ "
                    } else {
                        ""
                    };
                    add(&format!("[{}] {mark}{opt}  {desc}", i + 1));
                }
            }
        }
    }
    if let Some(risk) = card.risk {
        add(risk);
    }
    for why in &card.why {
        add(why);
    }
    if let Some(always) = &card.always {
        add(always);
    }
    lines
}

impl Gate {
    pub(super) fn new(vm: &str, id: &ChatId, ask: &ai::Ask, now: Instant) -> Self {
        let count = match &ask.what {
            What::Question(q) => q.len(),
            _ => 0,
        };
        Self {
            vm: vm.into(),
            chat: id.clone(),
            ask: ask.id.clone(),
            since: now,
            visible: false,
            offset: 0,
            answers: vec![vec![]; count],
            index: 0,
            edit: Edit::default(),
            typing: false,
            full: false,
        }
    }

    fn draw(&mut self, s: &mut Screen<'_>, bottom: usize, card: &view::Card, w: Words) -> usize {
        let room = s.w - 7;
        let picked = self.answers.get(self.index).map_or(&[][..], Vec::as_slice);
        let lines = body(card, room, self.index, picked);
        let mut choices = Vec::new();
        let mut x = 0;
        let mut rows = 0;
        for (i, (_, text)) in card.buttons.iter().enumerate() {
            let label = format!("[{}] {text}", i + 1);
            if x + label.width() > room {
                rows += 1;
                x = 0;
            }
            choices.push((
                x,
                rows,
                label.clone(),
                Act::Choose(self.vm.clone(), self.chat.clone(), self.ask.clone(), i),
            ));
            x += label.width() + 2;
        }
        if let view::Body::Choices(q) = &card.body
            && let Some(query) = q.get(self.index)
        {
            if !choices.is_empty() {
                rows += 1;
            }
            if query.free {
                choices.push((
                    0,
                    rows,
                    w.t("ai.other_answer").into(),
                    Act::Query(usize::MAX),
                ));
            }
            if query.many {
                if query.free
                    && w.t("ai.other_answer").width() + w.t("ai.continue").width() + 2 > room
                {
                    rows += 1;
                }
                choices.push((
                    room.saturating_sub(w.t("ai.continue").width()),
                    rows,
                    w.t("ai.continue").into(),
                    Act::Query(usize::MAX - 1),
                ));
            }
        }
        let buttons = if choices.is_empty() { 0 } else { rows + 1 };
        let cap = bottom.saturating_sub(2 + buttons);
        let max = cap.min(if self.full { cap } else { 6 });
        let count = lines.len().min(max);
        self.offset = self.offset.min(lines.len().saturating_sub(count));
        let start = bottom.saturating_sub(count + buttons);
        let amber = s.colors.attention();
        for y in start..bottom {
            s.put(1, y, "│", amber);
        }
        for (i, line) in lines.iter().skip(self.offset).take(count).enumerate() {
            s.fit(
                3,
                start + i,
                room,
                line,
                if i + self.offset == 0 {
                    amber.patch(BOLD)
                } else {
                    NORMAL
                },
            );
        }
        if count < lines.len() {
            let mark = if self.full { "↑↓" } else { "F6…" };
            button(
                s,
                s.w - 4,
                start + count.saturating_sub(1),
                mark,
                amber,
                Act::Full,
            );
        }
        for (x, y, label, action) in choices {
            button(s, 3 + x, start + count + y, &label, BOLD, action);
        }
        start
    }
}

fn editor(s: &mut Screen<'_>, edit: &Edit, hint: &str, hidden: bool, focus: bool) -> usize {
    let width = s.w - 6;
    let text = if hidden {
        "•".repeat(edit.text.chars().count())
    } else {
        edit.text.clone()
    };
    let before = if hidden {
        "•".repeat(edit.text[..edit.cursor].chars().count())
    } else {
        edit.text[..edit.cursor].into()
    };
    let mut lines = exact(&text, width);
    let cursor = exact(&before, width);
    let mut row = cursor.len().saturating_sub(1);
    let mut col = cursor.last().map_or(0, |l| l.width());
    if col == width {
        row += 1;
        col = 0;
        if lines.len() == row {
            lines.push(String::new());
        }
    }
    let height = lines.len().min(8).min(s.h.saturating_sub(10).max(1));
    let start = (row + 1).saturating_sub(height);
    let y = s.h - height - 2;
    s.put(1, y - 1, &"─".repeat(s.w - 3), DIM);
    s.put(1, y, "›", BOLD);
    if text.is_empty() {
        s.fit(3, y, width, hint, DIM);
    }
    for (i, line) in lines.iter().skip(start).take(height).enumerate() {
        s.put(3, y + i, line, NORMAL);
        s.hit(1, y + i, s.w - 1, Hit::Chat(Act::Focus));
    }
    if focus {
        s.cursor = Some(((3 + col) as u16, (y + row - start) as u16));
    }
    y - 1
}

impl Tui {
    pub(in crate::tui) fn draw_chat(&mut self, s: &mut Screen<'_>, split: bool) {
        let w = self.words;
        let Some(vm) = self.session.chosen() else {
            return;
        };
        let name = vm.short_name();
        let vm_id = vm.id.clone();
        let off = vm.state.can_start();
        let focus = self.chat_input();
        if split {
            for y in 0..s.h {
                s.put(s.w - 1, y, "│", DIM);
            }
        }
        if let Some(key) = self.chat.unavailable {
            let text = w.t(key);
            for (y, line) in exact(text, s.w - 4).iter().enumerate() {
                s.put(2, y + 2, line, NORMAL);
            }
            button(s, 2, 0, "‹ Esc", BOLD, Act::Toggle);
            return;
        }
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let c = self.chat.columns.entry(vm_id.clone()).or_default();
        let head =
            c.id.as_ref()
                .and_then(|id| d.chats(&vm_id).iter().find(|h| &h.chat == id))
                .cloned();
        let title = head.as_ref().map_or_else(
            || w.fill("ai.new_title", &[("vm", &name)]),
            |h| view::name(&h.title, w),
        );
        let provider = head.as_ref().map_or(c.draft.provider, |h| h.provider);
        let chip = view::provider(provider);
        let preset = view::preset(d.rights(&vm_id).preset(), w).0;
        let status = if head.is_none() && !off {
            Some(d.agents(&vm_id))
        } else {
            None
        };
        let models = match d.models(&vm_id, provider) {
            ai::View::Ready(models) => models,
            _ => vec![],
        };
        let shown = c.id.as_ref().and_then(|id| d.shown(id));
        let ask = shown
            .filter(|a| a.following.is_none() && a.phase.running())
            .and_then(|a| a.asks().next());
        if let (Some(a), Some(id)) = (ask, &c.id) {
            if self
                .chat
                .gate
                .as_ref()
                .is_none_or(|g| g.chat != *id || g.ask != a.id)
            {
                self.chat.gate = Some(Gate::new(&vm_id, id, a, self.now));
            }
        } else {
            self.chat.gate = None;
        }
        if let Some(gate) = &mut self.chat.gate {
            let visible = !self.covered
                && self.dialog.is_none()
                && self.chat.menu.is_none()
                && self.chat.code.is_none();
            if visible && !gate.visible {
                gate.since = self.now;
            }
            gate.visible = visible;
        }
        button(s, 1, 0, "‹", BOLD, Act::Toggle);
        button(s, 3, 0, &middle(&title, s.w - 10), BOLD, Act::Chats);
        button(s, s.w - 6, 0, "+", BOLD, Act::New);
        button(s, s.w - 3, 0, "…", BOLD, Act::More);
        let model = shown.map_or(c.draft.model.as_deref(), |a| a.model.as_deref());
        let model = view::active_model(
            &models,
            model,
            shown.and_then(|s| s.running_model.as_deref()),
            w,
        );
        let effort = shown
            .map_or(c.draft.effort.as_deref(), |a| a.effort.as_deref())
            .unwrap_or_default();
        let left = button(s, 1, s.h - 1, preset, DIM, Act::Switch(Page::Scope));
        let effort = view::detail(effort);
        let label = [chip, model.as_str(), effort.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let agent = middle(&label, s.w.saturating_sub(left + 2));
        button(s, left, s.h - 1, &agent, BOLD, Act::Model);
        let active = shown.is_some_and(|a| a.phase.running());
        if let (Some(h), Some(shown)) = (head.as_ref(), shown)
            && shown.following.is_some()
        {
            let row = view::row(h, Some(shown), w);
            s.fit(2, s.h - 2, s.w - 4, &row.line, ink(s, row.tone));
            c.history.draw(s, 1, s.h - 3, shown, w);
            return;
        }
        let (label, act) = if off {
            (w.t("ai.turn_on_send"), Act::Send)
        } else if active {
            (w.t("ai.stop"), Act::Stop)
        } else {
            (w.t("ai.send"), Act::Send)
        };
        button(
            s,
            1,
            s.h - 2,
            &format!("Tab {}", w.t("word.more")),
            DIM,
            Act::More,
        );
        let key = if active { "F5" } else { "Enter" };
        let text = format!("{key} {label}");
        button(
            s,
            s.w.saturating_sub(text.width() + 2),
            s.h - 2,
            &text,
            BOLD,
            act,
        );
        let mut bottom = if let Some(g) = self.chat.gate.as_ref().filter(|g| g.typing) {
            let secret = ask.is_some_and(
                |a| matches!(&a.what,What::Question(q) if q.get(g.index).is_some_and(|q|q.secret)),
            );
            editor(s, &g.edit, w.t("ai.other_answer"), secret, focus)
        } else if self.chat.folder {
            editor(s, &c.draft.folder, w.t("folder.one"), false, focus)
        } else {
            editor(s, &c.draft.edit, w.t("ai.chat_prompt"), false, focus)
        };
        if let Some(progress) = self.chat.setup.get(&(vm_id.clone(), provider)) {
            bottom -= 1;
            let text = progress.text(s.w - 4, w, self.now, self.reduced);
            s.fit(2, bottom, s.w - 4, &text, DIM);
        }
        if off && bottom > 2 {
            bottom -= 1;
            s.fit(
                2,
                bottom,
                s.w - 4,
                &w.fill("ai.sandbox_off", &[("vm", &name)]),
                s.colors.attention(),
            );
        }
        if let Some(gate) = &mut self.chat.gate
            && let Some(a) = ask
        {
            let card = view::card(a, &name, w);
            bottom = gate.draw(s, bottom, &card, w);
        }
        if let (Some(h), Some(shown)) = (head.as_ref(), shown) {
            let row = view::row(h, Some(shown), w);
            if bottom > 2 && (active || shown.following.is_some()) {
                bottom -= 1;
                button(
                    s,
                    2,
                    bottom,
                    &middle(&row.line, s.w - 5),
                    ink(s, row.tone),
                    Act::Work,
                );
            }
            if bottom > 2 && shown.unsaved {
                bottom -= 1;
                s.put(2, bottom, w.t("ai.storage"), s.colors.error());
            }
            if let Some(queued) = shown.waiting.first().filter(|_| bottom > 3) {
                bottom -= 1;
                let label = if shown.unsent {
                    w.t("ai.unsent")
                } else {
                    w.t("ai.waiting")
                };
                button(s, 2, bottom, &middle(label, s.w - 4), DIM, Act::More);
                bottom -= 1;
                s.put(2, bottom, &middle(&view::detail(queued), s.w - 4), DIM);
            }
            let mut named = h.clone();
            named.vm.clone_from(&name);
            if let Some(end) = view::end(shown, &named, w) {
                if let Some(help) = end.help.filter(|_| bottom > 2) {
                    bottom -= 1;
                    button(s, 2, bottom, help.label(w), BOLD, Act::Retry(help));
                }
                if let Some(detail) = end.detail.filter(|_| bottom > 2) {
                    bottom -= 1;
                    s.put(2, bottom, &middle(&detail, s.w - 4), DIM);
                }
                let lines = exact(&end.text, s.w - 4);
                for line in lines.iter().rev().take(bottom.saturating_sub(2)) {
                    bottom -= 1;
                    s.put(2, bottom, line, NORMAL);
                }
            }
            c.history.draw(s, 2, bottom, shown, w);
        } else if c.id.is_some() {
            s.put(2, 2, w.t("word.loading"), DIM);
        } else {
            let mut y = 2;
            if y + 5 < bottom {
                button(
                    s,
                    2,
                    y,
                    &format!("{} · {}", w.t("ai.start_here"), name),
                    BOLD,
                    Act::Sandboxes,
                );
                y += 1;
            }
            let folder = format!(
                "{}  {}",
                w.t("folder.one"),
                view::detail(&c.draft.folder.text)
            );
            button(s, 2, y, &middle(&folder, s.w - 4), DIM, Act::Folder);
            y += 1;
            if let Some(ai::View::Ready(agents)) = status
                && let Some(agent) = agents.iter().find(|a| a.provider == provider)
                && !matches!(agent.state, ai::Availability::Ready(_))
                && y + 1 < bottom
            {
                let act = Account::for_state(&agent.state);
                let label = w.t(match act {
                    Account::Login => "ai.login_browser",
                    Account::Install => "ai.install",
                    _ => "word.try_again",
                });
                let (text, tone) = view::agent(agent, w);
                s.put(2, y, &text, ink(s, tone));
                button(
                    s,
                    2,
                    y + 1,
                    label,
                    BOLD,
                    Act::Account(vm_id.clone(), provider, act),
                );
                y += 2;
            }
            for k in SUGGESTIONS {
                if y >= bottom {
                    break;
                }
                button(
                    s,
                    2,
                    y,
                    &middle(w.t(k), s.w - 4),
                    NORMAL.add_modifier(Modifier::UNDERLINED),
                    Act::Suggest(k),
                );
                y += 1;
            }
            if y < bottom {
                button(s, 2, y, w.t("scene.card.both"), DIM, Act::Switch(Page::All));
            }
        }
    }

    pub(in crate::tui) fn chat_notice(&self, s: &mut Screen<'_>) {
        if self.chat_open()
            || self.ai_page() == Some(Page::All)
            || self.dialog.is_some()
            || self.cmd.active && self.in_form()
        {
            return;
        }
        let (Some(snapshot), Some(d)) = (self.session.snapshot(), &self.session.ai) else {
            return;
        };
        for vm in &snapshot.vms {
            if let Some(h) = d.chats(&vm.id).iter().find(|h| h.asks > 0) {
                let text = self.words.fill("ai.notice.ask", &[("vm", &vm.name)]);
                let y = s.h - 2;
                let width = s.w.saturating_sub(2).min(48);
                let x = s.w - width - 1;
                let question = d
                    .shown(&h.chat)
                    .and_then(|shown| shown.asks().next())
                    .map(|ask| view::card(ask, &vm.name, self.words).title);
                let label = format!(
                    "{} · {}",
                    question.as_deref().unwrap_or(&text),
                    self.words.t("word.open")
                );
                let label = if question.is_some() {
                    format!("{} · {label}", vm.short_name())
                } else {
                    label
                };
                s.put(x, y, &" ".repeat(width), NORMAL);
                button(
                    s,
                    x,
                    y,
                    &middle(&label, width.saturating_sub(2)),
                    s.colors.attention(),
                    Act::Select(vm.id.clone(), h.chat.clone()),
                );
                break;
            }
        }
    }
}
