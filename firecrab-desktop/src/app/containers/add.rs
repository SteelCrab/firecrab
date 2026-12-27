use super::*;
use std::collections::HashMap;

pub(in crate::app) struct Add {
    pub vm: String,
    choose: bool,
    draft: Draft,
    image: TextInput,
    picker: images::Picker,
    rows: Vec<crate::images::Suggestion>,
    edit: bool,
    inputs: HashMap<Id, TextInput>,
    scroll: ScrollState,
}

impl Desktop {
    pub(in crate::app) fn open_add(&mut self, ui: &mut Ui, vm: Option<&str>, image: &str) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        if vm.is_some_and(|id| self.session.inside.needs_update(id)) {
            return;
        }
        let on = |v: &&Vm| v.state == VmState::Running && !self.session.inside.needs_update(&v.id);
        let Some(first) = snapshot.vms.iter().find(on) else {
            return;
        };
        let wanted = vm.or(self.nav.filter()).or(self.guest.last.as_deref());
        let selected = snapshot
            .vms
            .iter()
            .filter(on)
            .find(|v| Some(v.id.as_str()) == wanted)
            .unwrap_or(first);
        let id = Id::of("container-image");
        let mut field = input(id, self.words.t("containers.find"));
        field.set_content(image);
        let mut draft = self.session.inside.draft(&selected.id);
        draft.typed(image);
        self.dialog = Some(Dialog::Add(Box::new(Add {
            vm: selected.id.clone(),
            choose: vm.is_none() && snapshot.vms.iter().filter(on).count() > 1,
            draft,
            image: field,
            picker: images::Picker::default(),
            rows: Vec::new(),
            edit: false,
            inputs: HashMap::new(),
            scroll: ScrollState::default(),
        })));
        ui.open_popup(None);
        ui.focus(Some(id));
    }

    pub(in crate::app) fn add_dialog(&mut self, ui: &mut Ui, mut add: Box<Add>) -> Option<Dialog> {
        let w = self.words;
        let t = ui.theme;
        let mut yes = false;
        let mut cancel = false;
        let escape = dialog(ui, Id::of("container-add"), 528., |ui, r| {
            let mut y = r.y + title(ui, r, w.t("containers.label"));
            if add.choose
                && let Some(s) = self.session.snapshot()
            {
                let vms: Vec<_> = s
                    .vms
                    .iter()
                    .filter(|vm| {
                        vm.state == VmState::Running && !self.session.inside.needs_update(&vm.id)
                    })
                    .collect();
                let choices: Vec<_> = vms.iter().map(|vm| Item::Option(&vm.name)).collect();
                let selected = vms.iter().position(|vm| vm.id == add.vm).unwrap_or(0);
                if let Some(i) = select(
                    ui,
                    Id::of("container-vm"),
                    Rect::new(r.x, y, r.w, 30.),
                    &choices,
                    selected,
                    true,
                ) {
                    add.vm = vms[i].id.clone();
                    add.draft = self.session.inside.draft(&add.vm);
                    add.draft.typed(add.image.content());
                    add.rows = add.draft.suggestions();
                    add.inputs.clear();
                }
                y += 40.;
            }
            let at = Rect::new(r.x, y, r.w, 32.);
            if text_field(ui, &mut add.image, at, Some(Icon::Search.id()), true) {
                add.draft.typed(add.image.content());
                add.rows = add.draft.suggestions();
                add.picker.changed(add.image.content());
                add.inputs.clear();
            }
            let room = ui.bounds().h - (y - r.y) - 250. - if add.edit { 84. } else { 0. };
            y += add.picker.reserve(add.rows.len(), room);
            if let Some(i) = add.picker.rows(ui, &add.image, at, &add.rows, w, true) {
                add.image.set_content(&add.rows[i].value);
            }
            let preview = add.picker.highlighted().and_then(|i| add.rows.get(i));
            let image = preview.map_or(add.image.content(), |row| row.value.as_str());
            if add.draft.image() != image {
                add.draft.typed(image);
                add.inputs.clear();
            }
            y += 46.;
            let summary = add.draft.summed();
            let mut tools = Tools {
                right: r.right(),
                middle: y + 14.,
            };
            if tools.button(
                ui,
                Id::of("container-change"),
                w.t("word.change"),
                Kind::Quiet,
                true,
            ) {
                if add.picker.dismiss() {
                    add.image.set_content(add.draft.image());
                }
                add.edit = !add.edit;
            }
            y += ui
                .paragraph(
                    r.x,
                    y + 4.,
                    tools.right - r.x,
                    &summary,
                    ui.style().with_size(12.5),
                    t.ink2,
                )
                .max(24.)
                + 12.;
            if add.edit {
                let mut scroll = std::mem::take(&mut add.scroll);
                let count =
                    3 + add.draft.fields().ports.len() * 2 + add.draft.fields().environment.len();
                let h = (count as f32 * 38. + 36.).min((ui.bounds().h - (y - r.y) - 170.).max(76.));
                scroll_view(
                    ui,
                    Id::of("container-options"),
                    Rect::new(r.x, y, r.w, h),
                    &mut scroll,
                    |ui, at| add.fields(ui, at, w),
                );
                y += h + 8.;
                add.scroll = scroll;
            }
            let problems = add.draft.problems();
            if !add.image.content().is_empty()
                && let Some(problem) = problems.first()
            {
                y += ui.paragraph(r.x, y, r.w, problem, ui.style(), t.red) + 8.;
            }
            let ok = problems.is_empty()
                && self.session.vm(&add.vm).is_some_and(|v| {
                    v.state == VmState::Running && !self.session.inside.needs_update(&v.id)
                });
            (yes, cancel) = self.confirm(ui, r, y, w.t("containers.run"), Kind::Strong, ok);
            if ok && ui.key_for(add.image.id, NamedKey::Enter) {
                yes = true;
            }
            y + 32. - r.y
        });
        if escape || cancel {
            return None;
        }
        if !yes {
            return Some(Dialog::Add(add));
        }
        match add.draft.finish() {
            Ok(act) => {
                self.guest.last = Some(add.vm.clone());
                self.session.inside.act(&add.vm, act);
                if matches!(self.nav.page(), Page::Containers(_)) {
                    self.nav.containers(crate::nav::Tab::Containers);
                    if self.nav.filter().is_some() {
                        self.nav.narrow_to(Some(&add.vm));
                    }
                } else {
                    self.nav.show(&add.vm, Section::Containers);
                }
            }
            Err(messages) => {
                for message in messages {
                    self.messages.push(message, true);
                }
            }
        }
        ui.focus(None);
        ui.repaint();
        None
    }
}

impl Add {
    fn fields(&mut self, ui: &mut Ui, at: Rect, w: Words) -> f32 {
        let mut y = at.y;
        let fields = self.draft.fields_mut();
        let mut field = |ui: &mut Ui, key: Text, index: usize, value: &str| {
            let mut row = Rect::new(at.x, y, at.w - 12., 30.);
            y += 38.;
            ui.label(row.cut_left(132.), w.t(key), ui.style(), ui.theme.ink2);
            let id = Id::of((key, index));
            let entry = self.inputs.entry(id).or_insert_with(|| {
                let mut field = input(id, "");
                field.set_content(value);
                field
            });
            text_field(ui, entry, row, None, true);
            entry.content().to_owned()
        };
        fields.name = field(ui, "field.name", 0, &fields.name);
        for (i, port) in fields.ports.iter_mut().enumerate() {
            port.inside = field(ui, "containers.inside", i, &port.inside.to_string())
                .parse()
                .unwrap_or(0);
            port.outside = field(ui, "containers.outside", i, &port.outside.to_string())
                .parse()
                .unwrap_or(0);
        }
        let memory = fields.memory_mib.map(|n| n.to_string()).unwrap_or_default();
        fields.memory_mib = field(ui, "containers.memory", 0, &memory).parse().ok();
        let path = field(
            ui,
            "containers.data",
            0,
            fields.data_at.as_deref().unwrap_or_default(),
        );
        fields.data_at = (!path.is_empty()).then_some(path);
        for (i, (name, value)) in fields.environment.iter_mut().enumerate() {
            let mut row = Rect::new(at.x, y, at.w - 12., 30.);
            let id = Id::of(("variable", i));
            let key = self
                .inputs
                .entry(id)
                .or_insert_with(|| input(id, w.t("containers.variable")));
            if text_field(ui, key, row.cut_left(row.w * 0.46), None, true) {
                *name = key.content().to_owned();
            }
            row.cut_left(8.);
            let action = if value.is_empty() {
                "containers.paste"
            } else {
                "containers.replace"
            };
            if look::button(ui, id.with("value"), row, w.t(action), Kind::Soft, true)
                && let Some(text) = ui.p.clipboard().read()
            {
                *value = text;
            }
            y += 38.;
        }
        let label = w.t("containers.add_variable");
        let width = look::button_width(ui, label);
        if look::button(
            ui,
            Id::of("variable-add"),
            Rect::new(at.x, y, width, 28.),
            label,
            Kind::Soft,
            true,
        ) {
            fields.environment.push(Default::default());
        }
        y + 36. - at.y
    }
}
