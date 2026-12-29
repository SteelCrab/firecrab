use super::*;
use podbag_ui::widgets::checkbox::checkbox;
use zeroize::Zeroize;

pub(super) struct Editor {
    change: Change,
    name: TextInput,
    public: TextInput,
    pass: TextInput,
    repeat: TextInput,
    pending: bool,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.pass.edit.content.zeroize();
        self.repeat.edit.content.zeroize();
    }
}

impl Editor {
    pub(super) fn new(mode: Op, target: &str, name: &str, w: Words) -> Self {
        let mut field = inside::input(Id::of("ssh-name-edit"), w.t("field.name"));
        field.set_content(name);
        field.select_all();
        Self {
            change: Change::new(mode, target),
            name: field,
            public: inside::input(Id::of("ssh-line"), "ssh-ed25519 AAAA…"),
            pass: inside::input(Id::of("ssh-pass"), w.t("ssh.optional")),
            repeat: inside::input(Id::of("ssh-repeat"), ""),
            pending: false,
        }
    }
}

fn field(ui: &mut Ui, r: &mut Rect, name: &str, width: f32) -> Rect {
    let mut line = r.cut_top(37.).center_v(30.);
    cell(ui, line.cut_left(width), name, ui.theme.muted);
    line
}

impl Desktop {
    pub(super) fn ssh_edit(&mut self, ui: &mut Ui, mode: Op, target: &str, name: &str) {
        let edit = Editor::new(mode, target, name, self.words);
        self.session.ssh.error = None;
        self.ssh.picking = None;
        if !mode.remote() && mode != Op::Rename {
            self.ssh.scroll.to_top();
        }
        ui.focus(Some(edit.name.id));
        self.ssh.edit = Some(edit);
        ui.repaint();
    }

    fn ssh_pick(&mut self, ui: &mut Ui) {
        let (tx, rx) = std::sync::mpsc::channel();
        let title = self.words.t("ssh.import");
        self.ssh.picking = Some(rx);
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .set_title(title)
                .set_directory(crate::folders::typed("~/.ssh"))
                .pick_file();
            let _ = tx.send(file.and_then(|p| p.into_os_string().into_string().ok()));
        });
        ui.repaint();
    }

    pub(super) fn ssh_updates(&mut self, ui: &mut Ui) {
        if let Some(rx) = &self.ssh.picking {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.wake_at(Instant::now() + Duration::from_millis(80))
                }
                result => {
                    if let Some(edit) = &mut self.ssh.edit
                        && let Ok(Some(path)) = result
                    {
                        edit.change.file = path;
                        if edit.change.mode == Op::Import && edit.name.content().is_empty() {
                            let mut preview = Change::new(Op::Suggest, "");
                            preview.file = edit.change.file.clone();
                            edit.pending = self.session.ssh_act(preview.action());
                        }
                    }
                    self.ssh.picking = None;
                }
            }
        }
        if let Some(edit) = &mut self.ssh.edit
            && edit.pending
            && self.session.ssh.busy.is_none()
        {
            edit.pending = false;
            if self.session.ssh.error.is_some() {
                return;
            }
            if let Some(name) = &self.session.ssh.data.suggested {
                edit.name.set_content(name);
                edit.name.select_all();
                ui.focus(Some(edit.name.id));
            } else if edit.change.mode == Op::Inspect && self.session.ssh.data.inspected.is_some() {
                let mut change = edit.change.clone();
                change.mode = Op::Connect;
                self.dialog = Some(Dialog::Ssh(Box::new(change)));
            } else {
                self.ssh.edit = None;
                if let Some(id) = &self.session.ssh.data.id {
                    self.ssh.flash = Some((id.clone(), Instant::now() + Duration::from_secs(2)));
                    if let Some(key) = self.session.ssh.data.keys.iter().find(|k| k.id == *id) {
                        ui.focus_visibly(Id::of(("ssh-key", &key.path)));
                    }
                }
            }
            ui.repaint();
        }
    }

    pub(super) fn ssh_add_menu(
        &mut self,
        ui: &mut Ui,
        at: Rect,
        vm: Option<&Sandbox>,
        label: &str,
    ) {
        let w = self.words;
        let target = vm.map_or("", |v| v.id.as_str());
        let id = if vm.is_some() {
            Id::of(("ssh-make", target))
        } else {
            Id::of("ssh-new")
        };
        let free = self.session.ssh.busy.is_none();
        let kind = if vm.is_none() && self.ssh.edit.is_none() {
            Kind::Strong
        } else {
            Kind::Soft
        };
        if look::button(ui, id, at, label, kind, free) {
            self.menu = Default::default();
            ui.focus(Some(id));
            ui.open_popup((!ui.popup_open(id)).then_some(id));
            return;
        }
        let file = Id::of(("ssh-import", target));
        let paste = Id::of("ssh-paste");
        let new = Id::of(("ssh-create", target));
        let mut entries = vec![Entry::new(file, w.t("ssh.import"), free)];
        if vm.is_none() {
            entries.push(Entry::new(paste, w.t("ssh.paste_key"), free));
        }
        entries.push(Entry {
            line_above: vm.is_none(),
            ..Entry::new(new, w.t("ssh.new"), free)
        });
        if let Some(choice) = look::popup(ui, id, at, &entries, self.appearance, &mut self.menu) {
            let mode = match (vm.is_some(), choice == file, choice == paste) {
                (true, true, _) => Op::Inspect,
                (true, false, _) => Op::Generate,
                (false, true, _) => Op::Import,
                (_, _, true) => Op::Paste,
                _ => Op::Create,
            };
            self.ssh_edit(ui, mode, target, vm.map_or("", |v| &v.name));
            if choice == file {
                self.ssh_pick(ui);
            }
        }
    }

    pub(super) fn ssh_key_menu(&mut self, ui: &mut Ui, at: Rect, key: &keys::Key) {
        let w = self.words;
        let path = &key.path;
        let free = self.session.ssh.busy.is_none();
        let rename = Id::of(("ssh-rename", path));
        let public = Id::of(("ssh-local-copy", path));
        let scope = Id::of(("ssh-scope", path));
        let forget = Id::of(("ssh-forget", path));
        let entries = [
            Entry::new(rename, w.t("ssh.rename"), free),
            Entry::new(public, w.t("ssh.copy_public"), free && key.public.is_some()),
            Entry::new(scope, w.t("ssh.scope"), free && key.usable()),
            Entry {
                line_above: true,
                ..Entry::new(forget, w.t("ssh.forget"), free)
            },
        ];
        let chosen = look::menu(
            ui,
            Id::of(("ssh-key-more", path)),
            at,
            (Icon::More, w.t("word.more")),
            &entries,
            self.appearance,
            &mut self.menu,
        );
        if chosen == Some(rename) {
            self.ssh_edit(ui, Op::Rename, path, &key.name);
        } else if chosen == Some(public) {
            if let Some(line) = &key.public {
                self.copy_ssh(ui, line.clone())
            }
        } else if chosen == Some(scope) {
            let mut change = Change::new(Op::Scope, path);
            change.all = key.sandboxes.is_none();
            change.sandboxes = key.sandboxes.clone().unwrap_or_default();
            self.ssh.scope_scroll.to_top();
            self.dialog = Some(Dialog::Ssh(Box::new(change)));
        } else if chosen == Some(forget) {
            self.session.ssh_act(Change::new(Op::Forget, path).action());
        }
        if chosen.is_some() {
            ui.repaint();
        }
    }

    pub(super) fn ssh_rename(&mut self, ui: &mut Ui, r: Rect, target: &str) -> bool {
        let Some(edit) = &mut self.ssh.edit else {
            return false;
        };
        if !matches!(edit.change.mode, Op::Rename | Op::Label) || edit.change.target != target {
            return false;
        }
        let id = edit.name.id;
        let save = ui.key_for(id, NamedKey::Enter);
        if ui.key_for(id, NamedKey::Escape) {
            self.ssh.edit = None;
            self.session.ssh.error = None;
            return false;
        }
        text_field(ui, &mut edit.name, r.center_v(28.), None, !edit.pending);
        if save {
            edit.change.name = edit.name.content().to_owned();
            edit.pending = self.session.ssh_act(edit.change.clone().action());
            ui.repaint();
        }
        true
    }

    pub(super) fn ssh_form(&mut self, ui: &mut Ui, at: &mut Rect, vm: Option<&String>) {
        let Some(edit) = &mut self.ssh.edit else {
            return;
        };
        let mode = edit.change.mode;
        if matches!(mode, Op::Rename | Op::Label)
            || vm.map_or("", String::as_str) != edit.change.target
        {
            return;
        }
        let w = self.words;
        let free = !edit.pending && self.session.ssh.busy.is_none();
        let repeat = mode.creates() && !edit.pass.content().is_empty();
        let mismatch = repeat && edit.pass.content() != edit.repeat.content();
        let too_long = repeat && edit.pass.content().len() > 1023;
        let issue = if too_long {
            Some("ssh.pass_limit")
        } else if mismatch {
            Some("ssh.mismatch")
        } else {
            self.session.ssh.issue(edit.change.id())
        };
        let replace = vm.is_some_and(|id| self.session.ssh.github(id).is_some());
        let fields = if mode.creates() {
            4 + usize::from(repeat)
        } else {
            2
        };
        let h = 92. + fields as f32 * 37. + if issue.is_some() { 38. } else { 0. };
        let box_at = at.cut_top(h + 12.).with_h(h);
        ui.p.bordered(box_at, 10., ui.theme.surface, 1., ui.theme.line);
        let mut r = box_at.pad(15., 10.);
        let mut header = r.cut_top(30.);
        let mut pick = false;
        if replace {
            let alternate = w.t(if mode == Op::Generate {
                "ssh.import"
            } else {
                "ssh.new"
            });
            let width = look::button_width(ui, alternate);
            if look::button(
                ui,
                Id::of("ssh-other"),
                header.cut_right(width),
                alternate,
                Kind::Quiet,
                free,
            ) {
                edit.change.mode = if mode == Op::Generate {
                    Op::Inspect
                } else {
                    Op::Generate
                };
                pick = edit.change.mode == Op::Inspect;
                ui.repaint();
            }
        }
        let title = if mode.remote() {
            format!("{} · GitHub", w.t(mode.title()))
        } else {
            w.t(mode.title()).to_owned()
        };
        cell(ui, header, &title, ui.theme.ink);
        let width = (r.w * 0.31).clamp(84., 152.);
        let name = field(ui, &mut r, w.t("field.name"), width);
        if text_field(ui, &mut edit.name, name, None, free) {
            self.session.ssh.error = None;
        }
        edit.change.name = edit.name.content().to_owned();
        if mode.file() {
            let mut row = field(ui, &mut r, w.t("scene.ctl.file"), width);
            let choose = w.t("word.choose");
            let size = look::button_width(ui, choose);
            pick |= look::button(
                ui,
                Id::of("ssh-pick"),
                row.cut_right(size),
                choose,
                Kind::Soft,
                free && self.ssh.picking.is_none(),
            );
            let file = std::path::Path::new(&edit.change.file)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            cell(ui, row, file, ui.theme.ink);
            hint(ui, Id::of("ssh-path"), row, &edit.change.file);
        } else if mode == Op::Paste {
            let line = field(ui, &mut r, w.t("ssh.public"), width);
            text_field(ui, &mut edit.public, line, None, free);
            ui.tooltip(edit.public.id, line, w.t("ssh.agent"));
            edit.change.public = edit.public.content().into();
        } else {
            let mut row = field(ui, &mut r, w.t("ssh.type"), width);
            for (rsa, label) in [(false, "Ed25519"), (true, "RSA 4096")] {
                let width = look::button_width(ui, label);
                let kind = if rsa == edit.change.rsa {
                    Kind::Soft
                } else {
                    Kind::Quiet
                };
                if look::button(
                    ui,
                    Id::of(("ssh-type", rsa)),
                    row.cut_left(width),
                    label,
                    kind,
                    free,
                ) {
                    edit.change.rsa = rsa;
                }
            }
            let line = field(ui, &mut r, w.t("ssh.pass"), width);
            chat::question::private_field(ui, &mut edit.pass, line);
            if repeat {
                let line = field(ui, &mut r, w.t("ssh.repeat"), width);
                chat::question::private_field(ui, &mut edit.repeat, line);
            }
            let path = field(ui, &mut r, w.t("ssh.where"), width);
            let value = if vm.is_some() {
                self.session
                    .ssh
                    .data
                    .sandboxes
                    .iter()
                    .find(|v| v.id == edit.change.target)
                    .map(|v| v.name.clone())
                    .unwrap_or_default()
            } else {
                format!("~/.ssh/{}", keys::new_key_file(&edit.change.name))
            };
            cell(ui, path, &value, ui.theme.muted);
        }
        if let Some(issue) = issue {
            text(ui, &mut r, w.t(issue), ui.theme.red);
        }
        let mut actions = box_at.pad(15., 10.).cut_bottom(30.);
        let submit = w.t(mode.save());
        let cancel = w.t("word.cancel");
        let width = look::button_width(ui, submit);
        let button = actions.cut_right(width);
        let enabled = free
            && !too_long
            && !mismatch
            && (mode == Op::Import || !edit.change.name.trim().is_empty())
            && (!mode.file() || !edit.change.file.is_empty())
            && (mode != Op::Paste || !edit.change.public.is_empty());
        let save = look::button(
            ui,
            Id::of("ssh-submit"),
            button,
            submit,
            Kind::Strong,
            enabled,
        );
        actions.cut_right(6.);
        let width = look::button_width(ui, cancel);
        if look::button(
            ui,
            Id::of("ssh-cancel"),
            actions.cut_right(width),
            cancel,
            Kind::Soft,
            free,
        ) || free && ui.key_pressed(NamedKey::Escape).is_some()
        {
            self.ssh.edit = None;
            self.ssh.picking = None;
            self.session.ssh.error = None;
        } else if save {
            let mut change = edit.change.clone();
            if mode.creates() {
                change.passphrase = edit.pass.content().into();
            }
            if replace && mode == Op::Generate {
                self.dialog = Some(Dialog::Ssh(Box::new(change)));
            } else {
                edit.pending = self.session.ssh_act(change.action());
            }
            ui.repaint();
        } else if pick {
            self.ssh_pick(ui);
        }
    }

    pub(in crate::app) fn ssh_dialog(
        &mut self,
        ui: &mut Ui,
        mut change: Box<Change>,
    ) -> Option<Dialog> {
        let w = self.words;
        let mut answer = (false, false);
        let boxes = self.session.ssh.data.sandboxes.clone();
        let vm = boxes.iter().find(|v| v.id == change.target);
        let copy = change.mode == Op::Connect && !change.confirmed;
        let scope = change.mode == Op::Scope;
        let title_text = if scope {
            w.t("ssh.scope").to_owned()
        } else {
            w.fill(
                if copy {
                    "ssh.copy_title"
                } else {
                    "ssh.replace_title"
                },
                &[("name", &vm?.name)],
            )
        };
        let escape = dialog(
            ui,
            Id::of("ssh-confirm"),
            440_f32.min(ui.bounds().w - 32.),
            |ui, r| {
                let mut at = r;
                at.y += title(ui, r, &title_text);
                let mut enabled = true;
                let label = if scope {
                    if checkbox(
                        ui,
                        Id::of("ssh-all"),
                        at.cut_top(34.),
                        Some(&mut change.all),
                        w.t("ssh.future"),
                        true,
                    ) && change.all
                    {
                        change.sandboxes.clear();
                    }
                    let list = at.cut_top((boxes.len() as f32 * 36.).min(ui.bounds().h * 0.52));
                    let mut scroll = std::mem::take(&mut self.ssh.scope_scroll);
                    scroll_view(
                        ui,
                        Id::of("ssh-options"),
                        list,
                        &mut scroll,
                        |ui, mut area| {
                            for v in &boxes {
                                let mut line = area.cut_top(36.);
                                if let Some(vm) = self.session.vm(&v.id) {
                                    self.sandbox_logo(ui, line.cut_left(34.).center(24., 24.), vm);
                                }
                                let mut selected = change.sandboxes.contains(&v.id);
                                if checkbox(
                                    ui,
                                    Id::of(("ssh-use", &v.id)),
                                    line,
                                    Some(&mut selected),
                                    &v.name,
                                    true,
                                ) {
                                    change.all = false;
                                    change.sandboxes.retain(|id| id != &v.id);
                                    if selected {
                                        change.sandboxes.push(v.id.clone());
                                    }
                                }
                            }
                            boxes.len() as f32 * 36.
                        },
                    );
                    self.ssh.scope_scroll = scroll;
                    enabled = change.all || !change.sandboxes.is_empty();
                    "edit.save"
                } else if copy {
                    text(ui, &mut at, w.t("ssh.copy_warning"), ui.theme.ink);
                    if self.session.ssh.data.inspected == Some(true) {
                        text(ui, &mut at, w.t("ssh.each_time"), ui.theme.muted);
                    }
                    "word.copy"
                } else {
                    "word.change"
                };
                at.y += 10.;
                answer = self.confirm(ui, r, at.y, w.t(label), Kind::Strong, enabled);
                at.y - r.y + 34.
            },
        );
        if escape || answer.1 {
            return None;
        }
        if !answer.0 {
            return Some(Dialog::Ssh(change));
        }
        if copy {
            change.confirmed = true;
            if self.session.ssh.github(&change.target).is_some() {
                return Some(Dialog::Ssh(change));
            }
        } else if !scope {
            change.replace = true;
        }
        let submitted = self.session.ssh_act(Act::Edit(change));
        if !scope && let Some(edit) = &mut self.ssh.edit {
            edit.pending = submitted;
        }
        None
    }
}
