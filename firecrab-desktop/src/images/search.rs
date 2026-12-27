use std::ops::Range;

const FIRST: &str = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const LAST: &str = " ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";

/// A syllable may still be under composition when the user pauses to choose.
fn letters(word: &str, initials: bool) -> String {
    let mut text = String::new();
    for c in word.chars() {
        match c {
            '가'..='힣' => {
                let n = (c as usize) - '가' as usize;
                text.extend(FIRST.chars().nth(n / 588));
                if !initials {
                    text.extend(char::from_u32(0x314f + (n / 28 % 21) as u32));
                    if !n.is_multiple_of(28) {
                        text.extend(LAST.chars().nth(n % 28));
                    }
                }
            }
            'ᄀ'..='ᄒ' => text.extend(FIRST.chars().nth(c as usize - 0x1100)),
            'ᅡ'..='ᅵ' => text.extend(char::from_u32(0x314f + c as u32 - 0x1161)),
            'ᆨ'..='ᇂ' => text.extend(LAST.chars().nth(c as usize - 0x11a7)),
            _ => text.extend(c.to_lowercase()),
        }
    }
    text
}

fn typo(query: &str, word: &str) -> bool {
    let mut a = query.chars();
    let mut b = word.chars();
    loop {
        let (x, y) = (a.next(), b.next());
        if x != y {
            let (left, right) = (a.as_str(), b.as_str());
            return left == right
                || x.and_then(|c| right.strip_prefix(c)) == Some(left)
                || y.and_then(|c| left.strip_prefix(c)) == Some(right)
                || (a.next() == y && b.next() == x && a.as_str() == b.as_str());
        }
        if x.is_none() {
            return true;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    Name,
    Word,
    Search,
    Inside,
    Typo,
}

pub(super) struct Query {
    text: String,
    initials: bool,
    fuzzy: bool,
}

impl Query {
    pub fn new(query: &str) -> Self {
        let text = letters(query, false);
        let initials = text.chars().all(|c| FIRST.contains(c));
        Self {
            text,
            initials,
            fuzzy: query.chars().count() >= 4,
        }
    }

    /// Display names are not localized. Map the match back to UTF-8 byte offsets
    /// in the original name, even if folding changed the length of a letter.
    pub fn name(&self, name: &str) -> (Option<Rank>, Vec<Range<usize>>) {
        let folded = letters(name, self.initials);
        let mut rank = None;
        let mut ranges = Vec::new();
        for (offset, hit) in folded.match_indices(&self.text) {
            let start = offset_to_byte(name, offset, self.initials);
            let end = offset_to_byte(name, offset + hit.len(), self.initials);
            let score = if start == 0 {
                Rank::Name
            } else if name[..start].ends_with(|c: char| !c.is_alphanumeric()) {
                Rank::Word
            } else {
                Rank::Inside
            };
            rank = Some(rank.map_or(score, |r: Rank| r.min(score)));
            if start < end {
                ranges.push(start..end);
            }
        }
        if rank.is_none() && self.fuzzy {
            for word in folded.split_whitespace() {
                if typo(&self.text, word) {
                    rank = Some(Rank::Typo);
                    break;
                }
            }
        }
        (rank, ranges)
    }

    pub fn matches(&self, aliases: &str) -> Option<Rank> {
        let text = letters(aliases, self.initials);
        if text
            .match_indices(&self.text)
            .any(|(i, _)| i == 0 || text[..i].ends_with(|c: char| !c.is_alphanumeric()))
        {
            return Some(Rank::Search);
        }
        if text.contains(&self.text) {
            return Some(Rank::Inside);
        }
        if self.fuzzy && text.split_whitespace().any(|word| typo(&self.text, word)) {
            return Some(Rank::Typo);
        }
        None
    }
}

fn offset_to_byte(name: &str, offset: usize, initials: bool) -> usize {
    if name.is_ascii() {
        return offset;
    }
    let mut n = 0;
    for (i, c) in name.char_indices() {
        if n >= offset {
            return i;
        }
        n += letters(&c.to_string(), initials).len();
    }
    name.len()
}
