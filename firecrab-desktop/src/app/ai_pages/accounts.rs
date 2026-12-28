use super::*;

fn agent(rows: &View<Vec<ai::Agent>>, provider: Provider) -> Option<&ai::Agent> {
    let View::Ready(rows) = rows else { return None };
    rows.iter().find(|a| a.provider == provider)
}

fn last_check(a: &ai::Agent, w: Words) -> String {
    let now = SystemTime::now();
    if a.state != Availability::Unchecked
        && now
            .duration_since(a.known)
            .is_ok_and(|age| age < Duration::from_secs(60))
    {
        return w.t("ai.accounts.just_now").into();
    }
    view::offline_at(a, now, w)
}

impl Desktop {
    pub(super) fn accounts(&mut self, ui: &mut Ui, r: &mut Rect) {
        let w = self.words;
        let t = ui.theme;
        let intro = *r;
        let line = r.inset(45., 0., 14., 0.);
        r.y += 10.;
        for (key, weight, ink) in [
            ("ai.accounts.where", 600, t.ink),
            ("ai.accounts.private", 400, t.muted),
        ] {
            let style = ui.style().with_size(12.5).weight(weight).line_height(19.);
            r.y += look::paragraph(ui, (line.x, r.y), line.w, w.t(key), style, ink);
        }
        r.y += 10.;
        ui.p.icon(
            Icon::Box.id(),
            intro.with_w(45.).with_h(r.y - intro.y).center(18., 18.),
            t.ink2,
        );
        frame(ui, intro, r.y);
        let vms = self
            .session
            .snapshot()
            .map(|s| s.vms.clone())
            .unwrap_or_default();
        let Some(desk) = &mut self.session.ai else {
            return;
        };
        let mut running = Vec::new();
        let mut stopped = Vec::new();
        for vm in vms {
            let rows = desk.agents(&vm.id);
            if vm.state == VmState::Running && !matches!(rows, View::Off) {
                running.push((vm, rows));
            } else {
                stopped.push((vm, rows));
            }
        }
        let dark = self.dark(ui);
        for p in [Provider::Codex, Provider::Claude] {
            r.y += 14.;
            let group = *r;
            let mut body = r.pad(14., 0.);
            let mut top = body.with_h(45.);
            mark(ui, top.cut_left(18.), p, dark);
            top.cut_left(9.);
            let signed_in = running
                .iter()
                .filter_map(|(_, rows)| agent(rows, p))
                .filter(|a| matches!(a.state, Availability::Ready(_)))
                .count();
            inside::counted_title(ui, top, view::provider(p), signed_in);
            body.y += 45.;
            for (vm, rows) in &running {
                self.account(ui, &mut body, vm, p, rows);
            }
            if !stopped.is_empty() {
                ui.p.fill(body.with_h(1.), t.line);
                let folds = &mut self.chats.pages.off;
                let mut open = folds.get(&p).copied().unwrap_or(running.is_empty());
                if inside::off_toggle(
                    ui,
                    &mut body,
                    Id::of(("accounts-off", p)),
                    w.t("manage.off"),
                    stopped.len(),
                    &mut open,
                ) {
                    folds.insert(p, open);
                }
                if open {
                    for (vm, rows) in &stopped {
                        self.account(ui, &mut body, vm, p, rows);
                    }
                }
            }
            r.y = body.y;
            frame(ui, group, r.y);
        }
    }

    fn account(
        &mut self,
        ui: &mut Ui,
        r: &mut Rect,
        vm: &Vm,
        p: Provider,
        rows: &View<Vec<ai::Agent>>,
    ) {
        let w = self.words;
        let dark = self.dark(ui);
        let agent = agent(rows, p);
        let on = vm.state == VmState::Running && !matches!(rows, View::Off);
        let t = ui.theme;
        let state = agent.filter(|_| on).map(|a| &a.state);
        let key = Id::of(("account", &vm.id, p));
        let mut row = r.with_h(44.);
        ui.p.fill(row.with_h(1.), t.line);
        sidebar::logo(ui, row.cut_left(18.).center(16., 16.), vm, dark);
        row.cut_left(9.);
        let name = row.cut_left((r.w * 0.21).min(122.));
        let style = ui.style().weight(500);
        let name_text = cut(ui, &vm.name, name.w - 6., style);
        ui.label(name, &name_text, style, t.ink);
        if name_text != vm.name {
            ui.tooltip(Id::of(("account-name", &vm.id, p)), name, &vm.name);
        }
        let mut extra = r.inset(27., 0., 0., 0.);
        extra.y += row.h;
        let busy = on && self.setup_progress(ui, &mut extra, vm, p);
        if !busy && let Some(state) = state {
            self.account_actions(ui, &mut row, vm, p, key, state);
        }
        let (status, color) = if !on {
            (
                agent.map_or_else(|| w.t(ai::AGENT_OFF).into(), |a| last_check(a, w)),
                view::Tone::Quiet,
            )
        } else if busy
            && matches!(
                self.chats.setup.get(&(vm.id.clone(), p)),
                Some(Setup::Installing(_))
            )
        {
            work::spinner(ui, row.cut_left(20.));
            (w.t("guest.installing").into(), view::Tone::Plain)
        } else if let Some(a) = agent {
            view::agent(a, w)
        } else if let View::Failed(reason) = rows {
            (reason.clone(), view::Tone::Bad)
        } else {
            (w.t("guest.checking").into(), view::Tone::Quiet)
        };
        let style = ui.style().with_size(12.).line_height(17.);
        let ink = tone(ui, dark, color);
        let width = ui.text(&status, style).width.ceil() + 3.;
        if width <= row.w {
            ui.label(row.cut_left(width), &status, style, ink);
        } else {
            let height = ui.p.layout_wrapped(&status, style, row.w).height;
            ui.paragraph(
                row.x,
                row.y + ((row.h - height) * 0.5).max(5.),
                row.w,
                &status,
                style,
                ink,
            );
            extra.y += (height + 10. - row.h).max(0.);
            row.w = 0.;
        }
        if !busy && let Some(Availability::Ready(version)) = state {
            let version = view::detail(version);
            if row.w > ui.text(&version, style).width + 10. {
                row.cut_left(8.);
                ui.label(row, &version, style, t.muted);
            } else {
                ui.label(extra.with_h(20.), &version, style, t.muted);
                extra.y += 20.;
            }
            self.account_limits(ui, &mut extra, vm, p);
        }
        r.y = extra.y;
    }

    fn account_actions(
        &mut self,
        ui: &mut Ui,
        row: &mut Rect,
        vm: &Vm,
        p: Provider,
        key: Id,
        state: &Availability,
    ) {
        let w = self.words;
        if matches!(state, Availability::Ready(_) | Availability::NoLogin) {
            let actions = [
                Entry::new(key.with("update"), w.t("ai.update"), true),
                Entry::new(key.with("logout"), w.t("ai.logout"), true),
            ];
            let n = if *state == Availability::NoLogin {
                1
            } else {
                2
            };
            if let Some(choice) = look::menu(
                ui,
                key,
                row.cut_right(28.).center_v(28.),
                (Icon::More, w.t(label::MORE)),
                &actions[..n],
                Some(self.dark(ui)),
                &mut self.menu,
            ) {
                if choice == actions[0].id {
                    self.offer_install(ui, vm, p, true);
                } else {
                    self.account_action(&vm.id, p, AccountAction::Logout);
                }
            }
            row.cut_right(5.);
        }
        let label = match state {
            Availability::Unchecked => ai::AGENT_RETRY,
            Availability::Missing => "ai.install",
            Availability::Old => "ai.update",
            Availability::NoLogin => login_key(p),
            Availability::Ready(_) => return,
        };
        let id = Id::of(("setup", &vm.id, p)).with(label);
        if right(ui, row, id, w.t(label), Kind::Soft, true) {
            self.setup_action(ui, vm, p, state);
        }
    }

    fn account_limits(&self, ui: &mut Ui, r: &mut Rect, vm: &Vm, p: Provider) {
        let Some(d) = self.session.ai.as_ref() else {
            return;
        };
        let Some(usage) = d
            .chats(&vm.id)
            .iter()
            .filter(|h| h.provider == p)
            .find_map(|h| d.shown(&h.chat)?.usage.as_ref())
        else {
            return;
        };
        let style = ui.style().with_size(11.5).line_height(17.);
        let mut gauges = view::gauges(usage, SystemTime::now(), self.words);
        gauges.sort_by_key(|g| g.percent.is_none());
        for g in gauges {
            let ink = tone(ui, self.dark(ui), g.tone);
            let mut line = r.with_h(23.);
            let label = line.cut_left(116.);
            ui.label(label, &g.label, style, ui.theme.muted);
            if let Some(pct) = g.percent {
                let bar = line.cut_left(64.).center_v(4.);
                ui.p.rounded(bar, 2., ui.theme.line);
                ui.p.rounded(
                    bar.with_w(bar.w * (pct as f32 / 100.).clamp(0., 1.)),
                    2.,
                    ink,
                );
                line.cut_left(9.);
            }
            let width = ui.text(&g.value, style).width.ceil() + 12.;
            ui.label(line.cut_left(width), &g.value, style.weight(500), ink);
            r.y += line.h;
            if let Some(reset) = g.reset {
                if ui.text(&reset, style).width <= line.w {
                    ui.label(line, &reset, style, ui.theme.muted);
                } else {
                    r.y += look::paragraph(ui, (r.x, r.y), r.w, &reset, style, ui.theme.muted);
                }
            }
        }
        r.y += 5.;
    }
}
