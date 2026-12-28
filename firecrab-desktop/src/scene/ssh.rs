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
    let on = out(1.28, 1.55);
    let made = after(8.35);
    let done = after(12.5);
    let parts = vec![
        rect(34, 12, 532, 266, 14.),
        text(56, 42, "ssh.title", "h", 490.),
        text(56, 69, "ssh.into", "t2", 490.),
        rect(56, 80, 488, 40, 9.),
        text(72, 105, "id_ed25519", "m", 210.),
        bar(492, 90, 36, 20, 10., "wire"),
        bar(492, 90, 36, 20, 10., "on").alpha(&on),
        dot(on.range(502., 518.), 100, 7, "white"),
        click(1.28, 506., 101., 2.1),
        layer(
            on,
            vec![
                bar(56, 127, 488, 36, 8., "sunken"),
                text(72, 150, "ssh dev.firecrab", "m", 220.),
                button(425, 133, 106, "word.copy", false),
            ],
        ),
        text(56, 190, "ssh.out", "t2", 490.),
        rect(56, 202, 488, 56, 9.),
        text(72, 234, "dev", "b", 50.),
        button(392, 218, 136, "ssh.make", true).alpha(made.inv()),
        layer(
            made * done.inv(),
            vec![
                text(121, 234, "ssh-ed25519 AAAA…", "m", 129.),
                button(262, 218, 130, "ssh.add", false),
                button(398, 218, 130, "ssh.check", true),
            ],
        ),
        layer(
            done,
            vec![dot(132, 230, 4., "on"), text(146, 234, "ssh.ok", "b", 360.)],
        ),
        click(4.05, 462., 146., 4.5),
        layer(
            vis(4.58, 6.79),
            vec![
                bar(125, 88, 350, 120, 10., "term"),
                text(148, 134, "$ ssh dev.firecrab", "m", 302.)
                    .tint("terminalText")
                    .typed(4.78, 19., 2.),
                text(148, 167, "dev:~$ ▏", "m", 302.)
                    .tint("terminalTitle")
                    .alpha(after(5.95)),
            ],
        ),
        click(7.95, 460., 230., 8.65),
        pointer(
            &[(10.87, 315., 230., true), (12.08, 451., 230., true)],
            12.54,
        ),
    ];
    Scene {
        key: "use/ssh",
        length: 13.6,
        steps: vec![
            (0., "ssh.enable"),
            (3.4, "ssh.terminal"),
            (6.8, "ssh.generate"),
            (10.2, "ssh.verify"),
        ],
        parts,
    }
}
