use crate::scene::{Kind, Num, Part};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

// In cells a moving chip's background is sometimes a single row. Clearing
// that row would erase the caption or the border it is passing over.
pub(super) fn layers(parts: &mut [Part]) {
    let account = parts.iter().any(|p| {
        matches!(
            p.kind,
            Kind::Text {
                value: "scene.acct.personal" | "scene.acct.work" | "ai.gauge.week",
                ..
            }
        )
    });
    for p in parts.iter_mut() {
        match &mut p.kind {
            Kind::Group { parts } => layers(parts),
            Kind::Rect {
                w: Num::Constant(width),
                edge: "edge",
                ..
            } if account => {
                // The painter rounds both sides of an account card into cells next to its parent.
                const CELL: f64 = 7.9;
                p.x = p.x.clone() + CELL;
                *width -= 2. * CELL;
            }
            Kind::Rect {
                h: Num::Constant(h),
                fill,
                ..
            } if *h <= 22. && *fill != "wire" => *fill = "none",
            _ => {}
        }
    }
    parts.sort_by_key(|p| !matches!(p.kind, Kind::Line { .. } | Kind::Rect { fill: "wire", .. }));
}

// A box edge is continuous. At a bend the painter leaves a cross, whose
// actual arms depend on how far the line has travelled in this frame.
pub(super) fn joins(buf: &mut Buffer, area: Rect) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let symbol = buf[(x, y)].symbol();
            if !matches!(symbol, "│" | "─" | "┼") {
                continue;
            }
            let left = x > area.x
                && matches!(
                    buf[(x - 1, y)].symbol(),
                    "─" | "┼" | "├" | "┬" | "┴" | "╭" | "╰" | "●"
                );
            let right = x + 1 < area.right()
                && matches!(
                    buf[(x + 1, y)].symbol(),
                    "─" | "┼" | "┤" | "┬" | "┴" | "╮" | "╯" | "●"
                );
            let up = y > area.y
                && matches!(
                    buf[(x, y - 1)].symbol(),
                    "│" | "┼" | "┬" | "├" | "┤" | "╭" | "╮" | "●"
                );
            let down = y + 1 < area.bottom()
                && matches!(
                    buf[(x, y + 1)].symbol(),
                    "│" | "┼" | "┴" | "├" | "┤" | "╰" | "╯" | "●"
                );
            let joint = match (symbol, left, right, up, down) {
                (_, true, true, true, true) => "┼",
                ("│" | "┼", true, false, true, true) => "┤",
                ("│" | "┼", false, true, true, true) => "├",
                ("─" | "┼", true, true, true, false) => "┴",
                ("─" | "┼", true, true, false, true) => "┬",
                ("┼", false, true, false, true) => "╭",
                ("┼", true, false, false, true) => "╮",
                ("┼", false, true, true, false) => "╰",
                ("┼", true, false, true, false) => "╯",
                ("┼", false, false, _, _) => "│",
                ("┼", _, _, false, false) => "─",
                _ => continue,
            };
            buf[(x, y)].set_symbol(joint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Accounts, Scene};
    use crate::tui::scene::Card;
    use crate::words::Words;
    use std::time::Instant;

    fn frame(key: &str, accounts: Accounts, seconds: f64) -> Vec<String> {
        let mut scene = Scene::with_accounts(key, accounts, false).unwrap();
        layers(&mut scene.parts);
        let mut card = Card::new(scene, false, false);
        card.player.time = seconds;
        card.player.hold(true);
        let area = Rect::new(0, 0, 80, 32);
        let mut buffer = Buffer::empty(area);
        card.draw(&mut buffer, area, &Words::EN, Instant::now(), true);
        assert!(card.step_row().is_some());
        joins(&mut buffer, Rect::new(2, 0, 76, 17));
        (0..17)
            .map(|y| (2..78).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn permission_branches_turn_at_both_ends_and_join_in_the_middle() {
        let lines = frame("ai/ctl", Accounts::One, 2.);
        assert!(lines[5].contains("╭──┤") && lines[5].contains("├───╮"));
        assert!(lines[7].contains("├──┤") && lines[7].contains("├───┤"));
        assert!(lines[8].contains("├───┤") && lines[8].contains("├──┤"));
        assert!(lines[10].contains("├──┤") && lines[10].contains("├───╯"));
        assert!(lines[13].contains("╰──┤"));
        assert!(lines.iter().all(|line| !line.contains('┼')));
    }

    #[test]
    fn account_wires_turn_into_the_sandbox_and_join_the_second_account() {
        let lines = frame("ai/acct", Accounts::One, 4.);
        assert!(lines[3].contains("╭───┤"));
        assert!(lines[6].contains("├───╯"));
        assert!(lines.iter().all(|line| !line.contains('┼')));
        let lines = frame("ai/acct", Accounts::Several, 8.1);
        assert!(lines[6].contains("├───┤"));
        assert!(lines[10].contains("├───╯"));
        assert!(lines.iter().all(|line| !line.contains('┼')));
    }

    #[test]
    fn every_inner_account_card_has_a_cell_of_space_on_both_sides() {
        for (accounts, seconds, count) in [(Accounts::One, 4., 1), (Accounts::Several, 8.1, 2)] {
            let lines = frame("ai/acct", accounts, seconds);
            assert_eq!(
                lines
                    .iter()
                    .filter(|l| l.contains("│ ╭") && l.contains("╮ │"))
                    .count(),
                count
            );
            assert_eq!(
                lines
                    .iter()
                    .filter(|l| l.contains("│ ╰") && l.contains("╯ │"))
                    .count(),
                count
            );
            for top in [4, 9].into_iter().take(count) {
                for row in &lines[top..=top + 3] {
                    assert_eq!(row.chars().nth(28), Some(' '));
                    assert_eq!(row.chars().nth(48), Some(' '));
                }
            }
        }
    }

    #[test]
    fn only_four_meeting_arms_draw_a_cross() {
        let area = Rect::new(0, 0, 3, 3);
        for (middle, expected) in [
            ("─│─", "┼"),
            ("─┼─", "┼"),
            ("─┼ ", "┤"),
            (" ┼─", "├"),
            (" ┼ ", "│"),
        ] {
            let mut buffer = Buffer::empty(area);
            for (i, text) in [" │ ", middle, " │ "].iter().enumerate() {
                buffer.set_string(0, i as u16, *text, ratatui::style::Style::new());
            }
            joins(&mut buffer, area);
            assert_eq!(buffer[(1, 1)].symbol(), expected);
        }
    }
}
