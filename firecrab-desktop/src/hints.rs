//! The guide and the tips of one start, and what is remembered of them.

use crate::create::Size;
use crate::guide::Guide;
use crate::host::Snapshot;
use crate::settings::Store;
use crate::tips::{self, Place};
use crate::words::Text;

pub struct Hints {
    store: Store,
    /// Open now.
    guide: Option<Guide>,
    /// The first guide is waiting for the sandboxes, or still on screen.
    first: bool,
    tip: usize,
    tips_open: bool,
    last_tip: Option<Text>,
}

impl Hints {
    pub fn new(mut store: Store) -> Self {
        let now = store.get().clone();
        if now.tips {
            // The next start shows the next one, also when this one ends badly.
            store.advance_tip();
        }
        Self {
            store,
            guide: None,
            first: !now.guided,
            tip: now.next_tip,
            tips_open: now.tips,
            last_tip: None,
        }
    }

    /// The current settings for another view of the same sandboxes.
    pub fn store(&self) -> Store {
        self.store.clone()
    }

    pub(crate) fn icons(&self) -> &crate::identity::Icons {
        self.store.icons()
    }

    pub(crate) fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    pub(crate) fn deleted(&mut self, vm: &str) {
        if self.store.forget_icons(vm).is_err() {
            eprintln!("{}", self.store.words().t("settings.save_failed"));
        }
    }

    // ----- The guide -----

    /// The sandboxes were read. At the first start this opens the guide.
    pub fn read(&mut self, snapshot: &Snapshot) {
        self.store.refresh();
        if self.first && self.guide.is_none() {
            self.guide = Some(Guide::first(snapshot.vms.is_empty()));
        }
    }

    pub fn guide(&self) -> Option<&Guide> {
        self.guide.as_ref()
    }

    pub fn guide_mut(&mut self) -> Option<&mut Guide> {
        self.guide.as_mut()
    }

    /// Somebody asked for the guide.
    pub fn open_guide(&mut self, snapshot: &Snapshot) {
        self.first = false;
        self.guide = Some(Guide::again(snapshot.vms.is_empty()));
    }

    /// Finished or skipped: it does not come back by itself.
    pub fn end_guide(&mut self) {
        self.guide = None;
        if std::mem::take(&mut self.first) {
            self.tips_open = self.tips_at_start();
        }
        if !self.store.get().guided {
            self.store.change(|now| now.guided = true);
        }
    }

    /// Goes on from the page that is open. After the last one the guide ends, and returns
    /// the size for a first sandbox if it asked for one.
    pub fn next_page(&mut self) -> Option<Size> {
        let guide = self.guide.as_mut()?;
        if !guide.is_last() {
            guide.next();
            return None;
        }
        let size = guide.chosen_size();
        self.end_guide();
        size
    }

    // ----- The tips -----

    /// A tip about a feature of this particular terminal.
    pub(crate) fn set_last_tip(&mut self, tip: Option<Text>) {
        self.last_tip = tip;
    }

    /// The tip to show now. None while the guide is open: one thing at a time.
    pub fn tip(&self, place: &Place) -> Option<Text> {
        if !self.tips_open || self.guide.is_some() {
            return None;
        }
        if let Some(last) = self.last_tip {
            let count = tips::count(place);
            if self.tip % (count + 1) == count {
                return Some(last);
            }
            return Some(tips::tip(place, self.tip % (count + 1)));
        }
        Some(tips::tip(place, self.tip))
    }

    pub fn next_tip(&mut self, place: &Place, back: bool) {
        let count = (tips::count(place) + usize::from(self.last_tip.is_some())).max(1);
        self.tip = (self.tip % count + if back { count - 1 } else { 1 }) % count;
    }

    /// The tray or the command may have changed the list since the tip appeared.
    #[cfg(feature = "window")]
    pub(crate) fn next_tip_from(&mut self, place: &Place, shown: Text, back: bool) {
        if self.tip(place) != Some(shown)
            && let Some(at) = (0..tips::count(place)).find(|&at| tips::tip(place, at) == shown)
        {
            self.tip = at;
        }
        self.next_tip(place, back);
    }

    pub fn show_tips(&mut self, open: bool) {
        self.tips_open = open;
    }

    pub fn tips_at_start(&self) -> bool {
        self.store.get().tips
    }

    pub fn set_tips_at_start(&mut self, on: bool) {
        self.store.change(|now| now.tips = on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Abilities;
    use crate::settings::Settings;
    use crate::tips::Face;

    const PLACE: Place = Place {
        face: Face::Window,
        abilities: Abilities {
            shell: true,
            no_folder: true,
            distros: [true; crate::create::DOWNLOADS.len()],
            folder: true,
            orderly_stop: true,
        },
        tray: true,
    };

    #[test]
    fn the_guide_opens_once_and_the_tip_waits_for_its_end() {
        let mut hints = Hints::new(Store::memory(Settings::default()));
        assert!(hints.guide().is_none(), "not before the sandboxes are read");
        hints.read(&Snapshot::default());
        assert!(hints.guide().is_some());
        assert_eq!(hints.tip(&PLACE), None);
        for _ in 0..3 {
            assert_eq!(hints.next_page(), None);
        }
        assert_eq!(hints.next_page(), Some(Size::default()));
        assert!(hints.guide().is_none());
        assert!(hints.tip(&PLACE).is_some());
        // Every look at the sandboxes asks again.
        hints.read(&Snapshot::default());
        assert!(hints.guide().is_none());

        let mut hints = Hints::new(Store::memory(hints.store.get().clone()));
        hints.read(&Snapshot::default());
        assert!(hints.guide().is_none(), "not at the second start");
    }

    #[test]
    fn another_view_finishing_first_does_not_change_the_choice_in_this_guide() {
        let mut hints = Hints::new(Store::memory(Settings::default()));
        hints.read(&Snapshot::default());
        hints.store.change(|now| now.guided = true);
        hints.set_tips_at_start(false);
        hints.end_guide();
        assert!(hints.tip(&PLACE).is_none());

        hints.show_tips(true);
        hints.open_guide(&Snapshot::default());
        hints.end_guide();
        assert!(hints.tip(&PLACE).is_some());
    }

    #[test]
    fn each_start_has_another_tip_until_they_are_turned_off() {
        let start = |settings: &Settings| Hints::new(Store::memory(settings.clone()));
        let first = start(&Settings {
            guided: true,
            ..Settings::default()
        });
        let mut second = start(first.store.get());
        assert_ne!(first.tip(&PLACE), second.tip(&PLACE));
        second.set_tips_at_start(false);
        assert!(second.tip(&PLACE).is_some(), "this one stays until closed");

        let mut third = start(second.store.get());
        assert_eq!(third.tip(&PLACE), None);
        third.show_tips(true);
        assert!(third.tip(&PLACE).is_some());
        assert!(!third.tips_at_start());
    }

    #[test]
    fn tips_go_both_ways_around() {
        let mut hints = Hints::new(Store::sample());
        let first = hints.tip(&PLACE);
        hints.next_tip(&PLACE, true);
        assert_ne!(hints.tip(&PLACE), first);
        hints.next_tip(&PLACE, false);
        assert_eq!(hints.tip(&PLACE), first);
    }
}
