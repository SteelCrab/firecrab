use super::*;

pub(super) fn scene() -> Scene {
    let lit = p(1.7, 2.) * p(3.1, 3.5).inv() + p(7.4, 7.7);
    let old = p(0.4, 1.7) - p(3.1, 4.) + p(6.3, 7.4);
    let new = p(3.5, 4.8) - p(5.8, 6.6);
    Scene {
        key: "kernel",
        length: 9.,
        steps: vec![
            (0., "kernels.outside"),
            (3., "kernels.boot"),
            (5.4, "kernels.restore"),
        ],
        parts: vec![
            wire(&path![(160, 145), (404, 145)], p(0., 0.6)),
            node(24, 117, [136., 56.], "crab", "Firecrab", "Linux"),
            group(
                358,
                57,
                vec![
                    rect(0, 0, 216, 176, 12.),
                    logo(18, 16, "ubuntu", 20., lit.clone()),
                    text(48, 31, "dev", "b", 104.),
                    light(194, 26, lit),
                    rect(46, 66, 124, 44, 7.).dash("3 3").tint("none"),
                    icon(20, 132, "folder"),
                    text(48, 146, "/home/dev", "s", 130.),
                ],
            ),
            kernel("7.3.7", old.clone()).alpha(old.clone() * 4),
            kernel("7.3.11", new.clone()).alpha(new.clone() * 4),
            sign(536, 136, "cross", 18., "amber", 2.).alpha(vis(5.2, 6.3)),
            sign(536, 136, "check", 18., "ink", 2.).alpha(after(7.5)),
        ],
    }
}

fn kernel(version: Key, progress: Num) -> Part {
    group(
        progress.range(35., 404.),
        123,
        vec![
            rect(0, 0, 124, 44, 7.).edge("wire", 1.5),
            text(62, 27, version, "b", 112.).mid(),
        ],
    )
}
