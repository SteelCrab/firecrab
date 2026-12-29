use super::ai::{button, click, pointer};
use super::*;

pub(super) fn guide() -> Scene {
    Scene {
        key: "guide/ssh",
        length: 13.6,
        steps: vec![
            (0., "ssh.pair"),
            (3.4, "ssh.share"),
            (6.8, "ssh.match"),
            (10.2, "ssh.separate"),
        ],
        parts: connections(),
    }
}

fn key(label: Key, colour: Key) -> Part {
    group(
        0,
        0,
        vec![
            dot(7, 0, 6, "page").edge(colour, 2.3),
            wire(&path![(13, 0), (29, 0), (29, 5)], 1).edge(colour, 2.3),
            wire(&path![(23, 0), (23, 4)], 1).edge(colour, 2.3),
            text(38, 4, label, "t2", 102.).tint(colour),
        ],
    )
}

fn connections() -> Vec<Part> {
    let mut parts = Vec::new();
    for (x, title) in [(10, "ssh.computer"), (216, "ssh.box"), (422, "GitHub")] {
        parts.extend([
            rect(x, 36, 168, 218, 12.),
            text(x + 84, 65, title, "b", 150.).mid(),
            wire(&path![(x + 12, 81), (x + 156, 81)], 1).edge("line", 1),
        ]);
    }
    for (x, time) in [(178, 7.45), (384, 12.25)] {
        let path = path![(x, 145), (x + 38, 145)];
        parts.extend([
            wire(&path, 1)
                .dash("3 4")
                .edge("wire", 1.5)
                .alpha(after(time).inv()),
            wire(&path, p(time, time + 0.36)).edge("on", 2),
            go(&path, time + 0.36, time + 1.2, 4., "on"),
        ]);
    }
    parts.extend([
        group(24, 110, vec![key("ssh.secret", "ink")]).alpha(out(0., 0.4)),
        group(24, 146, vec![key("ssh.public", "hold")]).alpha(out(0.4, 0.8)),
        group(
            p(3.95, 5.4).range(24., 230.),
            p(3.95, 5.4).range(146., 110.),
            vec![key("ssh.public", "hold")],
        )
        .alpha(out(3.7, 3.95)),
        layer(
            out(6.82, 7.),
            vec![
                bar(20, 193, 148, 34, 7., "term"),
                text(94, 214, "$ ssh dev.firecrab", "m", 136.)
                    .mid()
                    .tint("terminalText")
                    .typed(6.9, 18., 2.),
            ],
        ),
        group(230, 169, vec![key("ssh.secret_git", "ink")]).alpha(out(10.2, 10.5)),
        group(230, 207, vec![key("ssh.public", "gemini")]).alpha(out(10.5, 10.8)),
        group(
            p(11., 12.2).range(230., 436.),
            p(11., 12.2).range(207., 146.),
            vec![key("ssh.public", "gemini")],
        )
        .alpha(out(10.9, 11.)),
    ]);
    parts
}

pub(super) fn usage() -> Scene {
    let on = out(4.65, 4.92);
    let imported = after(2.22);
    let made = after(12.1);
    let parts = vec![
        rect(34, 12, 532, 266, 14.),
        text(56, 42, "ssh.title", "h", 340.),
        button(414, 25, 130, "ai.add", true),
        text(56, 73, "ssh.into", "t2", 490.),
        layer(
            imported,
            vec![
                text(72, 107, "id_ed25519", "m", 210.),
                text(310, 107, "Ed25519", "t2", 110.),
                bar(492, 91, 36, 20, 10., "wire"),
                bar(492, 91, 36, 20, 10., "on").alpha(&on),
                dot(on.range(502., 518.), 101, 7, "white"),
            ],
        ),
        layer(
            on,
            vec![
                bar(56, 127, 488, 36, 8., "sunken"),
                text(72, 150, "ssh dev.firecrab", "m", 220.),
                button(425, 133, 106, "word.copy", false),
            ],
        ),
        text(56, 190, "ssh.out", "t2", 490.),
        text(72, 234, "dev", "b", 70.),
        button(368, 218, 160, "ssh.connect", false).alpha(made.inv()),
        layer(
            made,
            vec![
                text(160, 234, "ssh.github", "t2", 195.),
                button(368, 218, 160, "ssh.add", false),
            ],
        ),
        layer(
            vis(0.55, 2.22),
            vec![
                rect(284, 54, 260, 82, 9.),
                button(292, 62, 244, "ssh.import", false),
                button(292, 98, 244, "ssh.paste_key", false),
            ],
        ),
        pointer(&[(0.54, 473., 37., true), (2.03, 406., 72., true)], 2.28),
        click(4.65, 506., 101., 5.5),
        click(7.28, 462., 146., 7.72),
        layer(
            vis(7.81, 10.18),
            vec![
                bar(125, 88, 350, 120, 10., "term"),
                text(148, 134, "$ ssh dev.firecrab", "m", 302.)
                    .tint("terminalText")
                    .typed(7.94, 19., 2.),
                text(148, 167, "dev:~$ ▏", "m", 302.)
                    .tint("terminalTitle")
                    .alpha(after(9.18)),
            ],
        ),
        layer(
            vis(10.85, 12.1),
            vec![
                rect(284, 131, 260, 82, 9.),
                button(292, 139, 244, "ssh.import", false),
                button(292, 175, 244, "ssh.new", false),
            ],
        ),
        pointer(
            &[(10.85, 460., 230., true), (11.96, 404., 187., true)],
            12.2,
        ),
    ];
    Scene {
        key: "use/ssh",
        length: 13.6,
        steps: vec![
            (0., "ssh.choose_file"),
            (3.4, "ssh.enable"),
            (6.8, "ssh.terminal"),
            (10.2, "ssh.generate"),
        ],
        parts,
    }
}
