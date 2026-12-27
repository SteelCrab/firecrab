use super::*;

fn action(view: &View, preview: bool) -> Option<Text> {
    Some(match view {
        View::Preparing(_) => "ai.stop",
        View::Missing(Need::Packages(_)) if !preview => "screen.preview",
        View::Missing(Need::Program | Need::Packages(_) | Need::Tight(_)) => "screen.setup",
        View::Missing(Need::Repair) => "guest.repair",
        View::Missing(Need::Space { .. }) => "sidebar.linux_images",
        View::Off => "ai.screen.start",
        View::Lost => "ai.help.reconnect",
        View::Failed(_) => "word.try_again",
        _ => return None,
    })
}

impl Screen {
    pub(super) fn status(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        state: &View,
        r: &mut Rect,
        w: Words,
    ) {
        let vm = &self.vm;
        let show = matches!(
            state,
            View::Lost | View::Missing(Need::Packages(_) | Need::Tight(_) | Need::Program)
        );
        if show {
            if !self.still {
                let frame = if matches!(state, View::Lost) {
                    screens.last_picture(vm)
                } else {
                    let mut example = Screens::sample();
                    example.language(w);
                    match example.view(vm) {
                        View::On { picture, .. } => Some(picture),
                        _ => None,
                    }
                };
                self.device = Device::default();
                if let Some(mut picture) = frame {
                    for pixel in Arc::make_mut(&mut picture.bgrx).as_chunks_mut::<4>().0 {
                        let grey =
                            (u16::from(pixel[0]) + u16::from(pixel[1]) * 2 + u16::from(pixel[2]))
                                / 4;
                        pixel[..3].fill(grey as u8);
                    }
                    self.device.upload(&picture, ui.now()).ok();
                }
                self.still = true;
            }
            if let Some((width, height)) = self.device.size() {
                let area = fit(*r, r.h * 0.50, width, height);
                self.device.paint(ui, area);
                r.cut_top(area.h + 12.);
            }
        } else {
            self.device = Device::default();
            self.still = false;
        }
        if let Some(message) = screens.message(vm, state, w) {
            let mut at = *r;
            if matches!(state, View::Preparing(_)) {
                work::spinner(ui, at.cut_left(24.).with_h(19.));
            }
            let height = look::paragraph(
                ui,
                (at.x, at.y),
                at.w,
                &message,
                ui.style().line_height(19.),
                ui.theme.ink,
            );
            r.cut_top(height + 8.);
        }
        if let Some((key, until)) = self.problem
            && until > ui.now()
        {
            note(ui, r, w.t(key));
        }
        if let Some((title, stamp)) = screens.last_title(vm) {
            let at = time::OffsetDateTime::from(stamp);
            let time = format!("{} {:02}:{:02} UTC", at.date(), at.hour(), at.minute());
            note(
                ui,
                r,
                if title.is_empty() {
                    time
                } else {
                    format!("{title} · {time}")
                }
                .as_str(),
            );
        }
        let id = frame_id(vm);
        let recheck = matches!(state, View::Missing(need) if !matches!(need, Need::Architecture | Need::NotInThisBuild));
        for key in action(state, screens.has_preview(vm))
            .into_iter()
            .chain(recheck.then_some("screen.recheck"))
        {
            let label = w.t(key);
            let width = look::button_width(ui, label);
            if look::button(
                ui,
                id.with(key),
                r.cut_top(34.).with_h(28.).with_w(width),
                label,
                Kind::Soft,
                true,
            ) {
                let accepted = match key {
                    "screen.preview" => screens.preview(vm),
                    "screen.setup" => screens.prepare(vm),
                    "word.try_again" | "screen.recheck" => screens.check(vm),
                    "ai.stop" => {
                        screens.stop_setup(vm);
                        true
                    }
                    "guest.repair" => {
                        self.repair = true;
                        true
                    }
                    "sidebar.linux_images" => {
                        self.images = true;
                        true
                    }
                    _ => {
                        screens.look(vm, true);
                        self.watched = true;
                        self.painted = true;
                        true
                    }
                };
                if !accepted {
                    let key = screens.problem(vm).unwrap_or("screen.check_busy");
                    self.error(ui, key);
                    ui.repaint();
                    return;
                }
                self.problem = None;
                self.details = false;
                ui.repaint();
            }
        }
        if matches!(state, View::Failed(_))
            && let Some(detail) = screens.diagnostic(vm)
        {
            let mut line = r.cut_top(32.);
            if chat::right(
                ui,
                &mut line,
                id.with("details"),
                w.t("word.more"),
                Kind::Quiet,
                true,
            ) {
                self.details = !self.details;
                ui.repaint();
            }
            if self.details {
                if chat::right(
                    ui,
                    &mut line,
                    id.with("copy"),
                    w.t("word.copy"),
                    Kind::Soft,
                    true,
                ) {
                    ui.p.clipboard().write(detail.clone());
                }
                let box_area = r.cut_top((r.h - 44.).clamp(40., 128.));
                scroll_view(
                    ui,
                    id.with("diagnostic"),
                    box_area,
                    &mut self.diagnostic,
                    |ui, row| {
                        selectable_text(
                            ui,
                            id.with("reason"),
                            Point::new(row.x, row.y),
                            row.w,
                            &detail,
                            ui.style().mono(),
                            ui.theme.ink,
                        )
                    },
                );
            }
        }
    }
}

impl Desktop {
    pub(in crate::app) fn remove_screen(
        &mut self,
        ui: &mut Ui,
        vm: String,
        problem: Option<Text>,
    ) -> Option<Dialog> {
        let w = self.words;
        let name = &self.session.vm(&vm)?.name;
        let heading = w.fill("ai.screen.remove", &[("vm", &view::name(name, w))]);
        let mut answer = (false, false);
        let escape = dialog(ui, Id::of(("remove-screen", &vm)), 420., |ui, r| {
            let mut at = r;
            at.y += title(ui, r, &heading);
            note(ui, &mut at, w.t(screen::KEPT));
            note(ui, &mut at, w.t(screen::SIGNOUT));
            if let Some(key) = problem {
                note(ui, &mut at, w.t(key));
            }
            answer = self.confirm(ui, r, at.y + 6., w.t("screen.remove"), Kind::Danger, true);
            at.y - r.y + 40.
        });
        if answer.0 {
            let desk = self.session.ai.as_mut()?;
            if desk.screens.remove(&vm) {
                return None;
            }
            let key = desk.screens.problem(&vm).unwrap_or("screen.check_busy");
            return Some(Dialog::RemoveScreen(vm, Some(key)));
        }
        (!escape && !answer.1).then_some(Dialog::RemoveScreen(vm, problem))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_sizes_require_a_preview_and_unsupported_systems_have_no_install_action() {
        let packages = View::Missing(Need::Packages(screen::Sizes {
            download: 0,
            disk: 0,
        }));
        assert_eq!(action(&packages, false), Some("screen.preview"));
        assert_eq!(action(&packages, true), Some("screen.setup"));
        for need in [
            Need::Memory,
            Need::Init,
            Need::Unsupported,
            Need::Architecture,
            Need::NotInThisBuild,
        ] {
            assert_eq!(action(&View::Missing(need), false), None);
        }
        assert_eq!(
            action(&View::Missing(Need::Repair), false),
            Some("guest.repair")
        );
        assert_eq!(action(&View::Lost, false), Some("ai.help.reconnect"));
        assert_eq!(action(&View::Off, false), Some("ai.screen.start"));
        assert_eq!(
            action(&View::Preparing("screen.start"), false),
            Some("ai.stop")
        );
        assert_eq!(
            action(&View::Failed("screen.input_failed"), false),
            Some("word.try_again")
        );
    }
}
