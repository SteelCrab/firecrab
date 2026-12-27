//! Language names and the dictionaries included in this build.

use std::collections::HashMap;
use std::sync::OnceLock;

const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/languages.rs"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Ko,
    Ja,
    ZhHans,
    ZhHant,
    Es,
    Fr,
    De,
    It,
    PtBr,
    Ru,
    Pl,
    Tr,
    Ar,
    Hi,
    Id,
    Vi,
    Th,
}

const LANGUAGES: [(Lang, &str, &str); 18] = [
    (Lang::En, "en", "English"),
    (Lang::Ko, "ko", "한국어"),
    (Lang::Ja, "ja", "日本語"),
    (Lang::ZhHans, "zh-Hans", "简体中文"),
    (Lang::ZhHant, "zh-Hant", "繁體中文"),
    (Lang::Es, "es", "Español"),
    (Lang::Fr, "fr", "Français"),
    (Lang::De, "de", "Deutsch"),
    (Lang::It, "it", "Italiano"),
    (Lang::PtBr, "pt-BR", "Português (Brasil)"),
    (Lang::Ru, "ru", "Русский"),
    (Lang::Pl, "pl", "Polski"),
    (Lang::Tr, "tr", "Türkçe"),
    (Lang::Ar, "ar", "العربية"),
    (Lang::Hi, "hi", "हिन्दी"),
    (Lang::Id, "id", "Bahasa Indonesia"),
    (Lang::Vi, "vi", "Tiếng Việt"),
    (Lang::Th, "th", "ไทย"),
];

impl Lang {
    pub const fn tag(self) -> &'static str {
        LANGUAGES[self as usize].1
    }
    pub const fn name(self) -> &'static str {
        LANGUAGES[self as usize].2
    }
    pub fn rtl(self) -> bool {
        self == Self::Ar
    }

    pub fn available() -> impl Iterator<Item = Self> {
        LANGUAGES
            .into_iter()
            .map(|(lang, _, _)| lang)
            .filter(|lang| lang.installed())
    }

    pub fn of(tag: &str) -> Option<Self> {
        let tag = tag.split(['.', '@']).next()?.to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        match parts.next()? {
            "posix" | "c" => Some(Self::En),
            "zh" => Some(match parts.next() {
                Some("tw" | "hk" | "mo" | "hant") => Self::ZhHant,
                _ => Self::ZhHans,
            }),
            "pt" => Some(Self::PtBr),
            "in" => Some(Self::Id),
            "hi" if parts.next() == Some("latn") => None,
            primary => LANGUAGES
                .iter()
                .find(|(_, tag, _)| *tag == primary)
                .map(|row| row.0),
        }
    }

    pub fn system() -> Self {
        if let Ok(all) = std::env::var("LC_ALL")
            && matches!(all.split('.').next(), Some("C" | "POSIX"))
        {
            return Self::En;
        }
        // On macOS this reads CFLocaleCopyPreferredLanguages, in order.
        Self::preferred(sys_locale::get_locales())
    }

    fn preferred(tags: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        tags.into_iter()
            .filter_map(|tag| Self::of(tag.as_ref()))
            .find(|lang| lang.installed())
            .unwrap_or_default()
    }

    pub(crate) fn installed(self) -> bool {
        FILES.iter().any(|(file, _)| *file == self.tag())
    }

    pub(crate) fn get(self, key: &str) -> Option<&'static str> {
        type Dictionary = HashMap<String, String>;
        static BOOKS: OnceLock<HashMap<Lang, Dictionary>> = OnceLock::new();
        let books = BOOKS.get_or_init(|| {
            FILES
                .iter()
                .filter_map(|(tag, data)| Some((Self::of(tag)?, serde_json::from_str(data).ok()?)))
                .collect()
        });
        books.get(&self)?.get(key).map(String::as_str)
    }

    /// Cardinal forms of whole numbers.
    pub(crate) fn plural(self, n: u64) -> &'static str {
        let ten = n % 10;
        let hundred = n % 100;
        match self {
            Self::Ja | Self::Ko | Self::ZhHans | Self::ZhHant | Self::Id | Self::Th | Self::Vi => {
                "other"
            }
            Self::Ar => match n {
                0 => "zero",
                1 => "one",
                2 => "two",
                _ if (3..=10).contains(&hundred) => "few",
                _ if hundred >= 11 => "many",
                _ => "other",
            },
            Self::Ru | Self::Pl => {
                if n == 1 || self == Self::Ru && ten == 1 && hundred != 11 {
                    "one"
                } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                    "few"
                } else {
                    "many"
                }
            }
            Self::Fr | Self::PtBr | Self::Hi if n == 0 => "one",
            Self::Es | Self::It | Self::Fr | Self::PtBr if n > 0 && n.is_multiple_of(1_000_000) => {
                "many"
            }
            _ if n == 1 => "one",
            _ => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    System,
    Lang(Lang),
}

impl Choice {
    pub fn available() -> impl Iterator<Item = Self> {
        std::iter::once(Self::System).chain(Lang::available().map(Self::Lang))
    }

    pub fn of(tag: &str) -> Option<Self> {
        if tag == "system" {
            return Some(Self::System);
        }
        Lang::of(tag).map(Self::Lang)
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Lang(lang) => lang.tag(),
        }
    }

    pub fn lang(self) -> Lang {
        match self {
            Self::System => Lang::system(),
            Self::Lang(lang) => lang,
        }
    }
}

#[cfg(test)]
mod tests;
