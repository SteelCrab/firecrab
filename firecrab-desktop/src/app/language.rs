use podbag_ui::ui::Ui;
use podbag_ui::widgets::dialog::dialog;
use podbag_ui::{Id, Rect};

use super::{Desktop, Dialog, title};
use crate::icons::Icon;
use crate::lang::Choice;
use crate::look::{self, Kind};
use crate::words::{Words, label};

impl Desktop {
    pub(super) fn language_dialog(&mut self, ui: &mut Ui) -> Option<Dialog> {
        let w = self.words;
        let current = self.hints.store().language();
        let mut chosen = None;
        let mut close = false;
        let escape = dialog(ui, Id::of("language-dialog"), 440., |ui, r| {
            let top = title(ui, r, &w.language_title());
            let mut y = r.y + top;
            let mut pick = |ui: &mut Ui, choice: Choice, at: Rect, name: &str| {
                let id = Id::of(("language", choice.tag()));
                let selected = choice == current;
                let kind = if selected { Kind::Soft } else { Kind::Quiet };
                if look::button(ui, id, at, name, kind, true) {
                    chosen = Some(choice);
                }
                if selected {
                    ui.p.icon(
                        Icon::Check.id(),
                        at.pad(8., 0.).cut_right(14.).center_v(14.),
                        ui.theme.ink,
                    );
                }
            };
            pick(
                ui,
                Choice::System,
                Rect::new(r.x, y, r.w, 30.),
                &w.system_now(),
            );
            y += 36.;
            let width = (r.w - 8.) / 2.;
            let mut rows = 0;
            for (i, lang) in crate::lang::Lang::available().enumerate() {
                let x = r.x + (i % 2) as f32 * (width + 8.);
                let at = Rect::new(x, y + (i / 2) as f32 * 32., width, 30.);
                pick(ui, Choice::Lang(lang), at, lang.name());
                rows = i / 2 + 1;
            }
            y += rows as f32 * 32. + 8.;
            let text = w.of(label::CLOSE);
            let width = look::button_width(ui, text);
            let at = Rect::new(r.right() - width, y, width, 30.);
            close = look::button(ui, Id::of("language-close"), at, text, Kind::Soft, true);
            y + 30. - r.y
        });
        if let Some(choice) = chosen {
            self.hints.store_mut().set_language(choice);
            self.words = Words {
                lang: choice.lang(),
            };
            self.session.set_words(self.words);
            self.commands.set_words(self.words);
            if let (Some(player), Some(form)) =
                (&mut self.commands.player, &self.session.commands.form)
            {
                player.language(&form.command, self.words);
            }
            #[cfg(target_os = "macos")]
            crate::macos::language(self.words);
            self.show_tray();
            ui.repaint();
        }
        (!escape && !close).then_some(Dialog::Language)
    }
}
