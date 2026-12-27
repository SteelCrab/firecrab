//! Pictures for the guide. All coordinates are in a 340 by 300 panel.

use podbag_ui::ui::Ui;
use podbag_ui::{Color, Image, Rect, TextStyle, rgb, rgba};

use crate::create::{Size, UBUNTU};
use crate::distro::{Distro, Logo};
use crate::guide::Page;
use crate::icons::Icon;
use crate::look;
use crate::tips::Face;
use crate::words::{Words, label};

struct Panel {
    at: Rect,
    scale: f32,
    dark: bool,
}

pub(super) fn draw(
    ui: &mut Ui,
    at: Rect,
    page: Page,
    app: &super::Desktop,
    size: usize,
    dark: bool,
    folder: bool,
) {
    let panel = Panel {
        at,
        scale: at.w / 340.,
        dark,
    };
    ui.p.rounded(at, 14. * panel.scale, ui.theme.sunken);
    match page {
        Page::Welcome => panel.welcome(ui, app.logo),
        Page::Sandbox => panel.sandbox(ui, folder),
        Page::Size => panel.size(ui, app.words, Size::ALL[size]),
        Page::Places => panel.places(ui, app.words),
    }
}

impl Panel {
    fn rect(&self, [x, y, w, h]: [f32; 4]) -> Rect {
        let s = self.scale;
        Rect::new(self.at.x + x * s, self.at.y + y * s, w * s, h * s)
    }

    fn bar(&self, ui: &mut Ui, r: [f32; 4], radius: f32, ink: Color) {
        ui.p.rounded(self.rect(r), radius * self.scale, ink);
    }

    fn top(&self, ui: &mut Ui, r: [f32; 4], radius: f32, ink: Color) {
        let at = self.rect(r);
        let radius = radius * self.scale;
        ui.p.clip(at, |p| p.rounded(at.with_h(at.h + radius), radius, ink));
    }

    fn frame(&self, ui: &mut Ui, r: [f32; 4], radius: f32) {
        let edge = look::raised(self.dark).line;
        ui.p.bordered(
            self.rect(r),
            radius * self.scale,
            ui.theme.page,
            self.scale,
            edge,
        );
    }

    fn logo(&self, ui: &mut Ui, logo: Logo, [x, y, size]: [f32; 3], color: Color) {
        ui.p.icon(Icon::logo(logo), self.rect([x, y, size, size]), color);
    }

    fn text(&self, ui: &mut Ui, (x, y): (f32, f32), text: &str, style: TextStyle, ink: Color) {
        let at = self.rect([x, y, 0., 0.]);
        let layout = ui.text(text, style.with_size(style.size * self.scale));
        ui.p.draw_text(&layout, at.x, at.y - layout.baseline, ink);
    }

    fn welcome(&self, ui: &mut Ui, logo: Option<Image>) {
        let screen = look::screen(self.dark);
        if let Some(image) = logo {
            let at = self.rect([100., 36., 140., 140.]);
            // Images paint above the paper, so only show the part above the terminal.
            ui.p.clip(at.with_h(96. * self.scale), |p| p.image(image, at));
        }
        self.bar(ui, [36., 132., 268., 132.], 10., screen.page);
        let logos = [
            Logo::Ubuntu,
            Logo::Debian,
            Logo::Fedora,
            Logo::Rocky,
            Logo::Alpine,
        ];
        for (i, logo) in logos.into_iter().enumerate() {
            let color = Distro::of(logo.key()).color(true);
            self.logo(ui, logo, [60. + i as f32 * 49., 158., 24.], rgb(color));
        }
        self.bar(ui, [36., 211., 268., 1.], 0., screen.line);
        self.text(
            ui,
            (60., 242.),
            "dev:~$",
            TextStyle::new(13.).mono(),
            screen.ink,
        );
        self.bar(ui, [114., 230., 8., 16.], 0., screen.ink2);
    }

    fn sandbox(&self, ui: &mut Ui, folder: bool) {
        let t = ui.theme;
        let screen = look::screen(self.dark);
        let faint = look::faint(self.dark);
        let orange = rgb(Distro::of("ubuntu").color(true));
        self.frame(ui, [27., 31., 286., 238.], 10.);
        self.top(ui, [28., 32., 284., 28.], 10., t.sunken);
        self.top(ui, [36., 40., 58., 20.], 6., t.page);
        for (x, logo, name, ink) in [
            (44., Logo::Ubuntu, "dev", t.ink),
            (104., Logo::Debian, "legacy", t.muted),
            (160., Logo::Fedora, "web-test", t.muted),
        ] {
            let color = if logo == Logo::Debian {
                faint
            } else {
                rgb(Distro::of(logo.key()).color(self.dark))
            };
            self.logo(ui, logo, [x, 45., 10.], color);
            self.text(
                ui,
                (x + 15., 54.),
                name,
                TextStyle::new(9.5).weight(500),
                ink,
            );
        }
        self.bar(ui, [40., 72., 260., 122.], 7., screen.page);
        self.logo(ui, Logo::Ubuntu, [58., 92., 52.], orange);
        let facts = [(28., 58.), (18., 22.), (26., 30.), (24., 34.), (20., 66.)];
        for (i, (key, value)) in facts.into_iter().enumerate() {
            let y = 92. + 11. * i as f32;
            self.bar(ui, [130., y, key, 4.], 2., orange);
            self.bar(ui, [168., y, value, 4.], 2., screen.ink);
        }
        self.bar(ui, [40., 160., 260., 1.], 0., screen.line);
        self.text(
            ui,
            (58., 181.),
            "dev:~$",
            TextStyle::new(9.5).mono(),
            screen.ink,
        );
        self.bar(ui, [97., 173., 5., 10.], 0., screen.ink2);
        self.bar(ui, [196., 168., 34., 18.], 5., rgba(0xffffff, 0.12));
        self.bar(ui, [206., 176., 14., 3.], 1.5, screen.ink);
        self.bar(ui, [236., 168., 56., 18.], 5., screen.ink);
        self.bar(ui, [247., 176., 34., 3.], 1.5, screen.accent_ink);
        if !folder {
            return;
        }
        for (y, width) in [(206., 66.), (232., 84.)] {
            self.bar(ui, [40., y, 260., 1.], 0., t.line);
            ui.p.icon(
                Icon::Folder.id(),
                self.rect([40., y + 7., 12., 12.]),
                t.muted,
            );
            self.bar(ui, [59., y + 11., width, 4.], 2., t.ink2);
            self.bar(ui, [270., y + 11., 30., 4.], 2., faint);
        }
    }

    fn size(&self, ui: &mut Ui, words: Words, size: Size) {
        let screen = look::screen(self.dark);
        let orange = rgb(Distro::of("ubuntu").color(true));
        self.bar(ui, [26., 54., 288., 192.], 10., screen.page);
        self.logo(ui, Logo::Ubuntu, [48., 106., 88.], orange);
        self.text(
            ui,
            (164., 98.),
            "dev",
            TextStyle::new(16.).weight(600).mono(),
            screen.ink,
        );
        let facts = [
            (words.of(label::LINUX), UBUNTU.to_owned()),
            ("CPU", words.cpus(size.cpus())),
            (words.of(label::MEMORY), format!("{} GB", size.memory_gb())),
            (words.of(label::DISK), format!("{} GB", size.disk_gb())),
        ];
        let mono = TextStyle::new(12.5).mono();
        for (i, (name, value)) in facts.into_iter().enumerate() {
            let y = 130. + 25. * i as f32;
            self.text(ui, (164., y), name, mono, orange);
            self.text(ui, (222., y), &value, mono, screen.ink);
        }
    }

    fn places(&self, ui: &mut Ui, words: Words) {
        let t = ui.theme;
        let screen = look::screen(self.dark);
        let ubuntu = Distro::of("ubuntu");
        let orange = rgb(ubuntu.color(true));
        let faint = look::faint(self.dark);
        for y in [24., 204.] {
            self.frame(ui, [28., y, 112., 72.], 7.);
            self.top(ui, [29., y + 1., 110., 15.], 7., t.sunken);
            self.bar(ui, [34., y + 22., 101., 32.], 4., screen.page);
            self.logo(ui, Logo::Ubuntu, [40., y + 28., 18.], orange);
            for (i, width) in [22., 40., 30.].into_iter().enumerate() {
                self.bar(
                    ui,
                    [66., y + 29. + i as f32 * 6., width, 2.5],
                    1.2,
                    screen.ink,
                );
            }
            self.bar(ui, [34., y + 60., 40., 2.5], 1.2, faint);
        }
        self.top(ui, [34., 30., 26., 10.], 3., t.page);
        self.logo(
            ui,
            Logo::Ubuntu,
            [38., 32., 6.],
            rgb(ubuntu.color(self.dark)),
        );
        self.bar(ui, [47., 34., 9., 2.5], 1.2, t.ink2);
        self.bar(ui, [66., 34., 16., 2.5], 1.2, faint);
        self.bar(ui, [50., 209., 68., 7.], 3.5, t.page);
        self.bar(ui, [55., 211.5, 30., 2.2], 1.1, faint);

        self.bar(ui, [28., 114., 112., 72.], 7., screen.page);
        for x in [36., 43., 50.] {
            self.bar(ui, [x, 121., 4., 4.], 2., rgba(0xffffff, 0.22));
        }
        self.logo(ui, Logo::Ubuntu, [38., 136., 24.], orange);
        for (y, width) in [(137., 20.), (144., 44.), (151., 34.)] {
            self.bar(ui, [72., y, width, 2.5], 1.2, screen.ink);
        }
        self.text(ui, (38., 175.), "$", TextStyle::new(9.).mono(), screen.ink2);
        self.bar(ui, [46., 167., 4., 9.], 0., screen.ink2);

        for (y, face) in [
            (24., Face::Window),
            (114., Face::Terminal),
            (204., Face::Browser),
        ] {
            let (name, way) = words.face(face, Face::Window);
            self.text(
                ui,
                (160., y + 33.),
                name,
                TextStyle::new(13.5).weight(600),
                t.ink,
            );
            self.text(ui, (160., y + 52.), way, TextStyle::new(12.), t.muted);
        }
    }
}
