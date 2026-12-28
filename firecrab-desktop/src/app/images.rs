use super::inside::{input, size};
use super::*;
use crate::guest::podbag::{Act, What};
use crate::images::{self, Suggestion};
use crate::look::grid::{self, Caption};

#[derive(Default)]
pub(super) struct Picker {
    cursor: usize,
    top: usize,
    open: bool,
    inline: Option<usize>,
}

pub(super) fn mark(ui: &mut Ui, at: Rect, key: &str, dark: bool) {
    ui.p.icon(crate::icons::image(key), at, rgb(images::color(key, dark)));
}

pub(super) fn logo(ui: &mut Ui, at: Rect, image: &str, dark: bool) {
    if let Some(image) = images::known(image) {
        mark(ui, at, image.logo, dark);
    } else {
        ui.p.icon(Icon::Box.id(), at, ui.theme.muted);
    }
}

impl Picker {
    pub(super) fn dismiss(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }
    pub(super) fn changed(&mut self, text: &str) {
        self.cursor = 0;
        self.top = 0;
        self.open = !text.trim().is_empty();
    }

    pub(super) fn highlighted(&self) -> Option<usize> {
        self.open.then_some(self.cursor)
    }

    pub(super) fn reserve(&mut self, count: usize, room: f32) -> f32 {
        let visible = count.min((room / 42.).floor().clamp(1., 5.) as usize);
        self.inline = Some(visible);
        if self.open && visible > 0 {
            visible as f32 * 42. + 10.
        } else {
            0.
        }
    }

    pub(super) fn rows(
        &mut self,
        ui: &mut Ui,
        field: &TextInput,
        at: Rect,
        rows: &[Suggestion],
        w: Words,
        modal: bool,
    ) -> Option<usize> {
        let id = field.id;
        let len = rows.len().min(8);
        if !self.open
            || len == 0
            || (self.inline.is_none() && !ui.has_focus(id))
            || ui.p.current_clip().intersect(&at).h < 10.
        {
            return None;
        }
        if ui.key_for(id, NamedKey::Escape) {
            self.open = false;
            ui.repaint();
            return None;
        }
        self.cursor = self.cursor.min(len - 1);
        if ui.key_for(id, NamedKey::ArrowDown) {
            self.cursor = (self.cursor + 1) % len;
        }
        if ui.key_for(id, NamedKey::ArrowUp) {
            self.cursor = (self.cursor + len - 1) % len;
        }
        let mut picked = ui.key_for(id, NamedKey::Enter).then_some(self.cursor);
        let below = ui.bounds().bottom() - at.bottom() - 20.;
        let above = at.y - 20.;
        let visible = self
            .inline
            .unwrap_or_else(|| len.min((above.max(below) / 42.).floor().max(1.) as usize));
        let height = visible as f32 * 42. + 10.;
        let y = if self.inline.is_some() || below >= height - 10. || below >= above {
            at.bottom() + 4.
        } else {
            at.y - height - 4.
        };
        let paper = Rect::new(at.x, y, at.w, height);
        let scroll = id.with("suggestions");
        let dy = ui.take_scroll(scroll, 42.);
        self.top = self
            .top
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(visible));
        if dy != 0. {
            self.top = self
                .top
                .saturating_add_signed((-dy / 42.).round() as isize)
                .min(len - visible);
            self.cursor = self.cursor.clamp(self.top, self.top + visible - 1);
        }
        let dark =
            ui.theme.page == look::window(true).page || ui.theme.page == look::raised(true).page;
        let t = look::raised(dark);
        ui.on_layer(
            if modal {
                layer::MODAL_POPUP
            } else {
                layer::POPUP
            },
            |ui| {
                if self.inline.is_none() {
                    ui.p.shadow(paper, 9., 14., t.shadow);
                }
                ui.p.bordered(paper, 9., t.surface, 1., t.line);
                ui.p.scroll_region(paper, scroll);
                let mut body = paper.pad(5., 5.);
                for (i, entry) in rows.iter().enumerate().skip(self.top).take(visible) {
                    let row = body.cut_top(42.);
                    let key = id.with(&entry.value);
                    ui.p.hitbox(row, key, CursorIcon::Pointer);
                    ui.focus_alias(key, id);
                    if ui.hovered(key) || i == self.cursor {
                        ui.p.rounded(row, 6., t.hover);
                    }
                    let mut line = row.pad(10., 0.);
                    mark(ui, line.cut_left(22.).center_v(22.), entry.logo, dark);
                    line.cut_left(11.);
                    let small = ui.style().with_size(12.);
                    let end = w.t(if entry.installed {
                        "cimages.have"
                    } else {
                        "sandbox.download"
                    });
                    let width = ui.text(end, small).width.ceil() + 1.;
                    ui.label(line.cut_right(width), end, small, t.muted);
                    line.cut_right(8.);
                    let mut name = line.center_v(36.);
                    let mut top = name.cut_top(19.);
                    let mut start = 0;
                    for range in entry
                        .ranges
                        .iter()
                        .chain(std::iter::once(&(entry.name.len()..entry.name.len())))
                    {
                        for (piece, weight) in [
                            (&entry.name[start..range.start], 400),
                            (&entry.name[range.clone()], 600),
                        ] {
                            if piece.is_empty() {
                                continue;
                            }
                            let style = ui.style().weight(weight);
                            let width = ui.text(piece, style).width.ceil() + 0.5;
                            ui.label(top.cut_left(width), piece, style, t.ink);
                        }
                        start = range.end;
                    }
                    ui.label(
                        name,
                        w.lang.get(&entry.about).unwrap_or(&entry.about),
                        small,
                        t.muted,
                    );
                    if ui.clicked(key) {
                        picked = Some(i);
                    }
                }
            },
        );
        if picked.is_some() {
            self.open = false;
            ui.repaint();
        }
        picked
    }
}

impl Desktop {
    pub(super) fn images(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm) {
        let w = self.words;
        let t = ui.theme;
        let dark = self.dark(ui);
        let id = Id::of(("pull", &vm.id));
        let field = self
            .guest
            .fields
            .entry(id)
            .or_insert_with(|| input(id, w.t("cimages.search")));
        field.set_placeholder(w.t("containers.find"));
        let picker = self.guest.picker.entry(vm.id.clone()).or_default();
        let mut line = r.with_h(32.);
        let mut tools = Tools {
            right: r.right(),
            middle: r.y + 16.,
        };
        let pull = tools.button(
            ui,
            id.with("download"),
            w.t("sandbox.download"),
            Kind::Strong,
            !field.content().trim().is_empty(),
        );
        line.w = tools.right - line.x;
        let border = std::mem::replace(&mut ui.theme.line, look::raised(dark).line);
        if text_field(ui, field, line, Some(Icon::Search.id()), true) {
            picker.changed(field.content());
        }
        ui.theme.line = border;
        ui.tooltip(id, line, w.t("cimages.search"));
        let Some(data) = self
            .session
            .inside
            .snapshot(&vm.id, crate::nav::Tab::Images)
            .known()
        else {
            return;
        };
        let rows = if picker.open {
            let installed = data
                .images
                .iter()
                .map(|i| i.name.clone())
                .collect::<Vec<_>>();
            images::suggest(
                field.content(),
                images::Place::Container,
                &installed,
                &[w.lang.tag()],
            )
        } else {
            vec![]
        };
        let selected = picker.rows(ui, field, line, &rows, w, false);
        if let Some(i) = selected {
            field.set_content(&rows[i].value);
        }
        if (pull || selected.is_some() || ui.key_for(id, NamedKey::Enter))
            && !field.content().trim().is_empty()
        {
            let image = field.content().trim().to_owned();
            self.session.inside.act(&vm.id, Act::Pull(image));
            field.set_content("");
            picker.changed("");
            ui.repaint();
        }
        r.y += 44.;
        let mut tools = Tools {
            right: r.right(),
            middle: r.y + 15.,
        };
        let Some(data) = self
            .session
            .inside
            .snapshot(&vm.id, crate::nav::Tab::Images)
            .known()
        else {
            return;
        };
        let spare = data.images.iter().any(|i| i.used_by.is_empty());
        if tools.button(
            ui,
            id.with("clean"),
            w.t("cimages.clean"),
            Kind::Soft,
            spare,
        ) {
            self.session.inside.plan(&vm.id, Act::Clean(What::Images));
            ui.repaint();
            return;
        }
        let used = data
            .images
            .iter()
            .fold(0u64, |n, i| n.saturating_add(i.bytes));
        let mut info = w.fill("cimages.used", &[("size", &size(w, used))]);
        if let Some(free) = data.engine.disk_free {
            info.push_str("   ·   ");
            info.push_str(&w.fill("cimages.free", &[("size", &size(w, free))]));
        }
        ui.label(
            r.with_w(tools.right - r.x).with_h(30.),
            &info,
            ui.style().with_size(12.),
            t.muted,
        );
        r.y += 40.;
        if data.images.is_empty() {
            ui.label(r.with_h(40.), w.t("cimages.empty"), ui.style(), t.muted);
            r.y += 46.;
        }
        let count = data.images.len();
        for i in 0..count {
            let row = r.with_h(grid::PICTURE_ROW);
            r.y += grid::PICTURE_ROW;
            let Some(image) = self
                .session
                .inside
                .images(&vm.id)
                .known()
                .and_then(|rows| rows.get(i))
            else {
                break;
            };
            if !inside::visible(ui, row) {
                if self.session.inside.error(&vm.id, &image.name).is_some() {
                    let name = image.name.clone();
                    self.open_row_error(ui, r, &vm.id, &name);
                }
                continue;
            }
            let row_name = image.name.clone();
            ui.p.fill(row.with_h(1.), t.line);
            let key = Id::of(("image", &vm.id, &image.id, &image.name));
            let cells = inside::columns(ui, row, w);
            let menu = cells.end;
            logo(ui, cells.icon, &image.name, dark);
            let named = !image.name.is_empty() && !image.name.contains("<none>");
            let name = if named {
                &image.name
            } else {
                w.t("containers.untagged")
            };
            let used = !image.used_by.is_empty();
            let who = if used {
                w.fill("cimages.used_by", &[("names", &image.used_by.join(", "))])
            } else {
                w.t("cimages.unused").to_owned()
            };
            let sz = size(w, image.bytes);
            let style = ui.style().weight(600);
            let display = cut(ui, name, cells.name.w - 6., style);
            ui.caption(cells.name, &display, style, t.ink);
            let detail = ui.style().with_size(12.);
            if cells.detail.w > 0. {
                let line = cut(ui, &who, cells.detail.w - 6., detail);
                ui.caption(cells.detail, &line, detail, t.muted);
            }
            let title = key.with("name");
            ui.p.hitbox(cells.title(), title, CursorIcon::Default);
            ui.tooltip(title, cells.title(), &format!("{name} · {who} · {sz}"));
            if self.session.inside.error(&vm.id, &row_name).is_none() {
                ui.caption(cells.state, &sz, ui.style().with_size(12.5), t.muted);
            }
            let entries = [
                Entry::new(key.with("add"), w.t("containers.add"), named),
                Entry::new(key.with("again"), w.t("cimages.again"), named),
                Entry::new(
                    key.with("delete"),
                    if used { &who } else { w.of(label::DELETE) },
                    !used,
                ),
            ];
            if let Some(picked) = look::menu(
                ui,
                key,
                menu,
                (Icon::More, w.of(label::MORE)),
                &entries,
                Some(dark),
                &mut self.menu,
            ) {
                if picked == key.with("add") {
                    self.open_add(ui, Some(&vm.id), &row_name);
                } else if picked == key.with("again") {
                    self.session
                        .inside
                        .act(&vm.id, Act::Pull(image.name.clone()));
                } else if !used {
                    self.session.inside.plan(
                        &vm.id,
                        Act::RemoveImage(if named {
                            image.name.clone()
                        } else {
                            image.id.clone()
                        }),
                    );
                }
            }
            self.row_failure(ui, cells.state, &vm.id, &row_name, key.with("problem"));
            self.open_row_error(ui, r, &vm.id, &row_name);
        }
    }
}
