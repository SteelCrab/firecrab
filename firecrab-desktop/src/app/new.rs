use super::*;
use crate::create::{Linux, Tried};

pub(super) struct NewForm {
    pub(super) name: TextInput,
    pub(super) alias: Option<String>,
    size: Size,
    search: Option<TextInput>,
    results: images::Picker,
    expand: bool,
    pub(super) image: usize,
    picker: linuxes::Picker,
    pub(super) network: usize,
    pub(super) choices: Option<Result<Choices, String>>,
}

impl NewForm {
    pub(super) fn preselect(&mut self) {
        self.image = self
            .alias
            .as_ref()
            .and_then(|alias| {
                self.choices
                    .as_ref()?
                    .as_ref()
                    .ok()?
                    .linuxes()
                    .iter()
                    .position(|o| o.installed && o.reference == alias)
            })
            .unwrap_or(0);
        if self.image >= 7 {
            self.search = Some(inside::input(Id::of("linux-search"), ""));
        }
    }
}

impl Desktop {
    pub(super) fn open_new(&mut self, size: Size) {
        let style = TextStyle::new(13.).line_height(19.);
        let ink = look::window(false).ink;
        let mut name = TextInput::new(Id::of("new-name"), "dev", style, ink);
        name.set_content(&free_name(|name| self.session.is_taken(name)));
        self.dialog = Some(Dialog::New(Box::new(NewForm {
            name,
            alias: None,
            size,
            search: None,
            results: Default::default(),
            expand: false,
            image: 0,
            picker: linuxes::Picker::default(),
            network: 0,
            choices: None,
        })));
        let news = self.session.load_choices();
        self.hear(news);
    }
    pub(super) fn new_dialog(&mut self, ui: &mut Ui, mut form: Box<NewForm>) -> Option<Dialog> {
        let t = ui.theme;
        let (mut create, mut cancel) = (None, false);
        let width = 500_f32.min(ui.bounds().w - 32.);
        let escape = dialog(ui, Id::of("new-dialog"), width, |ui, r| {
            let style = ui.style();
            let small = style.with_size(12.5);
            let mut y = r.y;
            y += title(ui, r, self.words.of(label::NEW));
            let field = |ui: &mut Ui, y: f32, name: &str| {
                ui.label(
                    Rect::new(r.x, y, 96., 32.),
                    &look::isolate(name),
                    style,
                    t.ink2,
                );
                Rect::new(r.x + 104., y, r.w - 104., 32.)
            };
            let mut image = None;
            let mut network = None;
            let mut ready = false;
            let mut smallest = 0;
            match &form.choices {
                None => {
                    let at = field(ui, y, self.words.of(label::LINUX));
                    ui.label(
                        at,
                        &look::isolate(self.words.of(label::LOADING)),
                        style,
                        t.muted,
                    );
                    y += 40.;
                }
                Some(Err(error)) => {
                    let issue = crate::cli::explain(error, self.words, None);
                    y += look::paragraph(ui, (r.x, y), r.w, &issue.text, style, t.red) + 8.;
                }
                Some(Ok(choices)) => {
                    let options = choices.linuxes();
                    let ready_to_use = if let Some(search) = &mut form.search {
                        let mut line = Rect::new(r.x, y, r.w, 32.);
                        let back = look::icon_button(
                            ui,
                            Id::of("linux-back"),
                            line.cut_left(28.).center_v(28.),
                            Icon::Left,
                            self.words.of(label::BACK),
                            false,
                            true,
                        );
                        if back {
                            form.results.dismiss();
                            ui.focus(Some(Id::of("linux-more")));
                        }
                        line.cut_left(6.);
                        if text_field(ui, search, line, Some(Icon::Search.id()), true) {
                            form.results.changed(search.content());
                        }
                        let installed = options
                            .iter()
                            .filter(|o| o.installed)
                            .map(|o| o.name.to_owned())
                            .collect::<Vec<_>>();
                        let mut rows = crate::images::suggest(
                            search.content(),
                            crate::images::Place::Sandbox,
                            &installed,
                            &[self.words.lang.tag()],
                        );
                        for row in &mut rows {
                            if options.iter().any(|o| o.needs_update && o.logo == row.logo) {
                                row.about = "guest.needs_update".into();
                            }
                        }
                        let selected = form.results.rows(ui, search, line, &rows, self.words, true);
                        let preview = selected
                            .or_else(|| form.results.highlighted())
                            .and_then(|i| rows.get(i));
                        let explicit = search.content().contains([':', '@', '/']);
                        let matched = preview.and_then(|row| {
                            options.iter().position(|o| {
                                o.reference == row.value
                                    || (!explicit
                                        && o.logo == row.logo
                                        && o.installed == row.installed)
                            })
                        });
                        if let Some(index) = matched {
                            form.image = index;
                        }
                        if let Some(i) = selected {
                            search.set_content(
                                matched.map_or(rows[i].value.as_str(), |j| options[j].reference),
                            );
                        }
                        y += 40.;
                        let line = Rect::new(r.x, y, r.w, 32.);
                        let was = form.image;
                        let dark = self.dark(ui);
                        form.picker
                            .show(ui, line, &options, &mut form.image, self.words, dark);
                        if was != form.image {
                            search.set_content("");
                            form.results.dismiss();
                        }
                        y += 40.;
                        let query = search.content().trim();
                        let found = options.iter().position(|o| {
                            o.reference == query || o.name.eq_ignore_ascii_case(query)
                        });
                        if let Some(index) = found {
                            form.image = index;
                        }
                        let ready = query.is_empty() || found.is_some() || matched.is_some();
                        if back {
                            form.search = None;
                        }
                        ready
                    } else {
                        let cards =
                            Rect::new(r.x, y, r.w, if ui.bounds().h < 560. { 126. } else { 172. });
                        if cards_of_linux(
                            ui,
                            cards,
                            &options,
                            &mut form.image,
                            self.words,
                            self.dark(ui),
                            &self.session.imports,
                        ) {
                            let search = inside::input(
                                Id::of("linux-search"),
                                self.words.t("sandbox.find_more"),
                            );
                            ui.focus(Some(search.id));
                            form.search = Some(search);
                        }
                        y += cards.h + 12.;
                        true
                    };
                    if let Some(row) = options.get(form.image) {
                        let source = row.source;
                        image = Some(source.image());
                        smallest = source.min_disk_gb();
                        ready = ready_to_use;
                        if !ready {
                            let hint = self.words.t("sandbox.unavailable");
                            y += look::paragraph(ui, (r.x, y), r.w, hint, small, t.muted) + 6.;
                        } else if let Some(d) = self
                            .session
                            .imports
                            .get(row.reference)
                            .filter(|d| !d.failed())
                        {
                            meter::compact(
                                ui,
                                Rect::new(r.x, y, r.w, 26.),
                                row.name,
                                &d.meter(self.words),
                            );
                            y += 32.;
                        } else if let Some(hint) = row.hint(self.words) {
                            y += look::paragraph(ui, (r.x, y), r.w, hint, small, t.muted) + 6.;
                        }
                    }
                    if choices.show_network() {
                        let at = field(ui, y, self.words.of(label::NETWORK));
                        let names: Vec<_> = choices
                            .networks
                            .iter()
                            .map(|n| n.label(self.words))
                            .collect();
                        let items: Vec<_> = names.iter().map(|name| Item::Option(name)).collect();
                        if let Some(i) = podbag_ui::widgets::select::select_with(
                            ui,
                            Id::of("network"),
                            at,
                            &items,
                            form.network,
                            true,
                            |ui, i, line| {
                                if let Some(net) = choices.networks.get(i) {
                                    self.hints
                                        .icons()
                                        .get(&crate::identity::Target::network(&net.id))
                                        .paint(
                                            ui,
                                            line.cut_left(23.).center(17., 17.),
                                            ui.theme.surface,
                                            true,
                                        );
                                }
                            },
                        ) {
                            form.network = i;
                        }
                        y += 40.;
                    }
                    network = choices.network(form.network);
                }
            }
            let at = field(ui, y, self.words.of(label::NAME));
            text_field(ui, &mut form.name, at, None, true);
            y += 36.;
            let name = form.name.content().trim().to_owned();
            let problem = self.words.name_problem(&name, self.session.is_taken(&name));
            if let Some(problem) = problem {
                y += look::paragraph(ui, (at.x, y), at.w, problem, small, t.red) + 6.;
            }
            y += 4.;

            let mut line = Rect::new(r.x, y, r.w, 32.);
            ui.label(
                line.cut_left(60.),
                self.words.t("sandbox.size"),
                style,
                t.ink2,
            );
            for (index, key) in ["guide.light", "guide.medium", "guide.large"]
                .into_iter()
                .enumerate()
            {
                let label = self.words.t(key);
                let chosen = form.size == Size::ALL[index];
                let width = ui.text(label, style).width.ceil() + 16.;
                if look::button(
                    ui,
                    Id::of(("size", index)),
                    line.cut_left(width).center_v(28.),
                    label,
                    if chosen { Kind::Strong } else { Kind::Soft },
                    true,
                ) {
                    form.size = Size::ALL[index];
                }
                line.cut_left(5.);
            }
            let change = self.words.t("word.change");
            if look::icon_button(
                ui,
                Id::of("new-size"),
                line.cut_right(26.),
                Icon::Down,
                change,
                false,
                true,
            ) {
                form.expand = !form.expand;
            }
            let summary = format!(
                "{} CPU  ·  {}  ·  {}",
                form.size.cpus(),
                self.words.memory(form.size.memory_gb() * 1024),
                self.words.count("unit.gb", u64::from(form.size.disk_gb()))
            );
            ui.label(line, &summary, style.with_size(11.5), t.muted);
            y += 35.;
            if form.expand {
                let mut line = Rect::new(r.x, y, r.w, 30.);
                let width = (r.w - 16.) / 3.;
                let mut pick =
                    |ui: &mut Ui, key: &str, unit: &str, values: &[u32], selected: &mut usize| {
                        let texts = values
                            .iter()
                            .map(|n| format!("{n} {unit}"))
                            .collect::<Vec<_>>();
                        let items = texts
                            .iter()
                            .map(|text| Item::Option(text))
                            .collect::<Vec<_>>();
                        if let Some(i) = select(
                            ui,
                            Id::of(key),
                            line.cut_left(width),
                            &items,
                            *selected,
                            true,
                        ) {
                            *selected = i;
                        }
                        line.cut_left(8.);
                    };
                pick(ui, "cpu", "CPU", &CPUS, &mut form.size.cpu);
                pick(ui, "memory", "GB", &MEMORY, &mut form.size.memory);
                pick(ui, "disk", "GB", &DISKS, &mut form.size.disk);
                y += 38.;
            }
            let fits = form.size.disk_gb() >= smallest;
            if !fits {
                let text = self.words.disk_problem(smallest);
                y += look::paragraph(ui, (r.x + 104., y), r.w - 104., &text, small, t.red) + 6.;
            }
            y += 8.;
            let ok = problem.is_none() && ready && fits && !self.session.is_busy(CREATE);
            let label = self.words.t("sandbox.create_start");
            let (yes, no) = self.confirm(ui, r, y, label, Kind::Strong, ok);
            let enter = ui
                .keys()
                .find(|(_, k)| k.is(NamedKey::Enter) && k.plain() && !k.repeat)
                .map(|(i, _)| i);
            if let Some(key) = enter {
                ui.consume_key(key);
            }
            if yes || (ok && enter.is_some()) {
                create = Some(NewSandbox {
                    name,
                    cpu: form.size.cpus(),
                    ram_mib: form.size.memory_gb() * 1024,
                    disk_gb: form.size.disk_gb(),
                    image,
                    network,
                });
            }
            cancel = no;
            y + 32. - r.y
        });
        if let Some(new) = create {
            self.act(Action::Create(new));
            return None;
        }
        (!escape && !cancel).then_some(Dialog::New(form))
    }
}

fn cards_of_linux(
    ui: &mut Ui,
    at: Rect,
    rows: &[Linux<'_>],
    image: &mut usize,
    w: Words,
    dark: bool,
    imports: &crate::session::imports::State,
) -> bool {
    let t = ui.theme;
    let width = (at.w - 24.) / 4.;
    let height = (at.h - 8.) / 2.;
    for index in 0..8 {
        let top = at.y + (height + 8.) * (index / 4) as f32;
        let card = Rect::new(at.x + (width + 8.) * (index % 4) as f32, top, width, height);
        let entry = rows.get(index).filter(|_| index != 7);
        let (id, name) = entry.map_or((Id::of("linux-more"), w.t("sandbox.find_more")), |row| {
            (Id::of(("linux", row.reference)), row.name)
        });
        let selected = index == *image && entry.is_some();
        ui.p.bordered(
            card,
            9.,
            if selected || ui.hovered(id) {
                t.sunken
            } else {
                t.surface
            },
            if selected { 1.5 } else { 1. },
            if selected { t.ink } else { t.line },
        );
        let tip = entry.map_or(name, |row| row.reference);
        let chosen = sidebar::hit(ui, id, card, tip);
        let title = entry.map(Linux::title);
        let name = title.as_deref().unwrap_or(name);
        let mut body = card;
        let icon = body.cut_top(height * 0.53).center(24., 24.);
        let mut note = String::new();
        if let Some(row) = entry {
            let distro = Distro::of(row.reference);
            if chosen {
                *image = index;
            }
            let download = imports
                .get(row.reference)
                .filter(|d| !d.failed())
                .map(|d| d.meter(w));
            meter::logo(
                ui,
                icon,
                &distro,
                dark,
                download
                    .as_ref()
                    .map_or(1., |d| d.fraction.unwrap_or_default()),
            );
            if let Some(line) = download {
                meter::bar(ui, card.pad(6., 4.), line.fraction, line.working);
                note = line.percent;
            } else if row.needs_update {
                note = w.t("guest.needs_update").into();
            } else if row.tried == Tried::Unknown {
                note = w.t("sandbox.untested").into();
            } else if !row.installed {
                note = row
                    .size
                    .map(|n| inside::size(w, n))
                    .unwrap_or_else(|| w.t("sandbox.download").into());
            }
        } else {
            ui.p.icon(Icon::Search.id(), icon, t.ink2);
            if chosen {
                return true;
            }
        }
        for (label, size, weight, ink) in [
            (name, 12., if selected { 600 } else { 500 }, t.ink),
            (note.as_str(), 10.5, 400, t.muted),
        ] {
            if label.is_empty() || body.h < 13. {
                break;
            }
            let style = ui.style().with_size(size).weight(weight);
            let shown = cut(ui, label, width - 5., style);
            let text = ui.text(&shown, style);
            ui.p.draw_text(&text, body.x + (body.w - text.width) / 2., body.y, ink);
            body.cut_top(16.);
        }
    }
    false
}
