use super::*;
use crate::look::grid::Caption;
use crate::session::imports::{self, Row};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Page {
    pub film: Option<scene::Card>,
    scroll: ScrollState,
    field: Option<TextInput>,
    slides: std::collections::HashMap<String, Slide>,
}

struct Slide {
    from: f32,
    to: f32,
    start: Instant,
}

impl Slide {
    fn at(&self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() * 5.).min(1.);
        self.from + (self.to - self.from) * t
    }
    fn glide(&mut self, ui: &mut Ui, value: f32) -> f32 {
        let now = ui.now();
        if self.to != value {
            self.from = self.at(now).min(value);
            self.to = value;
            self.start = now;
        }
        let current = self.at(now);
        if current < value {
            ui.repaint();
        }
        current
    }
}

impl Desktop {
    pub(super) fn sandbox_images(&mut self, ui: &mut Ui, mut area: Rect) {
        let w = self.words;
        let mut head = column(area.cut_top(TABS));
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(CAPTION * 3.);
        }
        let label = format!("＋ {}", w.t("simages.add"));
        let width = look::button_width(ui, &label);
        if look::button(
            ui,
            Id::of("images-add"),
            head.cut_right(width).center_v(30.),
            &label,
            Kind::Strong,
            true,
        ) {
            if self.images.field.take().is_none() {
                let field = inside::input(Id::of("images-field"), w.t("simages.find"));
                ui.focus(Some(field.id));
                self.images.field = Some(field);
                self.images.scroll.offset = 0.;
            }
            ui.repaint();
        }
        if self.images.film.is_none()
            && let Some(scene) = crate::scene::Scene::new("image")
        {
            let mut card = scene::Card::new(scene, None, &self.preferences);
            if !self.preferences.open_films.contains("scene.image") {
                card.folded = true;
            }
            self.images.film = Some(card);
        }
        if let Some(film) = &mut self.images.film {
            film.title_button(ui, &mut head, w);
        }
        let title = ui.style().with_size(14.).weight(600);
        ui.caption(head, w.t("sidebar.linux_images"), title, ui.theme.ink);
        let mut scroll = std::mem::take(&mut self.images.scroll);
        let mut start = None;
        scroll_view(
            ui,
            Id::of("sandbox-images"),
            area,
            &mut scroll,
            |ui, area| {
                let mut at = column(area);
                let visible = !self.hidden && !self.quitting && self.dialog.is_none();
                at.y += scene::card(ui, at, w, &mut self.images.film, visible);
                if let Some(card) = &mut self.images.film {
                    let fold = card.take_fold();
                    if let Some(key) = card.take_seen() {
                        self.save(menu::Preference::Watched(key));
                    }
                    if let Some((key, folded)) = fold {
                        self.save(menu::Preference::Fold(key, folded));
                    }
                }
                at.y += look::paragraph(
                    ui,
                    (at.x, at.y),
                    at.w,
                    w.t("group.image.about"),
                    ui.style().with_size(12.),
                    ui.theme.muted,
                ) + 9.;
                let rows = self.session.image_rows();
                if self.images.field.is_some() {
                    start = self.image_input(ui, &mut at, &rows);
                }
                let dark = self.dark(ui);
                let imports = &self.session.imports;
                self.images
                    .slides
                    .retain(|key, _| imports.get(key).is_some_and(|d| !d.failed()));
                for download in &imports.downloads {
                    let rect = at.cut_top(grid::PICTURE_ROW);
                    ui.p.fill(rect.with_h(1.), ui.theme.line);
                    let mut line = download.meter(w);
                    let (name, logo) = download.title();
                    let mut body = rect;
                    let icon = body.cut_left(grid::FIRST).with_w(28.).center_v(28.);
                    let distro = Distro::of(logo);
                    if download.failed() {
                        meter::logo(ui, icon, &distro, dark, 1.);
                        let retry = w.t("word.try_again");
                        let width = look::button_width(ui, retry);
                        if look::button(
                            ui,
                            Id::of(("image-retry", &download.source)),
                            body.cut_right(width).center_v(28.),
                            retry,
                            Kind::Soft,
                            true,
                        ) {
                            start = Some(download.source.clone());
                        }
                        let title = cut(ui, &name, body.w - 8., ui.style());
                        ui.caption(
                            body.cut_top(25.),
                            &title,
                            ui.style().weight(600),
                            ui.theme.ink,
                        );
                        let text = cut(ui, &line.text, body.w - 8., ui.style());
                        ui.caption(body, &text, ui.style(), ui.theme.red);
                        continue;
                    }
                    if let Some(value) = line.fraction
                        && !crate::settings::reduced_motion()
                    {
                        let slide =
                            self.images
                                .slides
                                .entry(download.source.clone())
                                .or_insert(Slide {
                                    from: value,
                                    to: value,
                                    start: ui.now(),
                                });
                        line.fraction = Some(slide.glide(ui, value));
                    }
                    meter::logo(ui, icon, &distro, dark, line.fraction.unwrap_or_default());
                    body.cut_right(grid::LAST);
                    meter::bar(ui, body.pad(0., 8.), line.fraction, line.working);
                    body.cut_bottom(11.);
                    let percent = body.cut_right(43.);
                    ui.caption(
                        percent,
                        &line.percent,
                        ui.style().mono().weight(600),
                        ui.theme.ink,
                    );
                    let style = ui.style().weight(600);
                    let width = ui.text(&name, style).width.ceil().min(body.w * 0.42) + 4.;
                    let title = cut(ui, &name, width - 3., style);
                    ui.caption(body.cut_left(width), &title, style, ui.theme.ink);
                    body.cut_left(6.);
                    let small = ui.style().with_size(12.);
                    let text = cut(ui, &line.text, body.w, small);
                    ui.caption(body, &text, small, ui.theme.muted);
                    hint(
                        ui,
                        rect,
                        Id::of(("image-progress", &download.source)),
                        &format!("{name} · {}", line.text),
                    );
                }
                if let Some(error) = &imports.error {
                    let text = crate::cli::explain(error, w, None).text;
                    at.y +=
                        look::paragraph(ui, (at.x, at.y), at.w, &text, ui.style(), ui.theme.red)
                            + 6.;
                } else if rows.is_empty()
                    && imports.downloads.is_empty()
                    && self.images.field.is_none()
                {
                    let key = if imports.loaded {
                        "cimages.empty"
                    } else {
                        label::LOADING
                    };
                    ui.caption(at.cut_top(44.), w.t(key), ui.style(), ui.theme.muted);
                }
                for row in &rows {
                    self.image_row(ui, at.cut_top(grid::PICTURE_ROW), row);
                }
                if !rows.is_empty() {
                    ui.p.fill(at.with_h(1.), ui.theme.line);
                    at.cut_top(10.);
                    let mut foot = at.cut_top(32.);
                    let used = w.fill(
                        "simages.used",
                        &[("size", &imports::size(w, imports::bytes(&rows, false)))],
                    );
                    let free = imports::bytes(&rows, true);
                    if rows.iter().any(Row::unused) {
                        let clean =
                            format!("{} · {}", w.t("simages.clean"), imports::size(w, free));
                        let width = look::button_width(ui, &clean);
                        let target = if width + ui.text(&used, ui.style()).width + 10. > foot.w {
                            at.cut_top(32.).cut_right(width.min(at.w))
                        } else {
                            foot.cut_right(width)
                        };
                        if look::button(
                            ui,
                            Id::of("images-clean"),
                            target,
                            &clean,
                            Kind::Soft,
                            true,
                        ) {
                            self.dialog = Some(Dialog::DeleteImages(
                                rows.into_iter().filter(Row::unused).collect(),
                                Default::default(),
                            ));
                        }
                    }
                    ui.caption(foot, &used, ui.style(), ui.theme.muted);
                }
                at.y - area.y + 20. + self.foot
            },
        );
        self.images.scroll = scroll;
        if let Some(reference) = start {
            self.images.field = None;
            self.images.scroll.offset = 0.;
            self.session.add_image(&reference);
            ui.focus(None);
            ui.repaint();
        }
    }

    fn image_input(&mut self, ui: &mut Ui, at: &mut Rect, rows: &[Row]) -> Option<String> {
        let w = self.words;
        let dark = self.dark(ui);
        let field = self.images.field.as_mut()?;
        text_field(ui, field, at.cut_top(32.), Some(Icon::Search.id()), true);
        let query = field.content().trim().to_lowercase();
        if ui.key_for(field.id, NamedKey::Escape) {
            self.images.field = None;
            return None;
        }
        if ui.key_for(field.id, NamedKey::Enter) && !query.is_empty() {
            return Some(field.content().trim().into());
        }
        at.cut_top(8.);
        let width = (at.w - 8.) / 2.;
        let mut y = at.y;
        let small = ui.style().with_size(12.);
        let picks = imports::picks(rows, w);
        let size_width = picks
            .iter()
            .filter(|pick| pick.have)
            .map(|pick| ui.text(&pick.size, small).width.ceil() + 3.)
            .fold(0., f32::max)
            .min(width * 0.55);
        for (i, pick) in picks
            .into_iter()
            .filter(|p| p.name.to_lowercase().contains(&query) || p.reference.contains(&query))
            .enumerate()
        {
            let area = Rect::new(
                at.x + (i % 2) as f32 * (width + 8.),
                at.y + (i / 2) as f32 * 40.,
                width,
                40.,
            );
            y = area.bottom();
            let id = Id::of(("image-pick", pick.reference));
            let available = !pick.have
                && !self
                    .session
                    .imports
                    .get(pick.reference)
                    .is_some_and(|d| !d.failed());
            if available && sidebar::hit(ui, id, area, pick.reference) {
                return Some(pick.reference.into());
            }
            if available && ui.hovered(id) {
                ui.p.rounded(area, 7., ui.theme.sunken);
            }
            let mut body = area.pad(5., 0.);
            meter::logo(
                ui,
                body.cut_left(30.).with_w(22.).center_v(22.),
                &Distro::of(pick.reference),
                dark,
                1.,
            );
            if pick.have {
                let size = if ui.text(&pick.size, small).width + 1. > size_width {
                    w.t("cimages.have")
                } else {
                    &pick.size
                };
                ui.caption(body.cut_right(size_width), size, small, ui.theme.muted);
            }
            let label = cut(ui, &pick.name, body.w - 3., small);
            ui.caption(
                body,
                &label,
                small,
                if available {
                    ui.theme.ink
                } else {
                    ui.theme.muted
                },
            );
        }
        at.y = y + 10.;
        None
    }

    fn image_row(&mut self, ui: &mut Ui, rect: Rect, row: &Row) {
        let w = self.words;
        let t = ui.theme;
        let id = Id::of(("image-row", &row.alias));
        let grid = grid::Row::new(rect, 76.);
        ui.p.fill(rect.with_h(1.), t.line);
        meter::logo(ui, grid.icon, &Distro::of(&row.alias), self.dark(ui), 1.);
        let mut title = grid.title();
        let size = title.cut_right(78.);
        let small = ui.style().with_size(12.);
        let title_style = ui.style().weight(600);
        let width = ui
            .text(&row.name, title_style)
            .width
            .ceil()
            .min(title.w - 4.);
        let name = cut(ui, &row.name, width + 1., title_style);
        if width + ui.text(&row.version, small).width + 12. > title.w && !row.version.is_empty() {
            ui.caption(title.cut_top(28.), &name, title_style, t.ink);
        } else {
            ui.caption(title.cut_left(width + 7.), &name, title_style, t.ink);
        }
        let version = cut(ui, &row.version, title.w - 4., small);
        ui.caption(title, &version, small, t.muted);
        ui.caption(size, &row.size, small, t.muted);
        hint(ui, rect.with_w(rect.w - grid::LAST), id, &row.tip);
        let mut state = grid.state.with_w(grid.button.right() - grid.state.x);
        if let Some(error) = &row.error {
            let retry = w.t("word.try_again");
            let width = look::button_width(ui, retry);
            if row.unused()
                && look::button(
                    ui,
                    id.with("retry"),
                    state.cut_right(width).center_v(28.),
                    retry,
                    Kind::Soft,
                    true,
                )
            {
                self.dialog = Some(Dialog::DeleteImages(vec![row.clone()], Default::default()));
            }
            let message = cut(ui, error, state.w, small);
            ui.caption(state, &message, small, t.red);
        } else {
            let text = cut(ui, &row.used, state.w, small);
            ui.caption(state, &text, small, t.muted);
        }
        let create = id.with("make");
        let delete = id.with("delete");
        let action = format!("{}…", w.t("command.vm create.name"));
        let remove = row.blocked.as_ref().map_or_else(
            || format!("{}…", w.t("word.delete")),
            |reason| format!("{} · {reason}", w.t("word.delete")),
        );
        let mut del = Entry::new(delete, &remove, row.unused());
        del.line_above = true;
        let chosen = look::menu(
            ui,
            id.with("more"),
            grid.end,
            (Icon::More, w.t("word.more")),
            &[
                Entry::new(create, &action, !self.session.is_busy(CREATE)),
                del,
            ],
            self.appearance,
            &mut self.menu,
        );
        if chosen == Some(create) {
            self.open_new(Default::default());
            if let Some(Dialog::New(form)) = &mut self.dialog {
                form.alias = Some(row.alias.clone());
                form.preselect();
            }
        } else if chosen == Some(delete) {
            self.dialog = Some(Dialog::DeleteImages(vec![row.clone()], Default::default()));
        }
    }

    pub(super) fn image_question(
        &mut self,
        ui: &mut Ui,
        rows: Vec<Row>,
        mut scroll: ScrollState,
    ) -> Option<Dialog> {
        let w = self.words;
        let mut answer = (false, false);
        let width = 420_f32.min(ui.bounds().w - 32.);
        let escape = dialog(ui, Id::of("delete-images"), width, |ui, r| {
            let mut y = r.y
                + title(
                    ui,
                    r,
                    w.t(if rows.len() == 1 {
                        "simages.delete"
                    } else {
                        "simages.clean"
                    }),
                );
            let h = (rows.len() as f32 * 30.).min(ui.bounds().h * 0.4);
            scroll_view(
                ui,
                Id::of("images-to-delete"),
                Rect::new(r.x, y, r.w, h),
                &mut scroll,
                |ui, mut list| {
                    for row in &rows {
                        let mut line = list.cut_top(30.);
                        ui.caption(line.cut_right(88.), &row.size, ui.style(), ui.theme.muted);
                        let name = cut(ui, &row.title(), line.w - 6., ui.style());
                        ui.caption(line, &name, ui.style(), ui.theme.ink);
                    }
                    rows.len() as f32 * 30.
                },
            );
            y += h + 12.;
            y += look::paragraph(
                ui,
                (r.x, y),
                r.w,
                w.t("simages.again"),
                ui.style(),
                ui.theme.ink2,
            ) + 16.;
            answer = self.confirm(ui, r, y, w.t("word.delete"), Kind::Danger, true);
            y + 32. - r.y
        });
        if answer.0 {
            self.session
                .delete_images(&rows.iter().map(|r| r.alias.clone()).collect::<Vec<_>>());
            return None;
        }
        (!escape && !answer.1).then_some(Dialog::DeleteImages(rows, scroll))
    }
}

fn hint(ui: &mut Ui, area: Rect, id: Id, text: &str) {
    ui.p.hitbox(area, id, CursorIcon::Default);
    ui.tooltip(id, area, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;
    use podbag_ui::{testing::Harness, ui::UiView};

    fn desktop() -> Desktop {
        Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN)
    }

    #[test]
    fn the_disk_space_link_loads_the_image_list_on_its_first_visit() {
        let mut app = desktop();
        app.show_work("1");
        let mut window = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
        window.view_mut().app.chats.screen.images = true;
        window.repaint();
        let app = &window.view().app;
        assert!(matches!(app.nav.page(), crate::nav::Page::Manage(key) if key == "image"));
        assert!(app.session.imports.loaded);
    }

    #[test]
    fn a_click_on_retry_after_a_failed_deletion_opens_the_confirmation() {
        let mut app = desktop();
        app.open_group("image");
        app.session.add_image("fedora:44");
        app.apply(Msg::Images(Box::new(imports::Reply::Deleted(vec![(
            vec!["fedora-44".into()],
            Some("delete".into()),
        )]))));
        let mut window = Harness::new(UiView::new(app), 1000., 970.);
        let retry = Id::of(("image-row", "fedora-44")).with("retry");
        let rect = window.hitbox(retry).unwrap();
        window.click(Point::new(rect.x + rect.w / 2., rect.y + rect.h / 2.));
        assert!(matches!(
            window.view().app.dialog,
            Some(Dialog::DeleteImages(..))
        ));
    }

    #[test]
    fn the_image_film_starts_folded_and_respects_the_saved_open_choice() {
        let mut app = desktop();
        app.open_group("image");
        let mut window = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
        window.click_id(Id::of(("film-open", "image")));
        let app = &mut window.view_mut().app;
        assert!(app.preferences.open_films.contains("scene.image"));
        app.images.film = None;
        window.repaint();
        assert!(!window.view().app.images.film.as_ref().unwrap().folded);
    }

    #[test]
    fn the_window_stops_reading_the_library_when_it_leaves_the_page_or_hides() {
        let mut app = desktop();
        app.open_group("image");
        app.nav.search();
        app.apply(Msg::Snapshot(Ok(Default::default())));
        assert!(!app.session.imports.opened);
        app.open_group("image");
        app.hidden = true;
        app.apply(Msg::Snapshot(Ok(Default::default())));
        assert!(!app.session.imports.opened);
    }
}
