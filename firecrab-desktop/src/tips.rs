//! The tips: one short hint at each start.

use crate::host::Abilities;
use crate::words::Text;

/// Where the app is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Window,
    Terminal,
    Browser,
}

/// What a tip can be true for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub face: Face,
    pub abilities: Abilities,
    /// Closing the window leaves the app in the tray (menu bar).
    pub tray: bool,
}

struct Tip {
    text: Text,
    fits: fn(&Place) -> bool,
}

/// Each says one thing in one line, about something that is there: a tip about a button that
/// this Firecrab does not have is worse than none.
const TIPS: [Tip; 18] = [
    Tip {
        text: "tip.next_tab",
        fits: |at| at.face == Face::Window,
    },
    Tip {
        text: "tip.arrows",
        fits: |at| at.face == Face::Terminal,
    },
    Tip {
        text: "tip.folder",
        fits: |at| at.abilities.folder,
    },
    Tip {
        text: "tip.turn_off",
        fits: |_| true,
    },
    Tip {
        text: if cfg!(target_os = "macos") {
            "tip.menu_bar"
        } else {
            "tip.tray"
        },
        fits: |at| at.face == Face::Window && at.tray,
    },
    Tip {
        text: "tip.exit",
        fits: |at| at.abilities.shell,
    },
    Tip {
        text: "tip.select_address",
        fits: |at| at.face != Face::Terminal,
    },
    Tip {
        text: "tip.copy_address",
        fits: |at| at.face == Face::Terminal,
    },
    Tip {
        text: "tip.shell",
        fits: |at| at.abilities.shell,
    },
    Tip {
        text: "tip.on_and_open",
        fits: |at| at.face != Face::Terminal && at.abilities.shell,
    },
    Tip {
        text: "tip.other_faces",
        fits: |at| at.face == Face::Window,
    },
    Tip {
        text: "tip.web",
        fits: |at| at.face == Face::Terminal,
    },
    Tip {
        text: "tip.conflict",
        fits: |at| at.abilities.folder,
    },
    Tip {
        text: "tip.folder_terminal",
        fits: |at| at.face != Face::Terminal && at.abilities.folder,
    },
    Tip {
        text: "tip.folder_enter",
        fits: |at| at.face == Face::Terminal && at.abilities.folder,
    },
    Tip {
        text: "tip.guide",
        fits: |at| at.face != Face::Terminal,
    },
    Tip {
        text: "tip.keys",
        fits: |at| at.face == Face::Terminal,
    },
    Tip {
        text: "tip.find",
        fits: |_| true,
    },
];

/// The tip number `at` of those that fit, counted around. There is always one.
pub fn tip(place: &Place, at: usize) -> Text {
    let fitting = || TIPS.iter().filter(|tip| (tip.fits)(place));
    let count = fitting().count();
    fitting()
        .nth(at.checked_rem(count).unwrap_or(0))
        .map_or("", |tip| tip.text)
}

/// How many tips there are at `place`.
pub fn count(place: &Place) -> usize {
    TIPS.iter().filter(|tip| (tip.fits)(place)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> impl Iterator<Item = Place> {
        [Face::Window, Face::Terminal, Face::Browser]
            .into_iter()
            .flat_map(|face| {
                [false, true].map(|full| Place {
                    face,
                    abilities: Abilities {
                        shell: full,
                        no_folder: full,
                        distros: [full; crate::create::DOWNLOADS.len()],
                        folder: full,
                        orderly_stop: true,
                    },
                    tray: full,
                })
            })
    }

    #[test]
    fn every_place_has_tips_and_they_go_around() {
        for place in places() {
            let count = count(&place);
            assert!(count >= 3, "{place:?}");
            assert_eq!(tip(&place, 0), tip(&place, count));
            assert_ne!(tip(&place, 0), tip(&place, 1));
        }
    }

    #[test]
    fn a_tip_fits_in_one_line() {
        for Tip { text, .. } in &TIPS {
            // Hangul is twice as wide as a letter. 72 cells are a line of 80 with a margin.
            let wide = |text: &str| -> usize {
                text.chars()
                    .map(|c| if ('가'..='힣').contains(&c) { 2 } else { 1 })
                    .sum()
            };
            for words in [crate::words::Words::EN, crate::words::Words::KO] {
                assert!(wide(words.of(text)) <= 66, "{text}");
            }
        }
    }

    #[test]
    fn no_tip_names_what_is_not_there() {
        for place in places().filter(|place| !place.abilities.folder) {
            for at in 0..count(&place) {
                let key = tip(&place, at);
                let korean = crate::words::Words::KO.of(key);
                let english = crate::words::Words::EN.of(key);
                assert!(!korean.contains("폴더"), "{korean}");
                assert!(!english.contains("shell"), "{english}");
            }
        }
    }
}
