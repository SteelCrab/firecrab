use super::*;
use crate::distro::{Distro, Logo};
use crate::tui::input::Hit;
use crate::tui::pictures::Picture;
use crate::tui::screen::{BOLD, Button, Columns, DIM, NORMAL, REVERSE, Screen, Width, wrap};
use crate::tui::sidebar::middle;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

impl Tui {
    pub(in crate::tui) fn scene_card(
        &mut self,
        s: &mut Screen<'_>,
        key: &str,
        head: usize,
        y: usize,
        room: usize,
    ) -> usize {
        let folder = self.place().abilities.folder;
        if self
            .scene
            .as_ref()
            .is_none_or(|card| card.player.scene.key != key)
            || key == "ai/ctl" && self.scope_folders != folder
        {
            self.scope_folders = folder;
            let scene = if key.starts_with("ai/") {
                crate::scene::Films {
                    accounts: self.session.film_accounts(),
                    folder,
                }
                .scene(key, false)
            } else {
                crate::scene::Scene::ready(key)
            };
            self.scene = scene.map(|mut scene| {
                super::frames::layers(&mut scene.parts);
                let folded = self.hints.store_mut().get().folded(&scene.seen_key());
                let mut card = crate::tui::scene::Card::new(scene, self.remote, self.reduced);
                card.folded = key != "podbag" && folded;
                card
            });
        }
        let Some(card) = &mut self.scene else {
            return y;
        };
        if room == 0 {
            card.pause();
            return y;
        }
        let f = if key == "container"
            && self
                .guest
                .page
                .as_ref()
                .is_some_and(|(what, _)| *what == What::Podbag(Group::Containers))
        {
            7
        } else {
            6
        };
        if card.folded {
            card.pause();
            let x = s.w.saturating_sub(7);
            let end = s.put(x, head, &format!("F{f} ▷"), DIM);
            s.hit(x, head, end, Hit::Key(KeyCode::F(f)));
            return y;
        }
        let (y, room) =
            if key == "podbag" && self.nav.page() == &Page::Containers(Group::Containers) {
                (y, room)
            } else {
                let action = self.words.t(if key == "podbag" {
                    "about.what"
                } else {
                    "scene.card.fold"
                });
                let end = s.fit(2, y, s.w - 4, &format!("F{f} {action}"), DIM);
                s.hit(2, y, end, Hit::Key(KeyCode::F(f)));
                (y + 1, room - 1)
            };
        let area = Rect::new((s.left + 2) as u16, y as u16, (s.w - 4) as u16, room as u16);
        let height = card.draw(
            s.buf,
            area,
            &self.words,
            self.now,
            !self.covered && self.dialog.is_none(),
        );
        if let Some(row) = card.step_row() {
            let n = card.player.scene.steps.len();
            let start = (s.w - 76) / 2;
            super::frames::joins(s.buf, Rect::new((s.left + start) as u16, y as u16, 76, 17));
            for i in 0..n {
                s.hit(
                    start + i * 76 / n,
                    row as usize,
                    start + (i + 1) * 76 / n,
                    Hit::Scene(i),
                );
            }
        }
        if self.covered || self.dialog.is_some() {
            card.pause();
        } else if let Some(key) = card.take_seen() {
            self.hints.store_mut().change(|s| {
                s.seen_films.insert(key);
            });
        }
        y + height as usize
    }

    pub(in crate::tui) fn guest_screen(&mut self, s: &mut Screen<'_>, what: What) {
        let w = self.words;
        let manage = self.nav.page() != &Page::Sandbox;
        let mut y = if self.bar.width > 5 || manage { 2 } else { 3 };
        if let Some((lines, top)) = &mut self.guest.report {
            s.put(2, y, w.t("guest.details_title"), BOLD);
            let width = s.w.saturating_sub(4).max(1);
            let rows: Vec<_> = lines.iter().flat_map(|line| wrap(line, width)).collect();
            let count = s.h.saturating_sub(y + 5);
            *top = (*top).min(rows.len().saturating_sub(count));
            for (i, line) in rows.iter().skip(*top).take(count).enumerate() {
                s.put(2, y + 2 + i, line, NORMAL);
            }
            let keys = [
                Button::new("c", w.of(label::COPY)),
                Button::new("Esc", w.of(label::CLOSE)),
            ];
            s.buttons(2, s.h - 2, s.w - 1, &keys);
            return;
        }
        if matches!(what, What::Podbag(_))
            && let Some((name, foot)) = self.container_kernel_foot()
        {
            s.fit(2, y, s.w - 4, &name, BOLD);
            let bottom =
                s.h.saturating_sub(if self.message.is_some() { 3 } else { 0 });
            self.kernel_prompt(s, y + 1, bottom, &foot);
            return;
        }
        let add = match what {
            What::Podbag(Group::Images) => "sandbox.download",
            What::Podbag(Group::Projects) => "guest.up",
            What::Podbag(Group::Volumes) => "containers.volume_add",
            What::Podbag(Group::Networks | Group::Engine) => "containers.check",
            What::Podbag(_) => "containers.add",
            What::Apps(Shelf::Add) => "apps.find",
            What::Apps(_) => "apps.add",
        };
        let top = y - 1;
        if manage {
            let (title, scene) = match what {
                What::Podbag(_) => ("sidebar.containers", "container"),
                What::Apps(_) => ("sidebar.apps", "app"),
            };
            let line = if self.bar.width > 5 { 0 } else { top + 1 };
            let start = if matches!(what, What::Podbag(_)) && s.picture(2, line, Picture::Podbag) {
                5
            } else {
                2
            };
            let x = s.put(start, line, w.t(title), BOLD) + 2;
            let filter = self
                .nav
                .filter()
                .and_then(|id| self.session.vm(id))
                .map_or_else(|| w.t("containers.all").to_owned(), |vm| vm.short_name());
            let end = s.fit(
                x,
                line,
                s.w.saturating_sub(x + 8),
                &format!("f ‹ {filter} ›"),
                DIM,
            );
            s.hit(x, line, end, Hit::Key(Char('f')));
            if self.bar.width <= 5 {
                y += 1;
            }
            let names: &[Text] = match what {
                What::Podbag(_) => &[
                    "sidebar.containers",
                    "group.image.name",
                    "group.volume.name",
                    "group.network.name",
                    "containers.projects",
                    "containers.engine",
                ],
                What::Apps(_) => &[
                    "apps.installed",
                    "state.running",
                    "apps.updates",
                    "apps.add",
                ],
            };
            let mut x = 2;
            let gap = if s.w >= 72 { 2 } else { 1 };
            let all_fit = names
                .iter()
                .map(|key| w.t(key).width() + 2 + gap)
                .sum::<usize>()
                <= s.w + gap - 2;
            let room = if all_fit {
                s.w
            } else {
                (s.w - 3) / names.len()
            };
            for (i, name) in names.iter().enumerate() {
                let on = match what {
                    What::Podbag(tab) => tab == TABS[i],
                    What::Apps(sh) => sh == SHELVES[i],
                };
                let name = w.t(name);
                let index = (i + 1).to_string();
                let text = if s.w < 64 && !on {
                    index
                } else if s.w < 64 {
                    format!("{index} {name}")
                } else {
                    format!("{index} {}", middle(name, room.saturating_sub(2 + gap)))
                };
                let end = s.put(
                    x,
                    y,
                    &text,
                    if on {
                        BOLD.add_modifier(Modifier::UNDERLINED)
                    } else {
                        DIM
                    },
                );
                s.hit(x, y, end, Hit::Key(Char((b'1' + i as u8) as char)));
                x = end + gap;
            }
            y += 1;
            if self.guest.about.is_none() {
                y = self.scene_card(s, scene, line, y, s.h.saturating_sub(y + 9));
            }
        } else if let Some(vm) = self.session.chosen() {
            let start = if matches!(what, What::Podbag(_)) && s.picture(2, y - 1, Picture::Podbag) {
                s.put(2, y - 1, "   ", NORMAL)
            } else {
                2
            };
            let mut x = s.fit(
                start,
                y - 1,
                s.w.saturating_sub(20 + start),
                &crate::cells::shorten(&vm.name, s.w.saturating_sub(22)),
                BOLD,
            ) + 2;
            x = self.power_switch(s, vm, x, y - 1);
            let status = self
                .session
                .wait_text(vm)
                .unwrap_or_else(|| self.session.state_text(vm).into());
            x = s.fit(x + 1, y - 1, s.w.saturating_sub(x + 2), &status, DIM) + 2;
            for button in self.actions(vm) {
                let b = match button.code() {
                    Enter => Button::new("t", w.of(label::IN_A_TERMINAL)),
                    _ => continue,
                };
                if x + b.width() < s.w {
                    x = s.button(x, y - 1, &b) + 2;
                }
            }
        }
        if !manage && what == What::Podbag(Group::Containers) && y + 6 < s.h {
            if self.guest.about.is_some() {
                y = self.podbag_guide(s, y, s.h - 2);
            } else {
                let link = format!("F6 ▷ {}", w.t("about.what"));
                let end = s.fit(2, y, s.w.saturating_sub(4), &link, DIM);
                s.hit(2, y, end, Hit::Key(F(6)));
                y += 1;
            }
        }
        if let Some(secret) = &self.guest.secret
            && self.secret_visible()
            && self.dialog.is_none()
        {
            s.fit(
                2,
                y,
                s.w - 4,
                &w.fill("containers.one_time", &[("name", &secret.name)]),
                BOLD,
            );
            y += 1;
            s.fit(2, y, s.w - 4, secret.value.expose(), REVERSE);
            s.buttons(
                2,
                y + 1,
                s.w,
                &[
                    Button::new("C", w.of(label::COPY)),
                    Button::new("x", w.of(label::CLOSE)),
                ],
            );
            y += 2;
        }
        let at = self.guest.at;
        let row = self.guest.rows.get(at);
        let detail = self
            .guest
            .detail
            .filter(|_| row.is_some_and(|r| r.actions.iter().any(|(_, a)| *a == Do::Logs)));
        let bottom = s.h - 2;
        let available = bottom.saturating_sub(y);
        let lines = if detail.is_some() {
            available
                .saturating_sub(self.guest.rows.len().min(available.saturating_sub(3)))
                .min(6)
                .min(available.saturating_sub(2))
        } else {
            0
        };
        let room = bottom.saturating_sub(y + lines);
        let notices = self
            .guest
            .rows
            .iter()
            .map(|row| {
                if row.name != "@engine"
                    || !row
                        .actions
                        .iter()
                        .any(|(_, a)| matches!(a, Do::NewSandbox | Do::UpdateKernel))
                {
                    return Vec::new();
                }
                wrap(&row.title, s.w.saturating_sub(6).max(1))
            })
            .collect::<Vec<_>>();
        let mut offset = self
            .guest
            .offset
            .min(at)
            .min(self.guest.rows.len().saturating_sub(room))
            .max((at + 1).saturating_sub(room));
        let mut needed = notices
            .iter()
            .take(at + 1)
            .skip(offset)
            .map(|notice| notice.len() + 1)
            .sum::<usize>();
        while needed > room && offset < at {
            needed -= notices[offset].len() + 1;
            offset += 1;
        }
        self.guest.offset = offset;
        if self.guest.rows.is_empty() {
            s.put(2, y, w.t("containers.none"), DIM);
        }
        let action_width = self
            .guest
            .rows
            .iter()
            .filter(|r| s.w >= 56 || r.name == "@off")
            .filter_map(Row::primary)
            .map(|(key, _)| w.t(key).width())
            .filter(|n| *n < s.w / 3)
            .max()
            .unwrap_or_default();
        let mut columns = Columns::new(s.w, action_width);
        let longest = self
            .guest
            .rows
            .iter()
            .filter(|r| !r.name.starts_with('@') || (r.name == "@engine" && !r.detail.is_empty()))
            .map(|r| r.title.width())
            .max()
            .unwrap_or(0);
        columns.detail = columns.detail.min(columns.name + longest.max(10) + 2);
        let about = self.guest.about.as_ref().and_then(|vm| {
            self.guest
                .rows
                .iter()
                .position(|r| r.name == "@vm" && r.vm == *vm)
        });
        let mut line = y;
        for (i, notice) in notices
            .iter()
            .enumerate()
            .skip(about.unwrap_or(offset))
            .take(room)
        {
            let row = &self.guest.rows[i];
            if line >= y + room {
                break;
            }
            let on = i == at
                && !row.actions.is_empty()
                && self.bar.focus.is_none()
                && self.dialog.is_none();
            if notice.is_empty() {
                self.draw_guest_row(s, row, i, line, on, columns);
                line += 1;
                if about == Some(i) {
                    line = self.podbag_guide(s, line, y + room);
                }
                continue;
            }
            for sentence in notice {
                if line >= y + room {
                    break;
                }
                s.put(3, line, sentence, if on { REVERSE } else { NORMAL });
                s.hit(2, line, s.w, Hit::Guest(i, Enter));
                line += 1;
            }
            if line < y + room {
                let label = w.t(label::NEW);
                let right = s.row(
                    line,
                    on,
                    DIM,
                    Some(Hit::Guest(i, Null)),
                    Some((label, Hit::Guest(i, Enter))),
                    None,
                );
                s.fit(3, line, right.saturating_sub(4), &row.detail, DIM);
                line += 1;
            }
        }
        let row = self.guest.rows.get(at);
        if let (Some(detail), Some(row)) = (detail, row)
            && lines >= 2
        {
            self.draw_details(s, row, detail, bottom - lines, lines);
        }
        let mut x = 2;
        let mut keys = vec![
            Button::new("Space", w.t("containers.more")),
            Button::new(
                "r",
                if what == What::Podbag(Group::Volumes) {
                    w.t("containers.measure")
                } else {
                    w.of(label::TRY_AGAIN)
                },
            ),
        ];
        if self
            .session
            .snapshot()
            .is_some_and(|s| s.vms.iter().any(|v| self.can_add_to(v)))
        {
            keys.insert(0, Button::new("a", w.t(add)));
        }
        if row.is_some_and(Row::details_key) {
            keys.insert(0, Button::new("o", w.t("word.details")));
        }
        if let Some((key, _)) = row.filter(|r| !r.busy).and_then(Row::primary) {
            keys.insert(0, Button::enter(w.t(key)));
        }
        s.line(bottom);
        for btn in keys {
            if x + btn.width() < s.w {
                x = s.button(x, bottom + 1, &btn) + 2;
            }
        }
    }

    fn podbag_guide(&mut self, s: &mut Screen<'_>, y: usize, end: usize) -> usize {
        let w = self.words;
        let mut y = self.scene_card(s, "podbag", y, y, end.saturating_sub(y + 2));
        if y + 5 <= end {
            for (title, key) in [
                (w.t("scene.all.sandbox"), "about.sandbox"),
                ("Podbag", "about.podbag"),
                (w.t("scene.ctl.container"), "about.container"),
            ] {
                let text = format!("{title} · {}", w.t(key));
                s.fit(2, y, s.w.saturating_sub(4), &text, DIM);
                y += 1;
            }
        }
        y
    }

    fn draw_guest_row(
        &self,
        s: &mut Screen<'_>,
        r: &Row,
        i: usize,
        y: usize,
        on: bool,
        columns: Columns,
    ) {
        let ink = if on {
            REVERSE
        } else if r.heading {
            BOLD
        } else if r.busy {
            DIM
        } else {
            NORMAL
        };
        let sub = if on {
            REVERSE
        } else if r.detail.starts_with('!') {
            s.colors.attention()
        } else {
            DIM
        };
        let off = r.name == "@off";
        let enabled = !r.actions.is_empty() && !r.busy && r.name != "@stopped";
        let group = r.name == "@vm" && !enabled;
        let columns = if group { Columns::new(s.w, 0) } else { columns };
        let primary = r
            .primary()
            .map(|(key, _)| self.words.t(key))
            .filter(|label| enabled && (off || s.w >= 56) && label.width() < s.w / 3);
        let right = s.list_row(
            y,
            on,
            ink,
            enabled.then_some(Hit::Guest(i, Null)),
            columns,
            (
                primary.map(|label| (label, Hit::Guest(i, Enter))),
                (enabled && !off).then_some(Hit::Guest(i, Char(' '))),
            ),
        );
        if r.name == "@stopped" {
            s.fit(2, y, s.w - 4, &r.title, ink);
            s.hit(0, y, s.w, Hit::Guest(i, Enter));
            return;
        }
        let mut x = 3;
        if r.name == "@engine"
            && matches!(self.guest_page(), Some(What::Podbag(_)))
            && s.picture(x, y, Picture::Podbag)
        {
            x += 3;
        }
        let mark = if s.pictures.is_none() {
            None
        } else if let Some(image) = &r.app_icon {
            Some(crate::identity::program::installed(image))
        } else {
            self.row_icon(r)
                .map(|target| self.hints.icons().get(&target))
                .or_else(|| r.mark.clone())
        };
        if let Some(mark) = mark
            && s.picture(x, y, Picture::Chosen(mark, r.on || r.mark.is_some(), false))
        {
            x += 3;
        } else if !r.image.is_empty() || r.name == "@vm" || off {
            let image = if r.name == "@vm" || off {
                self.session.vm(&r.vm).map_or("", |v| v.template.as_str())
            } else {
                &r.image
            };
            let logo = Distro::of(image).logo;
            let picture = if r.name == "@vm" || off {
                self.session
                    .vm(&r.vm)
                    .map(|vm| Picture::sandbox(self.hints.icons(), vm, !off, false))
            } else {
                (logo != Logo::Linux).then_some(Picture::Tab(logo, !off))
            };
            if picture.is_some_and(|p| s.picture(x, y, p)) {
                x += 3;
            } else if off {
                s.put(x, y, "○", DIM);
                x += 2;
            } else if !r.image.is_empty() {
                let letter = r
                    .image
                    .rsplit('/')
                    .next()
                    .and_then(|name| name.chars().next())
                    .unwrap_or('·')
                    .to_ascii_uppercase();
                s.put(
                    x,
                    y,
                    &letter.to_string(),
                    s.colors
                        .image(crate::images::known(image).map_or("", |k| k.logo))
                        .patch(ink),
                );
                x += 2;
            }
        }
        x = x.max(columns.name);
        if group && self.nav.page() == &Page::Containers(Group::Containers) {
            let name = s.fit(x, y, right.saturating_sub(x + 3), &r.title, ink);
            let mut link = name + 1;
            let engine = self.session.inside.engine(&r.vm).known().map(|e| {
                self.words
                    .fill("containers.service", &[("version", &e.version)])
            });
            let title = engine.as_deref().unwrap_or("Podbag");
            if link + title.width() + 5 <= right {
                link = s.put(link + 1, y, title, DIM) + 2;
            }
            let prompt = format!("F6 ▷ {}", self.words.t("about.what"));
            let room = right.saturating_sub(link);
            let text = if room < 5 { "F6" } else { &prompt };
            let end = s.fit(link, y, room, text, DIM);
            s.hit(link, y, end, Hit::Guest(i, F(6)));
            s.fit(end + 2, y, right.saturating_sub(end + 2), &r.detail, DIM);
            return;
        }
        let max = if r.detail.is_empty() || group {
            right.saturating_sub(x)
        } else {
            columns.detail.saturating_sub(x + 1)
        };
        let name = if r.name == "@vm" || off {
            crate::cells::shorten(&r.title, max)
        } else {
            middle(&r.title, max)
        };
        let end = s.put(x, y, &name, ink);
        let next = if group {
            columns.detail.max(end + 1)
        } else {
            columns.detail
        };
        let room = right.saturating_sub(next);
        let touching = self.touching(&r.vm, &r.name);
        let sub = if touching.is_some() {
            s.put(0, y, "▌", s.colors.agent());
            s.colors.agent()
        } else {
            sub
        };
        let mut detail = touching.as_deref().unwrap_or(r.detail.as_str());
        let program = matches!(self.guest_page(), Some(What::Apps(_))) && !r.name.starts_with('@');
        if s.w < 56 && !off && !program {
            while detail.width() > room {
                let Some((rest, _)) = detail.rsplit_once("  ") else {
                    detail = "";
                    break;
                };
                detail = rest.trim_end();
            }
        }
        if program && r.actions.iter().any(|(_, a)| *a == Do::App) && room > 8 {
            s.fit(next, y, room - 3, detail, sub);
            if r.on && !r.busy {
                s.put(right - 2, y, "●", s.colors.distro(Logo::Rocky).patch(ink));
            }
        } else {
            s.fit(next, y, room, detail, sub);
        }
    }

    fn draw_details(&self, s: &mut Screen<'_>, row: &Row, detail: Do, top: usize, lines: usize) {
        let mut x = 2;
        for (key, name, action) in [
            ('z', "containers.log", Do::Logs),
            ('o', "word.details", Do::Info),
            ('p', "containers.processes", Do::Processes),
        ] {
            if !row.actions.iter().any(|(_, a)| *a == action) {
                continue;
            }
            let end = s.put(
                x,
                top,
                &format!("{key} {}", self.words.t(name)),
                if action == detail { BOLD } else { DIM },
            );
            s.hit(x, top, end, Hit::Key(Char(key)));
            x = end + 2;
        }
        let inside = &self.session.inside;
        let mut data = match detail {
            Do::Info => {
                let mut lines = vec![format!("{}   {}", row.title, row.detail)];
                if let Some(data) = inside
                    .containers(&row.vm)
                    .known()
                    .and_then(|cs| cs.iter().find(|c| c.name == row.name || c.id == row.name))
                {
                    if let Some(ports) = &data.ports
                        && !ports.is_empty()
                    {
                        let text = ports
                            .iter()
                            .map(|p| format!("{} → {} / {}", p.outside, p.inside, p.protocol))
                            .collect::<Vec<_>>()
                            .join(", ");
                        lines.push(format!("{}  {text}", self.words.t("containers.ports")));
                    }
                    if !data.networks.is_empty() {
                        lines.push(format!(
                            "{}  {}",
                            self.words.t("group.network.name"),
                            data.networks.join(", ")
                        ));
                    }
                    for mount in &data.volumes {
                        lines.push(format!("{}  {}", mount.name, mount.path));
                    }
                    if let Some(project) = &data.project {
                        lines.push(format!(
                            "{}  {project}",
                            self.words.t("containers.projects")
                        ));
                    }
                }
                lines
            }
            Do::Processes => inside.process_lines(&row.vm, &row.name),
            _ => inside
                .log()
                .chain(inside.log_error())
                .map(str::to_owned)
                .collect(),
        };
        if data.is_empty() {
            data.push(self.words.t("containers.empty_logs").into());
        }
        let skip = if detail == Do::Logs {
            data.len().saturating_sub(lines - 1)
        } else {
            0
        };
        for (i, line) in data.iter().skip(skip).take(lines - 1).enumerate() {
            s.fit(3, top + 1 + i, s.w - 5, line, NORMAL);
        }
    }
}
