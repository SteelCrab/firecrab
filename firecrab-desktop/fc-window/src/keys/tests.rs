use super::*;

#[test]
fn the_second_group_stays_american_and_the_first_keeps_all_four_levels() {
    let mut keys = Keys::default();
    let (_, us, _) = keys.levels(46).unwrap();
    keys.layout(vec![(46, Some('с'), Some('С'), Some('©'), Some('€'))]);
    let (learned, second, _) = keys.levels(46).unwrap();
    assert_eq!(second, us);
    assert_eq!(learned, ['с', 'С', '©', '€'].map(symbol).join(", "));
    assert!(keys.map().ends_with('\0'));
}

#[test]
fn spare_characters_never_take_a_regular_key_code() {
    let mut keys = Keys::default();
    let map = keys.levels(30);
    for c in ('가'..='한').take(128) {
        let (code, changed) = keys.spare(c);
        assert!(changed && (200..=247).contains(&code));
        assert_eq!(keys.spare(c), (code, false));
    }
    assert_eq!(keys.levels(30), map);
    assert_eq!(keys.spare.len(), 48);
}

#[test]
fn a_new_character_cannot_replace_an_earlier_one_in_the_same_commit() {
    let mut keys = Keys::default();
    for c in ('가'..='한').take(48) {
        keys.spare(c);
    }
    let (codes, _) = keys.codes("가한".chars());
    assert_eq!(keys.levels(codes[0]).unwrap().0, symbol('가'));
    assert_eq!(keys.levels(codes[1]).unwrap().0, symbol('한'));
}

#[test]
fn learned_symbols_override_the_international_key_defaults() {
    let mut keys = Keys::default();
    keys.layout(vec![
        (89, Some('/'), Some('?'), None, None),
        (124, Some('\\'), Some('|'), None, None),
    ]);
    for (code, a, b) in [(89, '/', '?'), (124, '\\', '|')] {
        assert_eq!(
            keys.levels(code).unwrap().0,
            [a, b, a, b].map(symbol).join(", ")
        );
    }
}

#[test]
fn number_pad_digits_never_replace_the_num_lock_mapping() {
    let mut keys = Keys::default();
    let codes = SPECIAL
        .iter()
        .filter(|(_, name)| name.starts_with("KP_"))
        .map(|(code, _)| *code)
        .collect::<Vec<_>>();
    let original = keys.map();
    keys.layout(
        codes
            .iter()
            .map(|&code| (code, Some('7'), None, None, None))
            .collect(),
    );
    assert!(
        keys.map()
            .contains(r#"key <K71> { type="KEYPAD", [ KP_Home, KP_7 ]"#)
    );
    assert_eq!(keys.map(), original);
}
