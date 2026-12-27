use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "use/auto",
        length: 11.4,
        steps: vec![
            (0., "scene.use.auto.step1"),
            (2.4, "scene.use.auto.step2"),
            (4.4, "scene.use.auto.step3"),
            (7.8, "scene.use.auto.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = menu(1);
    s.extend([
        text(170, 38, "scene.auto.new", "b", 280.),
        text(170, 70, "scene.auto.when", "s", 250.),
        chip(168, 80, 104, "scene.auto.daily", "clock", false).alpha(after(1.4).inv()),
        chip(168, 80, 104, "scene.auto.daily", "clock", true).alpha(after(1.4)),
        chip(280, 80, 118, "scene.auto.pr", "git-pull-request", false),
        chip(406, 80, 124, "scene.auto.problem", "container", false),
        text(170, 130, "scene.auto.where", "s", 270.),
        chip(168, 140, 72, "dev", "ubuntu", false).alpha(after(3.4).inv()),
        chip(168, 140, 72, "dev", "ubuntu", true).alpha(after(3.4)),
        chip(248, 140, 80, "build", "alpine", false),
        chip(336, 140, 144, "scene.auto.fresh", "plus", false),
        text(170, 190, "scene.auto.task", "s", 255.),
        rect(168, 200, 404, 34, 9.).alpha(during(4.3, 8.).inv()),
        rect(168, 200, 404, 34, 9.)
            .edge("ink", 1)
            .alpha(during(4.3, 8.)),
        text(180, 221.5, "scene.auto.prompt", "n", 380.)
            .typed(4.6, 8.5, 2.4)
            .alpha(after(4.6)),
        button(168, 244, 76, "scene.auto.enable", true).alpha(after(8.8).inv()),
        button(168, 244, 76, "scene.service.on", true).alpha(after(8.8)),
        button(252, 244, 96, "scene.auto.run", false),
        layer(
            out(10., 10.4),
            vec![
                logo(364, 248, "claude", 15., 1),
                text(386, 260.5, "scene.auto.started", "s", 183.),
            ],
        ),
        pointer(
            &[
                (1.35, 220., 96., true),
                (3.35, 206., 156., true),
                (4.4, 300., 218., true),
            ],
            5.,
        ),
        pointer(&[(8.75, 206., 257., true), (9.9, 300., 257., true)], 16.),
    ]);
    s
}
