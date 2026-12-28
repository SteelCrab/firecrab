use super::*;
use crate::nav::Tab;
use podbag::Compose;
use podbag_ui::widgets::checkbox::checkbox;

impl Desktop {
    pub(in crate::app) fn storage(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, tab: Tab) {
        let id = vm.id.as_str();
        let w = self.words;
        let t = ui.theme;
        match tab {
            Tab::Volumes => {
                let key = Id::of(("volume", id));
                let field = self
                    .guest
                    .fields
                    .entry(key)
                    .or_insert_with(|| input(key, w.t("field.name")));
                let mut tools = Tools {
                    right: r.right(),
                    middle: r.y + 16.,
                };
                if tools.button(
                    ui,
                    key.with("measure"),
                    w.t("containers.measure"),
                    Kind::Soft,
                    true,
                ) {
                    self.session.inside.refresh(id);
                }
                if tools.button(
                    ui,
                    key.with("add"),
                    w.t("containers.volume_add"),
                    Kind::Soft,
                    !field.content().is_empty(),
                ) {
                    self.session
                        .inside
                        .act(id, Act::CreateVolume(field.content().to_owned()));
                    field.set_content("");
                }
                text_field(
                    ui,
                    field,
                    r.with_h(32.).with_w(tools.right - r.x),
                    None,
                    true,
                );
                r.y += 42.;
                let rows = self.session.inside.volumes(id).known().unwrap_or_default();
                let mut remove = None;
                for v in rows {
                    if !inside::visible(ui, r.with_h(46.)) {
                        r.y += 46.;
                        continue;
                    }
                    let sz = v.bytes.map(|n| size(w, n)).unwrap_or_default();
                    if remove_row(ui, r, w, key.with(&v.name), &v.name, &sz, &v.used_by) {
                        remove = Some(Act::RemoveVolume(v.name.clone()));
                    }
                }
                if rows.is_empty() {
                    notice(ui, r, w.t("containers.no_volumes"));
                }
                if let Some(act) = remove {
                    self.session.inside.plan(id, act);
                }
            }
            Tab::Networks => {
                let rows = self.session.inside.networks(id).known().unwrap_or_default();
                let mut remove = None;
                for net in rows {
                    if !inside::visible(ui, r.with_h(46.)) {
                        r.y += 46.;
                        continue;
                    }
                    let key = Id::of(("network", id, &net.id));
                    let mut line = r.with_h(46.);
                    r.y += 46.;
                    let icon = line.cut_left(44.).with_w(28.).center_v(28.);
                    self.picker.button(
                        ui,
                        self.hints.icons(),
                        w,
                        (key.with("icon"), icon),
                        crate::identity::Target::network(&net.id),
                        true,
                    );
                    if remove_row(ui, &mut line, w, key, &net.name, &net.subnet, &net.members) {
                        remove = Some(Act::RemoveNetwork(net.name.clone()));
                    }
                }
                if rows.is_empty() {
                    notice(ui, r, w.t("containers.no_networks"));
                }
                if let Some(act) = remove {
                    self.session.inside.plan(id, act);
                }
            }
            Tab::Projects => {
                let mut row = r.with_h(32.);
                let key = Id::of(("compose", id));
                let title = self
                    .guest
                    .fields
                    .entry(key.with("name"))
                    .or_insert_with(|| input(key.with("name"), w.t("containers.compose_name")));
                text_field(ui, title, row.cut_left(row.w * 0.26), None, true);
                let name = title.content().trim().to_owned();
                row.cut_left(8.);
                let path = self
                    .guest
                    .fields
                    .entry(key)
                    .or_insert_with(|| input(key, w.t("containers.compose")));
                let label = w.t("guest.up");
                let width = look::button_width(ui, label);
                let button = row.cut_right(width).center_v(28.);
                row.cut_right(8.);
                text_field(ui, path, row, None, true);
                if look::button(
                    ui,
                    key.with("up"),
                    button,
                    label,
                    Kind::Strong,
                    !path.content().is_empty() && !name.is_empty(),
                ) {
                    self.session.inside.plan(
                        id,
                        Act::Up(Compose {
                            name,
                            file: path.content().into(),
                        }),
                    );
                }
                r.y += 42.;
                let projects = self.session.inside.projects(id).known().unwrap_or_default();
                if projects.is_empty() {
                    notice(ui, r, w.t("containers.no_projects"));
                }
                let mut action = None;
                for project in projects {
                    let height = 54. + 26. * project.members.len() as f32;
                    if !inside::visible(ui, r.with_h(height)) {
                        r.y += height;
                        continue;
                    }
                    let mut row = r.with_h(54.);
                    let name = &project.name;
                    let id_row = key.with(name);
                    let menu = row.cut_right(28.).center_v(28.);
                    let on = project
                        .members
                        .iter()
                        .filter(|m| m.running)
                        .count()
                        .to_string();
                    let count = w.fill(
                        "containers.running",
                        &[("on", &on), ("total", &project.members.len().to_string())],
                    );
                    ui.label(row.cut_right(134.), &count, ui.style(), t.muted);
                    pair(ui, row, name, project.file.as_deref().unwrap_or_default());
                    let entries = [
                        Entry::new(id_row.with("stop"), w.of(label::TURN_OFF), true),
                        Entry::new(
                            id_row.with("down"),
                            w.t("guest.down"),
                            project.file.is_some(),
                        ),
                        Entry::new(id_row.with("data"), w.t("containers.project_data"), true),
                    ];
                    if let Some(chosen) = look::menu(
                        ui,
                        id_row,
                        menu,
                        (Icon::More, w.of(label::MORE)),
                        &entries,
                        self.appearance,
                        &mut self.menu,
                    ) {
                        if chosen == entries[0].id {
                            action = Some(Act::StopProject(name.clone()));
                        }
                        if chosen == entries[1].id
                            && let Some(file) = &project.file
                        {
                            action = Some(Act::Down(Compose {
                                name: name.clone(),
                                file: file.clone(),
                            }));
                        }
                        if chosen == entries[2].id {
                            action = Some(Act::RemoveProjectData(name.clone()));
                        }
                    }
                    r.y += 54.;
                    for member in &project.members {
                        if !inside::visible(ui, r.with_h(26.)) {
                            r.y += 26.;
                            continue;
                        }
                        let mut line = r.with_h(26.).inset(14., 0., 0., 0.);
                        let image = self
                            .session
                            .inside
                            .containers(id)
                            .known()
                            .and_then(|rows| rows.iter().find(|c| c.name == member.name))
                            .map_or("", |c| c.image.as_str());
                        let target = crate::identity::Target::container(id, &member.name, image);
                        self.hints.icons().get(&target).paint(
                            ui,
                            line.cut_left(24.).center(16., 16.),
                            t.page,
                            member.running,
                        );
                        if member.running {
                            sidebar::dot(ui, line.cut_left(14.), self.dark(ui));
                        }
                        ui.label(line, &member.name, ui.style(), t.ink2);
                        r.y += 26.;
                    }
                }
                if let Some(act) = action {
                    if matches!(act, Act::StopProject(_)) {
                        self.session.inside.act(id, act);
                    } else {
                        self.session.inside.plan(id, act);
                    }
                }
            }
            Tab::Engine => {
                let Some(engine) = self.session.inside.engine(id).known().cloned() else {
                    return;
                };
                let key = Id::of(("engine", id));
                let mut tools = Tools {
                    right: r.right(),
                    middle: r.y + 18.,
                };
                if tools.button(
                    ui,
                    key.with("update"),
                    w.t("command.update.name"),
                    Kind::Soft,
                    self.session.inside.busy(id, "@engine").is_none(),
                ) {
                    self.session.inside.plan(id, Act::Update);
                }
                if tools.button(
                    ui,
                    key.with("check"),
                    w.t("containers.check"),
                    Kind::Soft,
                    self.session.inside.busy(id, "@engine").is_none(),
                ) && let Some(check) = self.session.inside.act(id, Act::Check)
                {
                    self.guest.checks.push(check);
                }
                let mut parts = vec![w.fill("containers.service", &[("version", &engine.version)])];
                for (key, value) in [
                    ("cimages.used", engine.disk_used),
                    ("cimages.free", engine.disk_free),
                ] {
                    if let Some(n) = value {
                        parts.push(w.fill(key, &[("size", &size(w, n))]));
                    }
                }
                let mut at = r.with_h(36.).with_w(tools.right - r.x);
                let details = parts.join("  ·  ");
                if at.w >= ui.text(&details, ui.style()).width + 25. {
                    crate::icons::podbag(ui.p, at.cut_left(18.).center_v(18.), 1.);
                    at.cut_left(7.);
                }
                ui.label(at, &details, ui.style(), t.ink);
                r.y += 42.;
                let mut starts = engine.starts_with_sandbox;
                if checkbox(
                    ui,
                    key,
                    r.with_h(28.),
                    Some(&mut starts),
                    w.t("containers.starts"),
                    true,
                ) {
                    self.session.inside.act(id, Act::StartWithSandbox(starts));
                }
                r.y += 34.;
                self.row_error(ui, r, id, "@engine");
            }
            _ => {}
        }
    }
}

fn notice(ui: &mut Ui, r: &mut Rect, label: &str) {
    ui.label(r.with_h(38.), label, ui.style(), ui.theme.muted);
    r.y += 38.;
}

fn remove_row(
    ui: &mut Ui,
    r: &mut Rect,
    w: Words,
    id: Id,
    name: &str,
    detail: &str,
    users: &[String],
) -> bool {
    let mut row = r.with_h(46.);
    r.y += 46.;
    ui.p.fill(row.with_h(1.), ui.theme.line);
    let delete = w.of(label::DELETE);
    let width = look::button_width(ui, delete);
    let at = row.cut_right(width).center_v(28.);
    row.cut_right(10.);
    let who = if users.is_empty() {
        w.t("cimages.unused").to_owned()
    } else {
        w.fill("cimages.used_by", &[("names", &users.join(", "))])
    };
    ui.label(
        row.cut_right(row.w * 0.46),
        &who,
        ui.style(),
        ui.theme.muted,
    );
    pair(ui, row, name, detail);
    look::button(ui, id, at, delete, Kind::Soft, users.is_empty())
}
