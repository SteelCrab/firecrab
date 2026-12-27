use super::*;
use crate::tui::dialog::Panel;
use crate::tui::screen::Button;
use ratatui::text::Span;

impl Tui {
    pub(in crate::tui) fn menu_ai(&mut self, title: String, entries: Vec<(String, Act)>) {
        if let Some(g) = &mut self.chat.gate {
            g.visible = false;
        }
        self.chat.menu = Some(Menu {
            source: false,
            title,
            entries,
            at: 0,
        });
        if let Some(menu) = &mut self.chat.menu
            && menu.confirmation()
        {
            menu.at = 1;
        }
        self.hits.clear();
    }

    pub(in crate::tui) fn chat_menu(&mut self, s: &mut Screen<'_>) {
        if let Some(code) = &mut self.chat.code {
            code.draw(s, self.words);
            return;
        }
        let Some(menu) = &self.chat.menu else {
            return;
        };
        s.cursor = None;
        s.hits.clear();
        if let Some(pictures) = &mut s.pictures {
            pictures.clear();
        }
        if menu.confirming_logout() {
            menu.draw_logout(s, self.words);
            return;
        }
        if let Some(provider) = menu.installer() {
            menu.draw_install(s, provider, self.words);
            return;
        }
        let mut p = Panel::new(s, 70);
        for (i, (text, _)) in menu.entries.iter().enumerate() {
            let style = if i == menu.at { REVERSE } else { NORMAL };
            let text = middle(text, p.room());
            p.row(Span::styled(text, style), Some(Hit::Chat(Act::Menu(i))));
        }
        p.focus = Some(menu.at);
        let w = self.words;
        p.draw(
            s,
            &menu.title,
            &[
                Button::enter(w.t("word.choose")),
                Button::new("Esc", w.t("word.cancel")),
            ],
            0,
            1,
            1,
        );
    }

    pub(in crate::tui) fn more_chats(&mut self, vm: &str) {
        let mut entries = vec![(self.words.t("ai.new_chat").into(), Act::New)];
        if let Some(d) = &self.session.ai {
            for h in d.chats(vm) {
                let row = view::row(h, d.shown(&h.chat), self.words);
                entries.push((
                    format!(
                        "{}  {} · {}",
                        view::provider(h.provider),
                        row.title,
                        row.line
                    ),
                    Act::Select(vm.into(), h.chat.clone()),
                ));
            }
        }
        if self.chat_vm() != Some(vm) {
            self.open_link(Link::Sandbox(vm.to_owned()));
        }
        self.menu_ai(self.words.t("ai.more_chats").into(), entries);
    }

    fn more_actions(&mut self, vm: &str) {
        let w = self.words;
        let mut entries = vec![
            (w.t("ai.new_chat").into(), Act::New),
            (w.t("ai.more_chats").into(), Act::Chats),
            (w.t("ai.scope").into(), Act::Switch(Page::Scope)),
            (w.t("ai.accounts").into(), Act::Switch(Page::Accounts)),
            (w.t("ai.all").into(), Act::Switch(Page::All)),
        ];
        if let Some((head, shown)) = self.conversation() {
            entries.push((w.t("ai.work").into(), Act::Work));
            if shown.holder != Holder::Nobody && shown.following.is_none() {
                let (_, label) = view::holder(shown, head.provider, w);
                entries.push((
                    label.into(),
                    if shown.holder == Holder::Agent {
                        Act::Take
                    } else {
                        Act::Give
                    },
                ));
                entries.push((w.t("ai.stop").into(), Act::Stop));
            }
            let queue = ai::Draft::Queue(head.chat.clone());
            let held = self.session.ai.as_ref().is_some_and(|d| {
                d.blocked_in(vm)
                    .iter()
                    .any(|(draft, hold)| *draft == queue && hold.words().1.is_some())
            });
            for (i, t) in shown.waiting.iter().enumerate() {
                let text = view::name(t, w);
                if shown.unsent && i == 0 {
                    let key = if held { "ai.hold.send" } else { "ai.send" };
                    entries.push((w.t(key).into(), Act::Resume));
                }
                if head.provider == Provider::Codex && !shown.unsent {
                    entries.push((format!("{}  {text}", w.t("ai.send_now")), Act::Now(i)));
                }
                entries.push((
                    format!("{}  {text}", w.t("ai.remove_waiting")),
                    Act::Remove(i),
                ));
            }
            if let Some(g) = &self.chat.gate {
                entries.push((w.t("word.more").into(), Act::Full));
                if let Some(ask) = shown.asks().find(|a| a.id == g.ask)
                    && let What::Question(q) = &ask.what
                    && let Some(query) = q.get(g.index)
                {
                    for (i, (name, _)) in query.options.iter().enumerate() {
                        entries.push((view::detail(name), Act::Query(i)));
                    }
                    if query.free {
                        entries.push((w.t("ai.other_answer").into(), Act::Query(usize::MAX)));
                    }
                    if query.many {
                        entries.push((w.t("ai.continue").into(), Act::Query(usize::MAX - 1)));
                    }
                }
            }
            if let Some(c) = self.chat.columns.get(vm) {
                for &(i, k) in &c.history.codes {
                    for (key, action) in [
                        ("word.open", Act::Read(i, k)),
                        ("word.copy", Act::Code(i, k)),
                    ] {
                        entries.push((format!("{}  #{}.{}", w.t(key), i + 1, k + 1), action));
                    }
                }
            }
        } else {
            entries.push((w.t("ai.agent").into(), Act::Model));
            entries.push((w.t("keys.folder").into(), Act::Folder));
            for key in column::SUGGESTIONS {
                entries.push((w.t(key).into(), Act::Suggest(key)));
            }
        }
        self.menu_ai(w.t("word.more").into(), entries);
    }

    fn models_menu(&mut self, vm: &str, provider: Option<Provider>) {
        let w = self.words;
        let mut entries = vec![];
        if let Some(p) = provider {
            let Some(desk) = &mut self.session.ai else {
                return;
            };
            let column = self.chat.columns.entry(vm.into()).or_default();
            column.draft.provider = p;
            column.draft.model = None;
            column.draft.effort = None;
            entries.push((w.t("ai.default").into(), Act::Back));
            match desk.models(vm, p) {
                ai::View::Ready(models) => {
                    for model in models {
                        let name = view::detail(&model.name);
                        entries.push((name.clone(), Act::PickModel(model.id.clone(), None)));
                        for effort in model.efforts {
                            let label =
                                format!("{name} · {}  {}", w.t("ai.effort"), view::detail(&effort));
                            entries.push((label, Act::PickModel(model.id.clone(), Some(effort))));
                        }
                    }
                }
                ai::View::Failed(error) => entries.push((view::detail(&error), Act::Back)),
                ai::View::Off => entries.push((w.t(ai::AGENT_OFF).into(), Act::Back)),
                ai::View::Loading => entries.push((w.t("guest.checking").into(), Act::Agent(p))),
            }
            self.menu_ai(w.t("ai.model").into(), entries);
        } else {
            for p in [Provider::Codex, Provider::Claude] {
                entries.push((view::provider(p).into(), Act::Agent(p)));
            }
            self.menu_ai(w.t("ai.agent").into(), entries);
        }
    }

    fn editable_chat(&mut self) -> Option<&mut Edit> {
        if self
            .conversation()
            .is_some_and(|(_, s)| s.following.is_some())
        {
            return None;
        }
        if let Some(g) = self.chat.gate.as_mut().filter(|g| g.typing) {
            return Some(&mut g.edit);
        }
        let vm = self.session.chosen()?;
        let c = self.chat.columns.get_mut(&vm.id)?;
        c.draft.wait = None;
        c.draft.turn_on = false;
        if self.chat.folder {
            Some(&mut c.draft.folder)
        } else {
            Some(&mut c.draft.edit)
        }
    }

    pub(in crate::tui) fn paste_chat(&mut self, text: &str) {
        if self.chat.in_panel() {
            return;
        }
        let folder = self.chat.folder;
        if let Some(edit) = self.editable_chat() {
            let clean: String = text
                .chars()
                .filter(|c| !c.is_control() || !folder && *c == '\n')
                .collect();
            edit.insert(&clean);
        }
    }

    pub(in crate::tui) fn chat_key(&mut self, key: KeyEvent, quiet: bool) -> Option<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(code) = &mut self.chat.code {
            match key.code {
                Esc => return self.chat_action(Act::CloseCode),
                Char('c' | 'C') => return self.chat_action(Act::CopyCode),
                _ => code.at = super::super::commands::moved(key.code, code.at, usize::MAX),
            }
            return Some(Effect::Redraw);
        }
        if let Some(m) = &mut self.chat.menu {
            match key.code {
                Esc => return self.chat_action(Act::Back),
                Char('?') if m.installer().is_some() => return self.chat_action(Act::Source),
                Left | Right | Up | Down | Tab | BackTab if m.confirmation() => m.at = 1 - m.at,
                Enter => {
                    if !quiet
                        && matches!(
                            m.entries.get(m.at),
                            Some((_, Act::ConfirmStop | Act::ConfirmRemoveScreen(_)))
                        )
                    {
                        return None;
                    }
                    let at = m.at;
                    return self.chat_action(Act::Menu(at));
                }
                _ => m.at = super::super::commands::moved(key.code, m.at, m.entries.len()),
            }
            return Some(Effect::Redraw);
        }
        if ctrl {
            match key.code {
                Tab | BackTab => self
                    .switch_tab(key.code == BackTab || key.modifiers.contains(KeyModifiers::SHIFT)),
                Char('k') => self.open_commands(),
                Char('b') => self.toggle_sidebar(),
                Char('n') => return self.chat_action(Act::New),
                _ => return None,
            }
            return Some(Effect::Redraw);
        }
        let vm = self.chat_vm()?.to_owned();
        if let Some(g) = &self.chat.gate
            && g.visible
            && !g.typing
            && !self.chat.folder
            && let Char(n @ '1'..='9') = key.code
            && key.kind == ratatui::crossterm::event::KeyEventKind::Press
            && self.now.saturating_duration_since(g.since) >= Duration::from_millis(400)
            && self.chat.columns.get(&vm)?.draft.edit.text.is_empty()
        {
            let index = n as usize - '1' as usize;
            let (_, shown) = self.conversation()?;
            let a = shown.asks().find(|a| a.id == g.ask)?;
            if let What::Question(q) = &a.what {
                if index < q.get(g.index)?.options.len() {
                    return self.chat_action(Act::Query(index));
                }
            } else if index < view::card(a, &vm, self.words).buttons.len() {
                return self.chat_action(Act::Choose(vm, g.chat.clone(), g.ask.clone(), index));
            }
        }
        let action = match key.code {
            Esc if self.chat.gate.as_ref().is_some_and(|g| g.full) => Act::Full,
            Esc if self.chat.folder => Act::Folder,
            Esc if self.chat.gate.as_ref().is_some_and(|g| g.typing) => {
                let g = self.chat.gate.as_mut()?;
                g.edit = Edit::default();
                g.typing = false;
                return Some(Effect::Redraw);
            }
            Esc => Act::Toggle,
            Tab | BackTab | F(3) => Act::More,
            F(2) => Act::Chats,
            F(4) => Act::Work,
            F(5) => Act::Stop,
            F(6) => Act::Full,
            F(7) => Act::Model,
            F(8) => Act::Switch(Page::Scope),
            Up | Down if self.chat.gate.as_ref().is_some_and(|g| g.full) => {
                let g = self.chat.gate.as_mut()?;
                g.offset = if key.code == Up {
                    g.offset.saturating_sub(1)
                } else {
                    g.offset.saturating_add(1)
                };
                return Some(Effect::Redraw);
            }
            PageUp | PageDown => {
                let up = key.code == PageUp;
                if let Some(g) = self.chat.gate.as_mut().filter(|g| g.full) {
                    g.offset = if up {
                        g.offset.saturating_sub(1)
                    } else {
                        g.offset + 1
                    };
                } else {
                    self.chat.columns.get_mut(&vm)?.history.scroll(up, 4);
                }
                return Some(Effect::Redraw);
            }
            Enter if self.chat.folder => Act::Folder,
            Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.paste_chat("\n");
                return Some(Effect::Redraw);
            }
            Enter if self.chat.gate.as_ref().is_some_and(|g| g.typing) => Act::Query(usize::MAX),
            Enter => Act::Send,
            code => {
                self.editable_chat()?.key(code);
                return Some(Effect::Redraw);
            }
        };
        self.chat_action(action)
    }

    fn answer_query(&mut self, index: usize) {
        let Some(g) = &mut self.chat.gate else {
            return;
        };
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let Some(ask) = d
            .shown(&g.chat)
            .and_then(|s| s.asks().find(|a| a.id == g.ask))
        else {
            return;
        };
        let What::Question(queries) = &ask.what else {
            return;
        };
        let Some(q) = queries.get(g.index) else {
            return;
        };
        let answers = &mut g.answers[g.index];
        if index == usize::MAX && q.free {
            if !g.typing {
                g.typing = true;
                return;
            }
            if g.edit.text.trim().is_empty() {
                return;
            }
            if !q.many {
                answers.clear();
            }
            answers.push(std::mem::take(&mut g.edit.text));
            g.edit = Edit::default();
            g.typing = false;
        } else if let Some((label, _)) = q.options.get(index) {
            if let Some(i) = answers.iter().position(|a| a == label) {
                answers.remove(i);
            } else {
                answers.push(label.clone());
            }
            if q.many {
                return;
            }
        } else if answers.is_empty() {
            return;
        }
        if g.index + 1 < queries.len() {
            g.index += 1;
            g.offset = 0;
            g.since = self.now;
            return;
        }
        let values = queries
            .iter()
            .zip(std::mem::take(&mut g.answers))
            .map(|(q, a)| (q.id.clone(), a))
            .collect();
        let news = d.answer(&g.chat, &g.ask, Choice::Told(values));
        self.chat.gate = None;
        self.ai_news(news);
    }

    fn send_chat(&mut self, vm: &str) {
        let Some(host) = self.session.vm(vm) else {
            return;
        };
        let Some(c) = self.chat.columns.get_mut(vm) else {
            return;
        };
        let draft = &mut c.draft;
        if draft.edit.text.trim().is_empty() {
            return;
        }
        if host.state.can_start() {
            if !self.session.is_busy(vm) {
                draft.turn_on = true;
                self.act(crate::host::Action::Start(vm.to_owned()));
            }
            return;
        }
        if host.state != VmState::Running {
            return;
        }
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let place = place(vm, c.id.as_ref());
        if matches!(
            d.blocked(&place, &draft.edit.text),
            Some(ai::Hold::Mine | ai::Hold::Failed)
        ) {
            let news = d.give_back(&place, &draft.edit.text);
            return self.ai_news(news);
        }
        let news = if let Some(id) = &c.id {
            if d.shown(id).is_none_or(|s| s.following.is_some()) {
                return;
            }
            d.say(id, &draft.edit.text)
        } else {
            let provider = draft.provider;
            match d.agents(vm) {
                ai::View::Failed(reason) => {
                    self.say(view::detail(&reason), true);
                    return;
                }
                ai::View::Ready(agents) => {
                    let Some(agent) = agents.iter().find(|a| a.provider == provider) else {
                        self.say(self.words.t("ai.offline").into(), true);
                        return;
                    };
                    let action = Account::for_state(&agent.state);
                    draft.wait = match action {
                        Account::Ready => return self.start_chat(vm),
                        Account::Login => Some(Wait::Login),
                        Account::Install => Some(Wait::Install),
                        _ => None,
                    };
                    self.account(vm, provider, action);
                    return;
                }
                ai::View::Off => {
                    self.say(self.words.t(ai::AGENT_OFF).into(), false);
                    return;
                }
                ai::View::Loading => {
                    draft.wait = Some(Wait::Discover);
                    return;
                }
            }
        };
        if !news.iter().any(failed) {
            draft.edit = Edit::default();
            draft.turn_on = false;
            c.history.end();
        }
        self.ai_news(news);
    }

    /// Sends a refused task of the open column again once its screen came back.
    pub(super) fn hand_over(&mut self) {
        let Some(vm) = self.chat_vm().map(str::to_owned) else {
            return;
        };
        if !self.chat_open() {
            return;
        }
        let (Some(c), Some(d)) = (self.chat.columns.get(&vm), &mut self.session.ai) else {
            return;
        };
        let draft = place(&vm, c.id.as_ref());
        if d.blocked(&draft, &c.draft.edit.text) == Some(ai::Hold::Ready) {
            return self.send_chat(&vm);
        }
        if let Some(id) = c.id.clone()
            && unsent(d, &id).is_some_and(|(_, hold)| hold == ai::Hold::Ready)
        {
            let news = d.send_waiting(&id);
            self.ai_news(news);
        }
    }

    fn start_chat(&mut self, vm: &str) {
        let Some(c) = self.chat.columns.get_mut(vm) else {
            return;
        };
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let draft = &mut c.draft;
        let provider = draft.provider;
        let mut new = ai::NewChat::new(provider, &draft.edit.text);
        new.model = draft.model.clone();
        new.effort = draft.effort.clone();
        new.folder = draft.folder.text.clone();
        let news = d.start(vm, new);
        if !news.iter().any(failed) {
            c.id = d.chats(vm).first().map(|h| h.chat.clone());
            draft.wait = None;
            draft.edit = Edit::default();
            draft.turn_on = false;
            c.history.end();
        }
        self.ai_news(news);
    }

    pub(super) fn continue_setup(&mut self) {
        let Some(vm) = self.chat_vm().map(str::to_owned) else {
            return;
        };
        let Some(c) = self.chat.columns.get(&vm) else {
            return;
        };
        let Some(wait) = c.draft.wait else { return };
        if self.chat.in_panel() || self.dialog.is_some() {
            return;
        }
        let provider = c.draft.provider;
        if c.id.is_some() || !self.chat_open() && self.ai_page() != Some(Page::Accounts) {
            self.cancel_wait(&vm, provider);
            return;
        }
        let Some(d) = &mut self.session.ai else {
            return;
        };
        match d.agents(&vm) {
            ai::View::Failed(reason) => {
                self.cancel_wait(&vm, provider);
                self.say(view::detail(&reason), true);
                return;
            }
            ai::View::Ready(agents) => {
                let Some(agent) = agents.iter().find(|a| a.provider == provider) else {
                    return;
                };
                match agent.state {
                    ai::Availability::Ready(_) => {}
                    ai::Availability::NoLogin if wait != Wait::Login => {}
                    _ if wait == Wait::Discover => {}
                    _ => return,
                }
            }
            _ => return,
        }
        self.cancel_wait(&vm, provider);
        self.open_link(Link::Sandbox(vm.clone()));
        self.chat.focus = true;
        self.send_chat(&vm);
    }

    pub(in crate::tui) fn resume_chat(&mut self) {
        let Some(vm) = self.session.chosen() else {
            return;
        };
        if vm.state == VmState::Running
            && self
                .chat
                .columns
                .get(&vm.id)
                .is_some_and(|c| c.draft.turn_on)
        {
            let vm = vm.id.clone();
            if let Some(c) = self.chat.columns.get_mut(&vm) {
                c.draft.turn_on = false;
            }
            self.send_chat(&vm);
        }
    }

    pub(in crate::tui) fn chat_action(&mut self, action: Act) -> Option<Effect> {
        let w = self.words;
        if matches!(action, Act::Source) {
            let menu = self.chat.menu.as_mut()?;
            menu.installer()?;
            menu.source = !menu.source;
            return Some(Effect::Redraw);
        }
        if let Act::Menu(i) = action {
            let (_, act) = self.chat.menu.take()?.entries.into_iter().nth(i)?;
            return self.chat_action(act);
        }
        self.chat.menu = None;
        let vm = self.chat_vm().unwrap_or_default().to_string();
        let id = self.head().map(|h| h.chat.clone());
        match action {
            Act::Menu(_) | Act::Source | Act::OffRow(..) => {}
            Act::Back => {
                if let Some(c) = self.chat.columns.get_mut(&vm)
                    && c.draft.wait == Some(Wait::Install)
                {
                    c.draft.wait = None;
                }
            }
            Act::Toggle => self.toggle_chat(),
            Act::Focus => self.chat.focus = true,
            Act::New => self.open_chat(&vm, None),
            Act::Select(v, c) => {
                self.chat.gate = None;
                self.open_chat(&v, Some(c));
            }
            Act::Chats => self.more_chats(&vm),
            Act::More => self.more_actions(&vm),
            Act::Switch(p) => self.open_ai_page(p),
            Act::Work => self.open_work(&vm),
            Act::End => self.chat.columns.get_mut(&vm)?.history.end(),
            Act::Folder => self.chat.folder = !self.chat.folder,
            Act::Model if self.conversation().is_none() => self.models_menu(&vm, None),
            Act::Model => {}
            Act::Agent(p) => self.models_menu(&vm, Some(p)),
            Act::PickModel(model, effort) => {
                let draft = &mut self.chat.columns.get_mut(&vm)?.draft;
                draft.model = Some(model);
                draft.effort = effort;
            }
            Act::Suggest(k) => {
                self.chat.columns.get_mut(&vm)?.draft.edit = Edit::new(w.t(k).into())
            }
            Act::Full => {
                if let Some(g) = &mut self.chat.gate {
                    g.full = !g.full;
                    g.offset = 0;
                }
            }
            Act::Query(i) => self.answer_query(i),
            Act::Choose(v, c, a, i) => {
                let desk = self.session.ai.as_mut()?;
                let shown = desk.shown(&c)?;
                if shown.following.is_some() {
                    return None;
                }
                let ask = shown.asks().find(|ask| ask.id == a)?;
                let choice = view::card(ask, &v, w).buttons.into_iter().nth(i)?.0;
                let news = desk.answer(&c, &a, choice);
                self.chat.gate = None;
                self.ai_news(news);
            }
            Act::Send => self.send_chat(&vm),
            Act::Stop | Act::Take | Act::Give | Act::Now(_) | Act::Remove(_) | Act::Resume => {
                let id = id?;
                let d = self.session.ai.as_mut()?;
                let news = match action {
                    Act::Stop => d.stop(&id),
                    Act::Take => d.take(&id),
                    Act::Give => d.give(&id),
                    Act::Now(i) => d.add(&id, i),
                    Act::Remove(i) => d.remove_waiting(&id, i),
                    _ => resume(d, &id),
                };
                self.ai_news(news);
            }
            Act::Code(i, n) | Act::Read(i, n) => {
                let text = self.chat.columns.get(&vm)?.history.code(i, n)?.to_owned();
                if matches!(action, Act::Code(..)) {
                    self.chat.private_copy = Some(text);
                } else {
                    self.chat.code = Some(Code { text, at: 0 });
                    self.chat.focus = true;
                }
            }
            Act::CopyCode => self.chat.private_copy = Some(self.chat.code.as_ref()?.text.clone()),
            Act::CloseCode => self.chat.code = None,
            Act::Tab(n) => {
                self.chat.tab = Some(n);
                self.chat.step = None;
                self.chat.scroll = 0;
                self.chat.focus = false;
            }
            Act::Live => {
                self.chat.tab = None;
                self.chat.step = None;
                self.chat.scroll = 0;
            }
            Act::Step(id) => {
                let steps = work::steps(self.conversation()?.1);
                let selected = steps.iter().find(|s| s.id == id)?;
                self.chat.tab = Some(work::tab(&selected.what));
                self.chat.focus = false;
                self.chat.step = Some(id);
                self.chat.scroll = 0;
            }
            Act::OffList(p, open) => {
                self.chat.off.insert(p, !open);
            }
            Act::Row(i) | Act::RowMenu(i) => {
                let row = self.chat.actions.get(i)?;
                self.chat.page_at = i;
                self.chat.gate = None;
                if matches!(action, Act::RowMenu(_)) {
                    self.menu_ai(w.t("containers.more").into(), row.extra.clone());
                }
            }
            Act::Inspect(vm, id) => {
                self.open_chat(&vm, Some(id));
                self.open_work(&vm);
            }
            Act::Presets => {
                let preset = self.session.ai.as_ref()?.rights(&vm).preset();
                let entries = pages::MODES
                    .into_iter()
                    .map(|p| (view::preset(Some(p), w).0.into(), Act::Preset(p)))
                    .collect();
                self.menu_ai(w.t("ai.scope.preset").into(), entries);
                self.chat.menu.as_mut()?.at = pages::MODES
                    .iter()
                    .position(|&p| Some(p) == preset)
                    .unwrap_or(0);
            }
            Act::Preset(p) => {
                let news = self.session.ai.as_mut()?.set_rights(&vm, p.rights());
                self.ai_news(news);
                self.say(w.t("ai.scope_now").into(), false);
            }
            Act::Rules(reach) => {
                let current = self.session.ai.as_ref()?.rights(&vm)[reach];
                let rules = [ai::Rule::Ask, ai::Rule::Allow, ai::Rule::Block];
                let entries = rules
                    .into_iter()
                    .map(|rule| {
                        let text = view::rule(rule, w);
                        let mark = if rule == current { "●" } else { "○" };
                        (format!("{mark} {text}"), Act::Rule(reach, rule))
                    })
                    .collect();
                self.menu_ai(view::reach(reach, w).0.into(), entries);
                self.chat.menu.as_mut()?.at = rules.iter().position(|r| *r == current)?;
            }
            Act::Rule(reach, rule) => {
                let d = self.session.ai.as_mut()?;
                let mut rights = d.rights(&vm);
                rights[reach] = rule;
                let news = d.set_rights(&vm, rights);
                if !news.iter().any(failed) {
                    self.say(w.t("ai.scope_now").into(), false);
                }
                self.ai_news(news);
            }
            Act::Sandboxes => {
                let mut vms: Vec<_> = self.session.snapshot()?.vms.iter().collect();
                vms.sort_by_key(|vm| vm.state != VmState::Running);
                let entries = vms
                    .into_iter()
                    .map(|v| (v.short_name(), Act::Sandbox(v.id.clone())))
                    .collect();
                self.menu_ai(w.t("scene.all.sandbox").into(), entries);
            }
            Act::Sandbox(v) => {
                if self.chat_open() && self.chat_vm() != Some(&v) {
                    let draft = std::mem::take(&mut self.chat.columns.get_mut(&vm)?.draft);
                    self.open_chat(&v, None);
                    self.chat.columns.get_mut(&v)?.draft = draft;
                    return Some(Effect::Redraw);
                }
                self.session.choose(v);
                self.chat.page_at = 0;
            }
            Act::Account(v, p, a) => self.account(&v, p, a),
            Act::LoginCopy(code) => {
                let login = self.chat.login.as_ref()?;
                let text = if code {
                    login.code.as_ref()?
                } else {
                    &login.url
                };
                self.chat.private_copy = Some(text.clone());
            }
            Act::RemoveScreen(id) => {
                let name = view::name(&self.session.vm(&id)?.name, w);
                self.menu_ai(
                    w.fill("ai.screen.remove", &[("vm", &name)]),
                    vec![
                        (w.t("word.cancel").into(), Act::Back),
                        (w.t("screen.remove").into(), Act::ConfirmRemoveScreen(id)),
                    ],
                );
            }
            Act::ConfirmRemoveScreen(id) => {
                if self.session.chosen()?.id != id || !self.session.screen_in_scope(&id) {
                    return None;
                }
                let screens = &mut self.session.ai.as_mut()?.screens;
                if !screens.remove(&id) {
                    let key = screens.problem(&id).unwrap_or("screen.check_busy");
                    self.say(w.t(key).into(), true);
                }
            }
            Act::StopAll => {
                let count = self.session.ai.as_mut()?.quit().len();
                if count > 0 {
                    self.menu_ai(
                        w.count("ai.all.confirm", count as u64),
                        vec![
                            (w.t("word.cancel").into(), Act::Back),
                            (w.t("ai.all.stop").into(), Act::ConfirmStop),
                        ],
                    );
                }
            }
            Act::ConfirmStop => {
                let d = self.session.ai.as_mut()?;
                let news = d.quit().iter().flat_map(|id| d.stop(id)).collect();
                self.ai_news(news);
            }
            Act::Retry(help) => match help {
                view::Help::TurnOn => self.act(crate::host::Action::Start(vm)),
                view::Help::Login | view::Help::Install => self.open_ai_page(Page::Accounts),
                view::Help::Folder => self.chat.folder = true,
                _ => {
                    let last = self.conversation()?.1.items.iter().rev().find_map(|i| {
                        if let Item::Person(p) = i {
                            Some(p.text.clone())
                        } else {
                            None
                        }
                    })?;
                    self.chat.columns.get_mut(&vm)?.draft.edit = Edit::new(last);
                    self.send_chat(&vm);
                }
            },
        }
        Some(Effect::Redraw)
    }
}
/// The field of a column: a new chat in the sandbox, or the open chat.
pub(super) fn place(vm: &str, chat: Option<&ChatId>) -> ai::Draft {
    chat.map_or_else(
        || ai::Draft::New(vm.into()),
        |id| ai::Draft::Say(id.clone()),
    )
}

/// The unsent messages of a chat, and how they wait for the screen.
pub(super) fn unsent(d: &mut Desk, id: &ChatId) -> Option<(String, ai::Hold)> {
    let first = d.shown(id)?.waiting.first()?.clone();
    let hold = d.blocked(&ai::Draft::Queue(id.clone()), &first)?;
    Some((first, hold))
}

/// Sends the unsent messages, or gives the screen back for them once they were refused.
fn resume(d: &mut Desk, id: &ChatId) -> Vec<News> {
    match unsent(d, id) {
        Some((first, ai::Hold::Mine | ai::Hold::Failed)) => {
            d.give_back(&ai::Draft::Queue(id.clone()), &first)
        }
        _ => d.send_waiting(id),
    }
}

fn failed(news: &News) -> bool {
    matches!(
        news,
        News::Problem(_) | News::Program(_) | News::AiNeedsOn { .. } | News::Held
    )
}
