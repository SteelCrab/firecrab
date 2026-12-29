use super::*;
use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::Event};
use std::sync::Arc;

#[test]
fn a_opens_the_table_and_enter_opens_the_highest_cpu_row() {
    let mut app = Tui::new(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    let mut terminal = Terminal::new(TestBackend::new(112, 28)).unwrap();
    app.event(Event::Key(Char('A').into()));
    terminal.draw(|f| app.draw(f)).unwrap();
    assert_eq!(app.nav.page(), &Page::Usage);
    assert!(app.usage.next.is_some());
    assert!(
        app.hits
            .iter()
            .any(|(_, hit)| matches!(hit, Hit::Usage(id) if id=="2"))
    );
    app.event(Event::FocusLost);
    terminal.draw(|f| app.draw(f)).unwrap();
    assert_eq!(app.usage.next, None);
    app.event(Event::FocusGained);
    app.event(Event::Key(Char('1').into()));
    app.event(Event::Key(Enter.into()));
    assert_eq!(app.session.chosen().unwrap().id, "3");
    assert_eq!(app.nav.page(), &Page::Sandbox);
    assert_eq!(app.section(), Section::Overview);
    app.event(Event::Key(F(9).into()));
    assert!(app.usage.cursor.is_some());
    terminal.draw(|f| app.draw(f)).unwrap();
}

#[test]
fn the_sparkline_preserves_missing_intervals_at_full_width() {
    let point = |percent| Some(crate::session::usage::Point { at: 0, percent });
    assert_eq!(spark(&[point(0.), None, point(100.)], 3), "▁ █");
}

#[test]
fn a_narrow_column_keeps_both_amounts_and_the_warning() {
    let reading = Reading {
        now: "1.4 GB".into(),
        size: "16 GB".into(),
        full: false,
        ..Default::default()
    };
    assert_eq!(cell_value(&reading, Words::EN, true, 11), "1.4GB/16GB");
    let high = Reading {
        full: true,
        ..reading
    };
    assert!(cell_value(&high, Words::EN, true, 11).contains("High"));
}
