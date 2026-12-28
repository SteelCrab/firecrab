use super::*;

// The release player accepts bounded keyframes only. Both pages use the
// same four steps, with a shorter loop in the release notes.
pub(super) fn scene(length: f64) -> Scene {
    let at = |seconds: f64| seconds * length / 12.;
    let motion = |start, end, from, to| {
        Num::Keys(vec![(at(start), from, Curve::Io), (at(end), to, Curve::Io)])
    };
    let pulse = |a: f64, b: f64, from, to| {
        Num::Keys(vec![
            (at(a), from, Curve::Out),
            (at(a + 0.16), to, Curve::Out),
            (at(b), to, Curve::Out),
            (at(b + 0.12), from, Curve::Out),
        ])
    };
    let down = pulse(6.35, 7.95, 0., 1.);
    let online = pulse(6.35, 7.95, 1., 0.);
    let cable = path![(306, 143), (398, 143)];
    let mut parts = vec![
        wire(&cable, p(at(9.), at(9.55))),
        rect(32, 28, 274, 232, 14.),
        logo(53, 45, "ubuntu", 30., &online),
        text(96, 65, "dev", "b", 100.),
        dot(282, 60, 3, "faint").alpha(down.clone()).detail(),
        dot(282, 60, 3, "on").alpha(online.clone()).detail(),
        text(262, 65, "scene.service.on", "s", 100.)
            .end()
            .alpha(online),
        text(262, 65, "scene.service.off", "s", 100.)
            .end()
            .alpha(down),
        bar(52, 88, 234, 1, 0., "edge"),
        icon(54, 106, "folder"),
        text(82, 120, "/work", "m", 188.),
        icon(82, 133, "doc"),
        text(108, 147, "index.html", "m", 155.),
        icon(82, 157, "doc"),
        text(108, 171, "style.css", "m", 155.),
        bar(52, 188, 234, 1, 0., "edge"),
    ];
    for (x, was, next, time) in [
        (52, "2 CPU", "4 CPU", 3.1),
        (132, "4 GB", "8 GB", 3.9),
        (212, "16 GB", "32 GB", 4.7),
    ] {
        let change = |from, to| motion(time, time + 0.5, from, to);
        parts.extend([
            rect(x, 205, 73, 36, 8.).tint("sunken").edge("edge", 1),
            text(x + 36, 228, was, "b", 64.).mid().alpha(change(1., 0.)),
            text(x + 36, 228, next, "b", 64.)
                .mid()
                .alpha(change(0., 1.)),
            sign(x + 40, 232, "pointer", 17., "ink", 1.4).alpha(pulse(
                time - 0.25,
                time + 0.45,
                0.,
                1.,
            )),
        ]);
    }
    parts.extend([
        crab(
            352,
            Num::Keys(
                (0..=8)
                    .map(|i| {
                        (
                            at(6. + i as f64 * 0.3),
                            if i % 2 == 0 { 141. } else { 138. },
                            Curve::Io,
                        )
                    })
                    .collect(),
            ),
            31.,
        )
        .alpha(pulse(5.9, 8.8, 0., 1.)),
        text(352, 127, "8080 → 80", "s", 82.)
            .mid()
            .alpha(p(at(9.), at(9.6))),
        dot(motion(9.6, 10.25, 306., 398.), 143, 4, "ink").alpha(pulse(9.6, 10.25, 0., 1.)),
        dot(motion(10.4, 11.05, 398., 306.), 143, 4, "ink").alpha(pulse(10.4, 11.05, 0., 1.)),
        layer(
            p(at(9.2), at(9.75)),
            vec![
                rect(398, 72, 183, 142, 12.),
                icon(410, 86, "globe"),
                text(435, 99, "127.0.0.1:8080", "m", 138.),
                bar(398, 114, 183, 1, 0., "edge"),
                logo(416, 135, "ubuntu", 26., p(at(10.), at(10.4))),
                text(457, 151, "index.html", "m", 104.).alpha(p(at(10.), at(10.4))),
                bar(416, 177, motion(10.3, 10.7, 0., 146.), 5, 2.5, "ink2"),
                bar(416, 190, motion(10.5, 10.9, 0., 92.), 5, 2.5, "edge"),
            ],
        ),
    ]);
    Scene {
        key: "edit",
        length,
        steps: vec![
            (0., "scene.edit.step1"),
            (at(3.) as f32, "scene.edit.step2"),
            (at(6.) as f32, "scene.edit.step3"),
            (at(9.) as f32, "scene.edit.step4"),
        ],
        parts,
    }
}
