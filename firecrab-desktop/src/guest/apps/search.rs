use super::{Choice, Family, Found, Package};
use crate::words::Words;

fn aliases(key: &str) -> &'static str {
    match key {
        "gimp" => "포토샵 이미지 photo photoshop",
        "calc" => "엑셀 표 excel spreadsheet",
        "writer" => "워드 한글 문서 word",
        "browser" => "인터넷 브라우저 web browser",
        "calculator" => "계산기 calculator",
        "meld" => "diff 비교",
        "terminal" => "터미널 terminal",
        _ => "",
    }
}

pub fn term(text: &str) -> Option<&str> {
    text.split_whitespace()
        .filter(|s| s.len() <= 100 && super::model::valid_package(s) && !s.contains(':'))
        .max_by_key(|s| s.len())
}

pub fn matches(text: &str, names: &str) -> bool {
    let names = names.to_lowercase().split_whitespace().collect::<String>();
    text.to_lowercase()
        .split_whitespace()
        .all(|s| names.contains(s))
}

pub fn shelf(rows: &[Choice], family: Family, words: Words, text: &str) -> Vec<Found> {
    if text.trim().is_empty() {
        return vec![];
    }
    rows.iter()
        .filter_map(|item| {
            let package = item.packages.get(&family)?;
            let mut names = format!("{} {} {}", item.name, package, aliases(&item.key));
            for w in [words, Words::EN, Words::KO] {
                names.push_str(item.title(w));
                names.push_str(w.t(item.kind));
            }
            matches(text, &names).then(|| Found {
                shelf: Some((item.key.clone(), item.title(words).into())),
                package: Package {
                    name: package.clone(),
                    ..Default::default()
                },
                about: words.t(item.kind).into(),
                has_window: true,
                snap: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_longest_package_word_goes_to_the_guest() {
        assert_eq!(term("파일 GIMP photo-editor -x"), Some("photo-editor"));
        assert_eq!(term("사진 편집"), None);
        assert!(matches("editor photo", "Photo Editor"));
        assert!(!matches("editor photo", "Editor"));
    }
}
