use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "ai/work",
        length: 13.,
        steps: vec![
            (0., "scene.work.step1"),
            (2.3, "scene.work.step2"),
            (4.4, "scene.work.step3"),
            (7.6, "scene.work.step4"),
            (9.8, "scene.work.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let b = out(0.1, 0.7);
    let focus = after(11.2);
    let form_at = |x, y| {
        form(
            x,
            y,
            200.,
            mail().typed(4.9, 16., 2.4).alpha(after(4.9)),
            mask().typed(11.3, 7., 0.),
            during(12.2, 12.45),
            out(12.5, 12.8),
        )
    };
    let mut s = vec![
        rect(300, 14, 288, 264, 13.)
            .tint("none")
            .edge("ink", 1.5)
            .alpha(&b),
        layer(
            &b,
            vec![
                logo(316, 27, "ubuntu", 16., 1),
                text(340, 40, "dev", "b", 142.),
            ],
        ),
        form_at(344, 54).alpha(out(0.5, 1.)),
        hold(344., 54., 200., 136., out(4.4, 4.6), "hold", 9.),
        hold(340., 50., 208., 144., focus.clone(), "ink2", 12.),
    ];
    for (a, e, n) in [
        (0., 2.4, ""),
        (2.4, 4.4, "scene.work.looking"),
        (4.4, 14., "scene.work.driving"),
    ] {
        s.push(
            node(344, 220, [130., 46.], "claude", "Claude", n).alpha(out(0.8, 1.3) * during(a, e)),
        )
    }
    let see = path![(380, 190), (380, 220)];
    let act = path![(440, 220), (440, 190)];
    s.extend([
        wire(&see, p(1.1, 1.5)),
        wire(&act, p(1.2, 1.6)),
        text(388, 209, "scene.work.frame", "s", 48.).alpha(p(2.3, 2.6)),
        text(448, 209, "scene.work.input", "s", 128.).alpha(p(4.4, 4.7)),
    ]);
    for a in [2.6, 3.3, 6.6] {
        let (x, y) = along(&see, p(a, a + 0.5));
        s.push(
            rect(x - 9, y - 6, 18, 12, 2.5)
                .edge("ink", 1)
                .alpha(fade(a, a + 0.45, 0.1)),
        )
    }
    for a in [4.45, 4.9, 5.4] {
        s.push(go(&act, a, a + 0.35, 4., "hold"))
    }
    let ap = out(7.7, 8.3);
    let line = path![(344, 122), (236, 122)];
    let reverse = path![(236, 122), (344, 122)];
    s.extend([
        sign(
            p(4.5, 4.9).range(500., 470.),
            p(4.5, 4.9).range(170., 98.),
            "pointer",
            16.,
            "hold",
            1.3,
        )
        .alpha(out(4.4, 4.6)),
        wire(&line, p(7.6, 8.)).edge("ink", 1.5),
        rect(12, 12, 224, 266, 11.),
        crab(31, 29, 22.),
        text(48, 33., "Firecrab", "b", 100.),
        screen_tab(24, 41),
        rect(24, 74, 200, 136, 8.)
            .tint("sunken")
            .dash("4 4")
            .alpha(ap.inv()),
        layer(
            ap,
            vec![
                form_at(24, 74),
                hold(24., 74., 200., 136., 1.into(), "hold", 10.),
                hold(20., 70., 208., 144., focus, "ink2", 13.),
                sign(159, 118, "pointer", 16., "hold", 1.3),
                chat_step(24, 227, "monitor", "scene.work.looking", 200.),
                chat_step(24, 248, "pointer", "scene.work.input", 200.),
            ],
        ),
    ]);
    for i in 0..4 {
        let d = f64::from(i) * 0.35;
        s.extend([
            go(&line, 8.1 + d, 8.6 + d, 3., "ink"),
            go(&reverse, 11.2 + d, 11.6 + d, 3., "ink"),
        ])
    }
    s.extend([
        gate(300, 122, 34., 8., 9.5, b),
        pointer(
            &[
                (10.6, 174., 125., false),
                (11.2, 80., 148., true),
                (12.2, 124., 182., true),
            ],
            16.,
        ),
    ]);
    s
}
