use super::transcript::exact;
use super::*;
use ratatui::style::Modifier;

pub(super) fn tab(what: &What) -> usize {
    match what {
        What::Files(_) => 1,
        What::Container { .. } => 2,
        _ => 0,
    }
}

pub(super) fn steps(shown: &Shown) -> Vec<&ai::Step> {
    shown
        .items
        .iter()
        .rev()
        .filter_map(|i| match i {
            Item::Step(step) => Some(step),
            _ => None,
        })
        .collect()
}

impl Tui {
    pub(in crate::tui) fn touched_section(&self) -> Option<Section> {
        let (_, shown) = self.conversation()?;
        match shown.touching.as_ref()? {
            What::App { .. } => Some(Section::Apps),
            What::Container {
                kind: ai::ContainerKind::Image,
                ..
            } => Some(Section::Images),
            What::Container {
                kind: ai::ContainerKind::Container,
                ..
            } => Some(Section::Containers),
            _ => None,
        }
    }

    pub(in crate::tui) fn touching(&self, vm: &str, name: &str) -> Option<String> {
        use crate::nav::Tab;
        use crate::session::inside::What as Guest;
        use ai::ContainerKind as Kind;
        let d = self.session.ai.as_ref()?;
        let section = self.guest_page()?;
        d.chats(vm).iter().find_map(|h| {
            let shown = d.shown(&h.chat)?;
            let touched = match (section, shown.touching.as_ref()?) {
                (Guest::Apps(_), What::App { id }) => id == name,
                (Guest::Podbag(group), What::Container { kind, name: n, .. }) if n == name => {
                    matches!(
                        (group, kind),
                        (Tab::Containers, Kind::Container)
                            | (Tab::Images, Kind::Image)
                            | (Tab::Volumes, Kind::Volume)
                            | (Tab::Networks, Kind::Network)
                    )
                }
                _ => false,
            };
            touched.then(|| view::row(h, Some(shown), self.words).line)
        })
    }

    pub(super) fn open_work(&mut self, vm: &str) {
        if !self.has_chat() {
            return;
        }
        if self.head().is_none()
            && let Some(id) = self
                .session
                .ai
                .as_ref()
                .and_then(|d| d.chats(vm).first())
                .map(|h| h.chat.clone())
        {
            self.open_chat(vm, Some(id));
        }
        self.chat.work = Some(vm.to_string());
        self.chat.focus = false;
        self.chat.step = None;
        self.chat.tab = None;
        self.chat.scroll = 0;
        if self.chat.alone
            && let Some(c) = self.chat.columns.get_mut(vm)
        {
            c.open = false;
        }
    }

    pub(in crate::tui) fn draw_work(&mut self, s: &mut Screen<'_>) {
        let Some((head, shown)) = self.conversation() else {
            return;
        };
        let w = self.words;
        let mut y = 2;
        if let Some(vm) = self.session.chosen() {
            let x = s.fit(2, y, s.w.saturating_sub(22), &vm.name, BOLD);
            let x = self.power_switch(s, vm, x + 1, y);
            let status = self
                .session
                .wait_text(vm)
                .unwrap_or_else(|| self.session.state_text(vm).into());
            s.fit(x + 1, y, s.w.saturating_sub(x + 2), &status, DIM);
            y += 1;
        }
        let mut x = 2;
        let current = self.chat.tab.unwrap_or_else(|| {
            shown
                .touching
                .as_ref()
                .map(tab)
                .or_else(|| {
                    shown.items.iter().rev().find_map(|i| match i {
                        Item::Step(a) => Some(tab(&a.what)),
                        _ => None,
                    })
                })
                .unwrap_or_default()
        });
        for (i, key) in ["scene.ctl.command", "scene.ctl.file", "sidebar.containers"]
            .iter()
            .enumerate()
        {
            let style = if i == current {
                BOLD.add_modifier(Modifier::UNDERLINED)
            } else {
                DIM
            };
            x = button(s, x, y, w.t(key), style, Act::Tab(i));
        }
        y += 1;
        if shown.phase.running() && shown.following.is_none() {
            let label = view::status(shown, head.provider, w);
            let end = s.put(2, y, &label, s.colors.agent()) + 2;
            button(s, end, y, w.t("ai.stop"), BOLD, Act::Stop);
            y += 1;
        }
        let steps = steps(shown);
        let at = self
            .chat
            .step
            .as_ref()
            .and_then(|id| steps.iter().position(|s| &s.id == id))
            .or_else(|| steps.iter().position(|s| tab(&s.what) == current));
        let mut detail = vec![];
        if let Some(step) = at.and_then(|i| steps.get(i)) {
            let line = view::line(step, w);
            s.put(
                2,
                y,
                &middle(&line.label, s.w - 4),
                ink(s, line.tone).patch(BOLD),
            );
            y += 1;
            let room = s.w - 5;
            match &step.what {
                What::Files(files) => {
                    for file in files {
                        let file = view::file(file);
                        detail.push((
                            format!("{}  +{} −{}", file.name, file.plus, file.minus),
                            BOLD,
                        ));
                        for change in file.lines {
                            let prefix = match change.kind {
                                view::DiffKind::Added => "+",
                                view::DiffKind::Removed => "-",
                                _ => " ",
                            };
                            detail.push((format!("{prefix} {}", change.text), NORMAL));
                        }
                        if file.cut {
                            detail.push((w.t("ai.cut").into(), DIM));
                        }
                    }
                }
                _ => {
                    if let Some(text) = line.mono {
                        detail.extend(exact(&text, room).into_iter().map(|v| (v, BOLD)));
                    }
                    if !step.output.text.is_empty() {
                        for row in step.output.text.split('\n') {
                            detail.extend(
                                exact(&view::detail(row), room)
                                    .into_iter()
                                    .map(|v| (v, NORMAL)),
                            );
                        }
                    }
                    if step.output.cut > 0 {
                        detail.push((w.t("ai.cut").to_owned(), DIM));
                    }
                }
            }
        } else {
            s.fit(2, y, s.w - 4, w.t("ai.work.empty"), DIM);
            y += 1;
        }
        let room = (s.h - y).saturating_sub(4).max(1);
        let start = self.chat.scroll.min(detail.len().saturating_sub(room));
        for (text, style) in detail.iter().skip(start).take(room) {
            s.fit(2, y, s.w - 4, text, *style);
            y += 1;
        }
        let label = if self.chat.step.is_none() {
            w.t("ai.work.history")
        } else {
            w.t("ai.work.live")
        };
        button(s, 2, y, label, DIM, Act::Live);
        y += 1;
        let start = (at.unwrap_or_default() + 1).saturating_sub((s.h - y).saturating_sub(1));
        for (i, step) in steps
            .iter()
            .enumerate()
            .skip(start)
            .take((s.h - y).saturating_sub(1))
        {
            let line = view::line(step, w);
            let mark = match step.state {
                ai::StepState::Done => "✓",
                ai::StepState::Failed => "×",
                ai::StepState::Refused => w.t("ai.work.refused"),
                ai::StepState::Unknown => w.t("ai.work.unknown"),
                _ => "◉",
            };
            let label = format!("{mark} {}  {}", line.label, line.took.unwrap_or_default());
            button(
                s,
                2,
                y,
                &middle(&label, s.w - 4),
                if Some(i) == at {
                    REVERSE
                } else {
                    ink(s, line.tone)
                },
                Act::Step(step.id.clone()),
            );
            y += 1;
        }
        work_keys(s, w);
    }
}

fn work_keys(s: &mut Screen<'_>, w: Words) {
    let x = button(
        s,
        2,
        s.h - 1,
        &format!("c {}", w.t("ai.chat")),
        BOLD,
        Act::Toggle,
    );
    button(
        s,
        x,
        s.h - 1,
        &format!("↑↓ {}", w.t("ai.work.history")),
        DIM,
        Act::Live,
    );
}
