//! Both chat menus leave the draft and its scroll position in place.

use super::*;
use ai::{Model, Preset};

const W: f32 = 272.;
const ROW: f32 = 42.;
const AGENTS: [Provider; 2] = [Provider::Claude, Provider::Codex];

pub(super) struct Context<'a> {
    pub vm: &'a Vm,
    pub running_model: Option<&'a str>,
    pub models: &'a [Model],
    pub preset: Option<Preset>,
    pub running: bool,
    pub existing: bool,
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
    list: bool,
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
    ui.label(inner, text, style, ui.theme.ink2);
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

fn divider(ui: &mut Ui, r: &mut Rect) {
    ui.p.fill(r.cut_top(9.).pad(3., 4.), ui.theme.line);
}

fn heading(ui: &mut Ui, r: &mut Rect, text: &str) {
    ui.label(
        r.cut_top(22.).pad(7., 0.),
        text,
        ui.style().with_size(11.5),
        ui.theme.muted,
    );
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
        let tip = format!("{} · {name}", view::provider(draft.provider));
        let agent = chip(
            ui,
            &mut area,
            Id::of("chat-model"),
            &name,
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
                    usize::from(draft.provider == Provider::Codex)
                };
                ui.focus(Some(popup.id));
                ui.open_popup((!ui.popup_open(popup.id)).then_some(popup.id));
                return;
            }
        }
        if ui.popup_open(scope.id) {
            self.rights(ui, app, scope, &ctx);
        } else if ui.popup_open(agent.id) {
            if self.list && !ctx.running {
                self.models(ui, app, agent, draft, &ctx);
            } else {
                self.agents(ui, app, agent, draft, &ctx);
            }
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
            meanings.map(|(_, tip)| ui.p.layout_wrapped(tip, small, W - 73.).height + 27.);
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
                let mut inner = at.inset(7., 4., 25., 4.);
                let icon = [Icon::Eye, Icon::Hand, Icon::Shield, Icon::Bolt][i];
                ui.p.icon(icon.id(), inner.cut_left(16.).center_v(16.), t.ink2);
                inner.cut_left(8.);
                ui.label(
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
            r.cut_left(7.);
            ui.p.icon(Icon::Sliders.id(), r.cut_left(16.).center_v(16.), t.ink2);
            r.cut_left(8.);
            ui.label(r, w.t("ai.scope.custom"), ui.style(), t.ink);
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
        let n = ctx.models.len() + 1;
        let choose = self.keys(ui, popup.id, n);
        let height = 22. + n as f32 * 31.;
        let reveal = std::mem::take(&mut self.reveal).then(|| {
            let top = 22. + self.cursor as f32 * 31.;
            (top, top + 31.)
        });
        popup.show(ui, &mut self.scroll, height, reveal, |ui, mut r| {
            heading(ui, &mut r, w.t("ai.model"));
            for (i, model) in std::iter::once(None)
                .chain(ctx.models.iter().map(Some))
                .enumerate()
            {
                let value = model.map(|m| m.id.as_str());
                let label = view::model_name(ctx.models, value, w);
                let at = r.cut_top(31.);
                let id = popup.id.with(("model", value));
                if row(
                    ui,
                    at,
                    id,
                    draft.model.as_deref() == value,
                    self.cursor == i,
                    true,
                ) || choose == Some(i)
                {
                    self.list = false;
                    self.reveal = true;
                    self.cursor = usize::from(draft.provider == Provider::Codex);
                    if draft.model.as_deref() != value {
                        let target = app.agent_draft(ui, ctx, draft);
                        target.model = value.map(str::to_owned);
                        target.effort = None;
                    }
                    ui.repaint();
                }
                let mut inner = at.inset(9., 0., 26., 0.);
                let icon = inner.cut_left(14.).center_v(14.);
                model_mark(
                    ui,
                    icon,
                    draft.provider,
                    ctx.mark_name(value),
                    popup.dark,
                    ui.theme.ink,
                );
                inner.cut_left(6.);
                ui.label(inner, &label, ui.style(), ui.theme.ink);
            }
        });
    }

    fn agents(
        &mut self,
        ui: &mut Ui,
        app: &mut Desktop,
        popup: Popup,
        draft: &mut Draft,
        ctx: &Context,
    ) {
        let w = app.words;
        let enabled = !ctx.running;
        let model = Model::selected(ctx.models, draft.model.as_deref());
        let efforts = model.map_or(&[][..], |m| m.efforts.as_slice());
        let has_models = !ctx.models.is_empty();
        let count = 2 + efforts.len() + usize::from(has_models);
        let choose = if enabled {
            self.keys(ui, popup.id, count)
        } else {
            None
        };
        let mut height = 22. + 2. * ROW;
        if has_models {
            height += 9. + 31.;
        }
        if !efforts.is_empty() {
            height += 53.;
        }
        if !enabled {
            height += 25.;
        }
        let reveal = std::mem::take(&mut self.reveal).then(|| {
            if self.cursor < 2 {
                let top = 22. + self.cursor as f32 * ROW;
                (top, top + ROW)
            } else if self.cursor == count - 1 {
                (height - 31., height)
            } else {
                (22. + 2. * ROW + 9., height - 31.)
            }
        });
        popup.show(ui, &mut self.scroll, height, reveal, |ui, mut r| {
            let t = ui.theme;
            let ink = if enabled { t.ink } else { t.muted };
            heading(
                ui,
                &mut r,
                w.t(if ctx.existing && enabled {
                    "ai.new_chat"
                } else {
                    "ai.agent"
                }),
            );
            for (i, p) in AGENTS.into_iter().enumerate() {
                let selected = p == draft.provider;
                let at = r.cut_top(ROW);
                let id = popup.id.with(p);
                let label = if selected {
                    view::active_model(ctx.models, draft.model.as_deref(), ctx.running_model, w)
                } else if let Some(d) = &mut app.session.ai
                    && let View::Ready(models) = d.models(&ctx.vm.id, p)
                {
                    view::model_name(&models, None, w)
                } else {
                    w.t("ai.default").into()
                };
                if (row(ui, at, id, selected, self.cursor == i, enabled) || choose == Some(i))
                    && !selected
                {
                    let target = app.agent_draft(ui, ctx, draft);
                    target.provider = p;
                    target.model = None;
                    target.effort = None;
                    self.cursor = i;
                    ui.repaint();
                }
                let mut inner = at.inset(7., 3., 26., 3.);
                let icon = inner.cut_left(16.).center_v(16.);
                model_mark(ui, icon, p, "", popup.dark, ink);
                inner.cut_left(8.);
                ui.label(
                    inner.cut_top(19.),
                    view::provider(p),
                    ui.style().weight(if selected { 600 } else { 500 }),
                    ink,
                );
                ui.label(inner, &label, ui.style().with_size(11.5), t.muted);
            }
            if has_models {
                divider(ui, &mut r);
            }
            if !efforts.is_empty() {
                heading(ui, &mut r, w.t("ai.effort"));
                let texts = efforts.iter().map(|s| view::detail(s)).collect::<Vec<_>>();
                let parts = texts
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        (
                            popup.id.with((draft.provider, &draft.model, &efforts[i])),
                            s.as_str(),
                            None,
                        )
                    })
                    .collect::<Vec<_>>();
                let active = efforts
                    .iter()
                    .position(|s| Some(s) == draft.effort.as_ref());
                let bar = r.cut_top(31.).center_v(28.);
                let mode = if enabled {
                    choices::Mode::Popup(self.cursor.checked_sub(2))
                } else {
                    choices::Mode::Busy
                };
                let pick = choices::segments(ui, bar, &parts, active, mode);
                if let Some(i) = pick.or_else(|| choose.and_then(|n| n.checked_sub(2)))
                    && let Some(value) = efforts.get(i)
                    && active != Some(i)
                {
                    self.cursor = i + 2;
                    app.agent_draft(ui, ctx, draft).effort = Some(value.clone());
                    ui.repaint();
                }
            }
            if has_models {
                let at = r.cut_top(31.);
                if row(
                    ui,
                    at,
                    popup.id.with("models"),
                    false,
                    self.cursor == count - 1,
                    enabled,
                ) || choose == Some(count - 1)
                {
                    self.list = true;
                    self.reveal = true;
                    self.cursor = ctx
                        .models
                        .iter()
                        .position(|m| Some(&m.id) == draft.model.as_ref())
                        .map_or(0, |i| i + 1);
                    ui.repaint();
                }
                let mut inner = at.pad(7., 0.);
                ui.label(
                    inner.cut_left(78.),
                    w.t("ai.model"),
                    ui.style().with_size(12.),
                    t.muted,
                );
                ui.p.icon(
                    Icon::Right.id(),
                    inner.cut_right(16.).center_v(16.),
                    t.muted,
                );
                let label =
                    view::active_model(ctx.models, draft.model.as_deref(), ctx.running_model, w);
                let style = ui.style().with_size(12.);
                let width = ui.text(&label, style).width.ceil() + 3.;
                let mut value = inner.cut_right(14. + 6. + width);
                let icon = value.cut_left(14.).center_v(14.);
                model_mark(
                    ui,
                    icon,
                    draft.provider,
                    ctx.mark_name(draft.model.as_deref()),
                    popup.dark,
                    ink,
                );
                value.cut_left(6.);
                ui.label(value, &label, style, ink);
            }
            if !enabled {
                ui.label(
                    r.pad(7., 0.),
                    w.t("ai.model.busy"),
                    ui.style().with_size(11.5),
                    t.muted,
                );
            }
        });
    }
}

impl Desktop {
    // A saved conversation belongs to its provider. Start a new draft for a different setup.
    fn agent_draft<'a>(
        &'a mut self,
        ui: &mut Ui,
        ctx: &Context,
        draft: &'a mut Draft,
    ) -> &'a mut Draft {
        if !ctx.existing {
            return draft;
        }
        self.open_chat(ui, &ctx.vm.id, None);
        let target = self
            .chats
            .drafts
            .entry((ctx.vm.id.clone(), None))
            .or_insert_with(|| {
                let mut next = Draft::new(ui, ctx.vm, None, self.words);
                next.folder.set_content(draft.folder.content());
                next
            });
        target.provider = draft.provider;
        target.model.clone_from(&draft.model);
        target.effort.clone_from(&draft.effort);
        target
    }
}
