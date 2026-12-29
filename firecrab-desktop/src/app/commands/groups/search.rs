use super::*;
use crate::commands::search::starts_group;
use crate::commands::search::{Hit, Target};
use crate::look::grid::{Caption, FIRST, HEAD};

fn hit_id(hit: &Hit) -> Id {
    match &hit.target {
        Target::Page("commands") => Id::of("search-all"),
        Target::Command(path) => Id::of(("command", path)),
        target => Id::of(("destination", target)),
    }
}

fn result_row(
    ui: &mut Ui,
    row: Rect,
    hit: &Hit,
    selected: bool,
    marks: (&crate::identity::Icons, &[Vm]),
) -> bool {
    let id = hit_id(hit);
    ui.p.hitbox(row, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, row.pad(4., 4.), 4.);
    if row.intersect(&ui.p.current_clip()).h > 0. {
        if ui.hovered(id) || selected {
            ui.p.rounded(row, 7., ui.theme.hover);
        }
        let mut area = row;
        let icon = match hit.target {
            Target::Command(_) => Icon::Prompt,
            Target::Sandbox(_) => Icon::Box,
            Target::Page("sandbox.new" | "ai.new_chat") => Icon::Plus,
            Target::Page("ai.accounts") => Icon::Account,
            Target::Page("ai.scope") => Icon::Shield,
            Target::Page("ai.all") => Icon::BulletList,
            Target::Page(key) => crate::app::sidebar::destination_icon(key),
        };
        let at = area.cut_left(FIRST).with_w(17.).center_v(17.);
        if let Target::Sandbox(id) = &hit.target
            && let Some(vm) = marks.1.iter().find(|vm| vm.id == *id)
        {
            marks.0.get(&crate::identity::Target::sandbox(vm)).paint(
                ui,
                at,
                ui.theme.page,
                crate::app::lit(vm),
            );
        } else {
            ui.p.icon(icon.id(), at, ui.theme.ink2);
        }
        ui.caption(area, &hit.name, ui.style().weight(500), ui.theme.ink);
        if let Target::Command(path) = &hit.target {
            ui.tooltip(id, row, &format!("firecrab {path}\n{}", hit.about));
        }
    }
    ui.clicked(id)
}

impl Desktop {
    pub(super) fn visit(&mut self, ui: &mut Ui, target: Target) {
        ui.focus(None);
        match target {
            Target::Sandbox(vm) => self.choose(vm),
            Target::Command(path) => {
                if let Some(command) = self
                    .session
                    .commands
                    .catalog()
                    .and_then(|c| c.command(&path))
                {
                    self.open_form(ui, Form::new(command));
                }
            }
            Target::Page("commands") => {
                self.commands.all = true;
                self.commands.list.to_top();
                ui.focus(Some(self.commands.find.id));
            }
            Target::Page("apps") => self.nav.apps(Default::default()),
            Target::Page("containers") => self.nav.containers(Default::default()),
            Target::Page("sandbox.new") => self.open_new(Default::default()),
            Target::Page("ai.new_chat") => {
                if let Some(vm) = self.session.chosen() {
                    self.open_chat(ui, &vm.id.clone(), None);
                } else {
                    self.open_new(Default::default());
                }
            }
            Target::Page(key) if key.starts_with("ai.") => self.nav.manage(key),
            Target::Page(key) => self.open_group(key),
        }
        ui.repaint();
    }
}

impl Page {
    pub(super) fn results(
        &mut self,
        ui: &mut Ui,
        mut area: Rect,
        found: &[Hit],
        words: Words,
        marks: (&crate::identity::Icons, &[Vm]),
        foot: f32,
    ) -> Option<Target> {
        if !self.find.content().trim().is_empty() {
            heading(ui, area.cut_top(STEP), words.of(label::FOUND), None, "");
        }
        let mut chosen = None;
        self.cursor = self.cursor.min(found.len().saturating_sub(1));
        if let Some(i) = found.iter().position(|c| ui.has_focus(hit_id(c))) {
            self.cursor = i;
        }
        if let Some(id) = ui.p.focused()
            && (id == self.find.id || found.iter().any(|cmd| hit_id(cmd) == id))
        {
            if let Some(i) = arrow(ui, id, self.cursor, found.len()) {
                self.cursor = i;
                if id != self.find.id {
                    ui.focus(Some(hit_id(&found[i])));
                }
                let headings = (0..=i).filter(|&j| starts_group(found, j)).count();
                let start = i as f32 * ROW + headings as f32 * HEAD;
                self.search_list.offset = self
                    .search_list
                    .offset
                    .min(start - HEAD)
                    .max(start + ROW - area.h);
            }
            if id == self.find.id && ui.key_for(id, NamedKey::Enter) {
                chosen = found.get(self.cursor).map(|hit| hit.target.clone());
            }
        }
        scroll_view(
            ui,
            Id::of("commands-list"),
            area.inset(0., 0., -14., 0.),
            &mut self.search_list,
            |ui, r| {
                if found.is_empty() {
                    ui.label(
                        r.with_h(ROW),
                        words.of(label::NOT_FOUND),
                        ui.style(),
                        ui.theme.muted,
                    );
                }
                let mut at = r.with_w(area.w);
                for (i, cmd) in found.iter().enumerate() {
                    if starts_group(found, i) {
                        ui.caption(
                            at.cut_top(HEAD),
                            &cmd.kind,
                            ui.style().with_size(12.),
                            ui.theme.muted,
                        );
                    }
                    if result_row(ui, at.cut_top(ROW), cmd, self.cursor == i, marks) {
                        chosen = Some(cmd.target.clone());
                    }
                }
                at.y - r.y + 14. + foot
            },
        );
        chosen
    }
}
