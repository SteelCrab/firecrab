//! Both chat menus leave the draft and its scroll position in place.

use super::*;
use ai::{Model, Preset};

const W: f32 = 272.;

pub(super) struct Context<'a> {
    pub vm: &'a Vm,
    pub running_model: Option<&'a str>,
    pub models: &'a [Model],
    pub preset: Option<Preset>,
    pub running: bool,
    pub chat: Option<&'a ChatId>,
}

impl Context<'_> {
    fn mark_name<'a>(&'a self, id: Option<&'a str>) -> &'a str {
        let id = self.running_model.or(id);
        Model::selected(self.models, id).map_or(id.unwrap_or_default(), |m| &m.name)
    }
}

#[derive(Default)]
pub(super) struct Picker {
    cursor: usize,
    initial: bool,
    search: Option<TextInput>,
    expanded: std::collections::HashSet<Provider>,
    reveal: bool,
    scroll: ScrollState,
}

#[derive(Clone, Copy)]
struct Popup {
    id: Id,
    at: Rect,
    dark: bool,
    clicked: bool,
}

fn chip(
    ui: &mut Ui,
    row: &mut Rect,
    id: Id,
    text: &str,
    tip: &str,
    agent: Option<(Provider, &str)>,
    dark: bool,
) -> Popup {
    let style = ui.style().with_size(12.).weight(500);
    let width = ui.text(text, style).width.ceil() + 23.;
    let at = row.cut_left(if agent.is_none() {
        width.min(row.w * 0.48)
    } else {
        width
    });
    if ui.popup_open(id) || ui.hovered(id) {
        ui.p.rounded(at.pad(-4., 0.), 6., ui.theme.gray_soft);
    }
    let mut inner = at;
    let icon = inner.cut_left(16.).center_v(16.);
    if let Some((p, model)) = agent {
        model_mark(ui, icon, p, model, dark, ui.theme.ink2);
    } else {
        ui.p.icon(Icon::Shield.id(), icon, ui.theme.ink2);
    }
    inner.cut_left(6.);
    ui.caption(inner, text, style, ui.theme.ink2);
    let clicked = sidebar::hit(ui, id, at, if ui.popup_open(id) { "" } else { tip });
    Popup {
        id,
        at,
        dark,
        clicked,
    }
}

impl Popup {
    fn close(self, ui: &mut Ui) {
        ui.open_popup(None);
        ui.focus(Some(self.id));
    }

    fn show(
        self,
        ui: &mut Ui,
        scroll: &mut ScrollState,
        height: f32,
        reveal: Option<(f32, f32)>,
        paint: impl FnOnce(&mut Ui, Rect),
    ) {
        let id = self.id;
        if ui.p.current_clip().intersect(&self.at).h < self.at.h / 2. {
            ui.open_popup(None);
            return;
        }
        let bounds = ui.bounds().pad(8., 8.);
        let x = self.at.x.clamp(bounds.x, bounds.right() - W);
        let above = self.at.y - bounds.y - 5.;
        let below = bounds.bottom() - self.at.bottom() - 5.;
        let desired = height + 12.;
        let (y, h) = if above >= desired.min(150.) || above >= below {
            let h = desired.min(above);
            (self.at.y - 5. - h, h)
        } else {
            (self.at.bottom() + 5., desired.min(below))
        };
        let paper = Rect::new(x, y, W, h);
        let t = look::raised(self.dark);
        let layer = if ui.p.current_layer() == layer::POPUP {
            layer::MODAL_POPUP
        } else {
            layer::POPUP
        };
        ui.on_layer(layer, |ui| {
            let outside = id.with("dismiss");
            ui.p.hitbox(ui.bounds(), outside, CursorIcon::Default);
            ui.popup_hitbox(outside);
            if ui.clicked(outside) {
                self.close(ui);
                return;
            }
            ui.p.shadow(paper, 11., 18., t.shadow);
            ui.p.bordered(paper, 11., t.surface, 1., t.line);
            ui.p.hitbox(paper, id.with("menu"), CursorIcon::Default);
            ui.popup_hitbox(id.with("menu"));
            scroll_view(ui, id.with("scroll"), paper.pad(6., 6.), scroll, |ui, r| {
                paint(ui, r.with_h(height));
                height
            });
            if let Some((top, bottom)) = reveal {
                let offset = scroll.offset.max(bottom - h + 12.).min(top);
                if (offset - scroll.offset).abs() > 0.5 {
                    scroll.offset = offset;
                    ui.repaint();
                }
            }
        });
    }
}

fn row(ui: &mut Ui, at: Rect, id: Id, selected: bool, lit: bool, enabled: bool) -> bool {
    if enabled && (ui.hovered(id) || lit) {
        ui.p.rounded(at, 7., ui.theme.hover);
    }
    if selected {
        ui.p.icon(
            Icon::Check.id(),
            at.inset(at.w - 22., 0., 7., 0.).center_v(15.),
            ui.theme.ink2,
        );
    }
    if enabled {
        ui.p.hitbox(at, id, CursorIcon::Pointer);
        ui.popup_hitbox(id);
        return ui.clicked(id);
    }
    false
}

fn menu_icon(line: &mut Rect) -> Rect {
    line.cut_left(grid::FIRST).center(14., 14.)
}

fn divider(ui: &mut Ui, r: &mut Rect) {
    ui.p.fill(r.cut_top(9.).pad(3., 4.), ui.theme.line);
}

impl Picker {
    pub(super) fn paint(
        &mut self,
        ui: &mut Ui,
        app: &mut Desktop,
        mut area: Rect,
        draft: &mut Draft,
        ctx: Context,
    ) {
        let w = app.words;
        let dark = app.dark(ui);
        let (preset, summary) = view::preset(ctx.preset, w);
        let scope = chip(
            ui,
            &mut area,
            Id::of(("chat-scope", &ctx.vm.id)),
            preset,
            &format!("{summary} {}", w.t("ai.scope_now")),
            None,
            dark,
        );
        area.cut_left(12.);
        let name = view::active_model(ctx.models, draft.model.as_deref(), ctx.running_model, w);
        let provider = draft.provider.title(w);
        let tip = [Some(provider), Some(name.as_str()), draft.effort.as_deref()]
            .into_iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let agent = chip(
            ui,
            &mut area,
            Id::of("chat-model"),
            if name.is_empty() { provider } else { &name },
            &tip,
            Some((draft.provider, ctx.mark_name(draft.model.as_deref()))),
            dark,
        );
        for popup in [scope, agent] {
            if popup.clicked {
                *self = Self::default();
                self.cursor = if popup.id == scope.id {
                    choices::PRESETS
                        .iter()
                        .position(|p| Some(*p) == ctx.preset)
                        .unwrap_or(4)
                } else {
                    self.initial = true;
                    0
                };
                ui.focus(Some(popup.id));
                ui.open_popup((!ui.popup_open(popup.id)).then_some(popup.id));
                return;
            }
        }
        if ui.popup_open(scope.id) {
            self.rights(ui, app, scope, &ctx);
        } else if ui.popup_open(agent.id) {
            self.models(ui, app, agent, draft, &ctx);
        }
    }

    fn keys(&mut self, ui: &mut Ui, id: Id, count: usize) -> Option<usize> {
        self.cursor = self.cursor.min(count.saturating_sub(1));
        if ui.key_for(id, NamedKey::ArrowDown) || ui.key_for(id, NamedKey::ArrowRight) {
            self.cursor = (self.cursor + 1) % count;
        } else if ui.key_for(id, NamedKey::ArrowUp) || ui.key_for(id, NamedKey::ArrowLeft) {
            self.cursor = (self.cursor + count - 1) % count;
        } else if ui.key_for(id, NamedKey::Enter) || ui.key_for(id, NamedKey::Space) {
            return Some(self.cursor);
        } else {
            return None;
        }
        self.reveal = true;
        ui.repaint();
        None
    }

    fn rights(&mut self, ui: &mut Ui, app: &mut Desktop, popup: Popup, ctx: &Context) {
        let w = app.words;
        let choose = self.keys(ui, popup.id, 5);
        let meanings = choices::PRESETS.map(|p| view::preset(Some(p), w));
        let small = ui.style().with_size(11.5).line_height(16.);
        let heights =
            meanings.map(|(_, tip)| ui.p.layout_wrapped(tip, small, W - 93.).height + 27.);
        let height = heights.iter().sum::<f32>() + 43.;
        let reveal = std::mem::take(&mut self.reveal).then(|| {
            let top = heights[..self.cursor].iter().sum::<f32>();
            (top, top + heights.get(self.cursor).copied().unwrap_or(43.))
        });
        popup.show(ui, &mut self.scroll, height, reveal, |ui, mut r| {
            let t = ui.theme;
            for (i, (label, tip)) in meanings.into_iter().enumerate() {
                let p = choices::PRESETS[i];
                let id = popup.id.with(("preset", i));
                let at = r.cut_top(heights[i]);
                let selected = ctx.preset == Some(p);
                if row(ui, at, id, selected, self.cursor == i, true) || choose == Some(i) {
                    app.tell(|d| d.set_rights(&ctx.vm.id, p.rights()));
                    popup.close(ui);
                }
                let mut inner = at.inset(0., 4., 25., 4.);
                let icon = [Icon::Eye, Icon::Hand, Icon::Shield, Icon::Bolt][i];
                ui.p.icon(icon.id(), menu_icon(&mut inner), t.ink2);
                ui.caption(
                    inner.cut_top(19.),
                    label,
                    ui.style().weight(if selected { 600 } else { 500 }),
                    t.ink,
                );
                ui.paragraph(inner.x, inner.y, inner.w, tip, small, t.muted);
            }
            divider(ui, &mut r);
            if row(
                ui,
                r,
                popup.id.with("custom"),
                false,
                self.cursor == 4,
                true,
            ) || choose == Some(4)
            {
                popup.close(ui);
                app.nav.manage("ai.scope");
                ui.focus(None);
            }
            ui.p.icon(Icon::Sliders.id(), menu_icon(&mut r), t.ink2);
            ui.caption(r, w.t("ai.scope.custom"), ui.style(), t.ink);
        });
    }

    fn models(
        &mut self,
        ui: &mut Ui,
        app: &mut Desktop,
        popup: Popup,
        draft: &mut Draft,
        ctx: &Context,
    ) {
        let w = app.words;
        let mut groups = app
            .session
            .ai
            .as_mut()
            .map(|d| d.groups(&ctx.vm.id))
            .unwrap_or_default();
        let search = groups.iter().map(|(_, m)| m.len()).sum::<usize>() > 8;
        let query = self
            .search
            .as_ref()
            .map(|s| s.content().trim().to_lowercase())
            .unwrap_or_default();
        let mut height = if search { 40. } else { 0. };
        let mut rows = vec![];
        let mut positions = vec![];
        if query.is_empty()
            && !self.expanded.contains(&draft.provider)
            && let Some((_, models)) = groups
                .iter_mut()
                .find(|(a, _)| a.provider == draft.provider)
        {
            Model::keep_selected(models, draft.model.as_deref());
        }
        for (a, models) in &groups {
            let p = a.provider;
            let name = p.title(w);
            let multi = groups
                .iter()
                .filter(|(b, _)| b.provider.first() == p.first())
                .count()
                > 1;
            let label = if multi {
                format!(
                    "{} · {}",
                    name,
                    a.email
                        .clone()
                        .unwrap_or_else(|| format!("#{}", p.number()))
                )
            } else {
                name.to_owned()
            };
            let all = query.is_empty() || label.to_lowercase().contains(&query);
            if all && models.is_empty() {
                rows.push((height, Line::Header(p, label)));
                height += grid::HEAD;
                rows.push((height, Line::Retry(p, positions.len())));
                positions.push(height);
                height += grid::ROW;
                continue;
            }
            let selected = Model::selected(models, draft.model.as_deref());
            for (count, m) in models
                .iter()
                .filter(|m| {
                    all || m.name.to_lowercase().contains(&query)
                        || m.id.to_lowercase().contains(&query)
                })
                .enumerate()
            {
                if count == 0 {
                    rows.push((height, Line::Header(p, label.clone())));
                    height += grid::HEAD;
                }
                if count == 8 && query.is_empty() && !self.expanded.contains(&p) {
                    rows.push((height, Line::More(p, positions.len())));
                    positions.push(height);
                    height += grid::ROW;
                    break;
                }
                let chosen =
                    draft.provider == p && selected.is_some_and(|selected| selected.id == m.id);
                if chosen && self.initial {
                    self.cursor = positions.len();
                }
                rows.push((
                    height,
                    Line::Model(p, m, positions.len(), chosen, count == 0),
                ));
                positions.push(height);
                height += grid::ROW;
                if chosen && !m.efforts.is_empty() {
                    rows.push((height, Line::Levels(&m.efforts)));
                    height += grid::ROW;
                }
            }
        }
        self.initial = false;
        positions.push(height);
        rows.push((height, Line::Add(positions.len() - 1)));
        height += grid::ROW;
        if ctx.running {
            height += 26.;
        }
        let choose = if ctx.running {
            None
        } else {
            self.keys(ui, popup.id, positions.len())
        };
        self.cursor = self.cursor.min(positions.len() - 1);
        let reveal = std::mem::take(&mut self.reveal).then(|| {
            let y = positions[self.cursor];
            (y, y + grid::ROW)
        });
        let mut chosen = None;
        popup.show(ui, &mut self.scroll, height, reveal, |ui, area| {
            let t = ui.theme;
            if search {
                let input = self.search.get_or_insert_with(|| {
                    TextInput::new(popup.id.with("query"), w.t("word.find"), ui.style(), t.ink)
                });
                if text_field(ui, input, area.with_h(32.), Some(Icon::Search.id()), true) {
                    self.cursor = 0;
                    ui.repaint();
                }
                ui.popup_hitbox(input.id);
            }
            for (offset, line) in rows {
                let h = if matches!(line, Line::Header(..)) {
                    grid::HEAD
                } else {
                    grid::ROW
                };
                let mut at = area.translate(0., offset).with_h(h);
                if ui.p.current_clip().intersect(&at).h <= 0. {
                    continue;
                }
                let style = ui.style().with_size(12.);
                match line {
                    Line::Header(p, label) => {
                        model_mark(ui, menu_icon(&mut at), p, "", popup.dark, t.ink2);
                        let s = cut(ui, &label, at.w, style.weight(600));
                        if s != label {
                            ui.tooltip(popup.id.with(("account", p)), at, &label);
                        }
                        ui.caption(at, &s, style.weight(600), t.muted);
                    }
                    Line::Model(p, m, i, selected, first) => {
                        let id = if first {
                            popup.id.with(p)
                        } else {
                            popup.id.with(("model", p, &m.id))
                        };
                        if row(ui, at, id, selected, i == self.cursor, !ctx.running)
                            || choose == Some(i)
                        {
                            self.cursor = i;
                            chosen = Some((
                                p,
                                Some(m.id.clone()),
                                if selected { draft.effort.clone() } else { None },
                            ));
                        }
                        let rect = at;
                        at.cut_left(grid::FIRST);
                        let label = if m.standard && selected {
                            view::model_name(std::slice::from_ref(m), None, w)
                        } else {
                            m.name.clone()
                        };
                        let name = cut(ui, &label, at.w - 26., ui.style());
                        if ctx.chat.is_some() && draft.provider != p {
                            ui.tooltip(id, rect, w.t("ai.opens_new"));
                        } else if name != label {
                            ui.tooltip(id, rect, &label);
                        }
                        ui.caption(
                            at,
                            &name,
                            ui.style(),
                            if ctx.running { t.muted } else { t.ink },
                        );
                    }
                    Line::Levels(levels) => {
                        let parts = levels
                            .iter()
                            .map(|e| {
                                (
                                    popup.id.with((draft.provider, &draft.model, e)),
                                    e.as_str(),
                                    None,
                                )
                            })
                            .collect::<Vec<_>>();
                        let active = levels.iter().position(|s| Some(s) == draft.effort.as_ref());
                        if let Some(i) = choices::segments(
                            ui,
                            at.pad(6., 0.).center_v(27.),
                            &parts,
                            active,
                            if ctx.running {
                                choices::Mode::Busy
                            } else {
                                choices::Mode::Popup(None)
                            },
                        ) {
                            chosen = Some((
                                draft.provider,
                                draft.model.clone(),
                                Some(levels[i].clone()),
                            ));
                        }
                    }
                    Line::Retry(p, i) => {
                        if row(
                            ui,
                            at,
                            popup.id.with(("retry", p)),
                            false,
                            self.cursor == i,
                            true,
                        ) || choose == Some(i)
                        {
                            app.tell(|d| {
                                d.refresh_models(&ctx.vm.id, p);
                                vec![]
                            });
                            ui.repaint();
                        }
                        at.cut_left(grid::FIRST);
                        at.cut_right(6.);
                        let retry = w.t("word.try_again");
                        let button = at.cut_right(ui.text(retry, style).width + 5.);
                        let reason = cut(ui, w.t("ai.models_failed"), at.w - 4., style);
                        ui.caption(at, &reason, style, t.muted);
                        ui.caption(button, retry, style.weight(600), t.accent);
                    }
                    Line::More(p, i) => {
                        if row(
                            ui,
                            at,
                            popup.id.with(("all", p)),
                            false,
                            self.cursor == i,
                            true,
                        ) || choose == Some(i)
                        {
                            self.expanded.insert(p);
                            ui.repaint();
                        }
                        at.cut_left(grid::FIRST);
                        ui.caption(at, w.t("window.show_all"), style, t.ink2);
                    }
                    Line::Add(i) => {
                        let id = popup.id.with("add");
                        if row(ui, at, id, false, self.cursor == i, true) || choose == Some(i) {
                            popup.close(ui);
                            app.nav.manage("ai.accounts");
                            ui.focus(None);
                        }
                        ui.p.icon(Icon::Plus.id(), menu_icon(&mut at), t.ink2);
                        ui.caption(at, w.t("ai.add_provider"), style.weight(500), t.ink);
                    }
                }
            }
            if ctx.running {
                ui.caption(
                    area.translate(0., height - 26.).with_h(26.).pad(6., 0.),
                    w.t("ai.model.busy"),
                    ui.style().with_size(11.5),
                    t.muted,
                );
            }
        });
        if let Some((p, model, effort)) = chosen {
            if (ctx.chat.is_none() || draft.provider != p)
                && let Some(model) = model.as_deref()
                && let Some(d) = app.session.ai.as_mut()
            {
                d.preview_model(&ctx.vm.id, p, model)
            }
            if let Some(id) = ctx.chat {
                if p != draft.provider {
                    app.open_chat(ui, &ctx.vm.id, None);
                    let next = app
                        .chats
                        .drafts
                        .entry((ctx.vm.id.clone(), None))
                        .or_insert_with(|| Draft::new(ui, ctx.vm, None, w));
                    let text = view::combine_drafts(next.text.content(), draft.text.content());
                    next.text.set_content(&text);
                    draft.text.set_content("");
                    next.provider = p;
                    next.model = model;
                    next.effort = effort;
                    popup.close(ui);
                    return;
                }
                app.tell(|d| d.select_model(id, model.clone(), effort.clone()));
            }
            draft.provider = p;
            draft.model = model;
            draft.effort = effort;
            ui.focus(Some(popup.id));
            ui.repaint();
        }
    }
}
enum Line<'a> {
    Header(Provider, String),
    Model(Provider, &'a Model, usize, bool, bool),
    Levels(&'a [String]),
    More(Provider, usize),
    Retry(Provider, usize),
    Add(usize),
}
