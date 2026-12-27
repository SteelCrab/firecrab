//! Text from a sandbox, a registry or the API, before a terminal shows it.

/// `text` without escape sequences and control characters, so that it cannot
/// control the terminal. Line breaks stay.
pub(super) fn clean(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(letter) = rest.next() {
        match letter {
            // ESC, `[`, parameters and one final letter: a color, for example.
            '\u{1b}' if rest.as_str().starts_with('[') => {
                rest.next();
                rest.find(|letter| ('@'..='~').contains(letter));
            }
            '\n' => clean.push('\n'),
            '\t' => clean.push(' '),
            letter if letter.is_control() => {}
            letter => clean.push(letter),
        }
    }
    clean
}

/// The first 300 characters of `line`.
pub(super) fn cut(line: &str) -> String {
    match line.char_indices().nth(300) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_controls_a_terminal_is_left() {
        for (text, want) in [
            ("one\ntwo\n", "one\ntwo\n"),
            ("\u{1b}[1;31mred\u{1b}[0m text", "red text"),
            ("\u{1b}[2J\u{1b}[Hgone", "gone"),
            ("\u{1b}]0;title\u{7}rest", "]0;titlerest"),
            ("a\rb\u{8}c\u{9b}d\u{7f}\te", "abcd e"),
            ("cut \u{1b}[", "cut "),
            ("cut \u{1b}", "cut "),
            ("줄…", "줄…"),
        ] {
            assert_eq!(clean(text), want, "{text:?}");
        }
    }
}
