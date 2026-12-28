//! Confirm a replacement only after a frame, independently of the network.
use super::*;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_install_is_quiet_and_a_manual_install_has_one_card() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("last-version");
        assert!(!manual(&path, "0.5.1", false));
        assert!(!manual(&path, "0.5.1", false));
        assert!(manual(&path, "0.5.2", false));
        assert!(!manual(&path, "0.5.2", false));
        assert!(!manual(&path, "0.5.3", true));
        assert!(!manual(&path, "0.5.3", false));
        assert!(!manual(&path, "0.5.1", false));
    }

    #[test]
    fn a_previous_installation_without_a_version_stamp_gets_one_card() {
        let dir = tempfile::tempdir().unwrap();
        let stamp = dir.path().join("last-version");
        fs::write(dir.path().join("settings.json"), "{}").unwrap();
        assert!(manual(&stamp, "0.5.3", false));
        assert!(!manual(&stamp, "0.5.3", false));
    }

    #[test]
    fn confirmation_never_leaves_the_cache_or_precedes_a_frame() {
        let dir = tempfile::tempdir().unwrap();
        let id = "c857aa74-f4b2-4b86-96bb-9ae2f6a2d083";
        assert!(receipt(dir.path(), "../../settings.json").is_none());
        let mut arrival = Arrival {
            pending: receipt(dir.path(), id),
            ..Default::default()
        };
        assert!(arrival.frame());
        assert!(!dir.path().join(id).exists());
        assert!(!arrival.frame());
        assert_eq!(
            fs::read_to_string(dir.path().join(id)).unwrap(),
            news::CURRENT
        );
        fs::remove_file(dir.path().join(id)).unwrap();
        assert!(!arrival.frame());
        assert!(!dir.path().join(id).exists());
    }

    #[test]
    fn a_save_question_keeps_the_installer_request_unclaimed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        app.updater.arrival.register(dir.path()).unwrap();
        let marker = dir.path().join(format!("close-{}", std::process::id()));
        fs::write(&marker, []).unwrap();
        app.update_exit_request();
        assert!(app.session.updates.close);
        assert!(marker.is_file());
        assert!(!app.answer_quit(false));
        app.update_exit_request();
        assert!(!app.session.updates.close);
        assert!(marker.is_file());
        fs::remove_file(&marker).unwrap();
        app.update_exit_request();
        fs::write(&marker, []).unwrap();
        app.update_exit_request();
        let answer = app.session.updates.before_quit();
        fs::remove_file(&marker).unwrap();
        assert!(!answer(), "the installer withdrew while a window was open");
        app.update_exit_request();
        fs::write(&marker, []).unwrap();
        app.update_exit_request();
        assert!(app.close_windows());
        assert!(!marker.exists());
    }

    #[test]
    fn a_replacement_shows_the_newest_edition_or_the_requested_place() {
        let mut app = Desktop::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Words::EN,
        );
        app.after_install(true, None, Some("not-a-page"));
        assert_eq!(app.nav.page(), &Page::Manage("update".into()));
        assert!(app.session.updates.done);
        assert_eq!(app.session.updates.editions[0].version, news::CURRENT);
        assert!(app.session.updates.destination.is_none());
        app.after_install(true, None, Some("containers"));
        assert_eq!(
            app.session.updates.destination.as_deref(),
            Some("containers")
        );
        app.after_install(false, Some("denied"), None);
        assert!(!app.session.updates.done);
        assert!(
            app.session
                .updates
                .failure
                .as_ref()
                .unwrap()
                .contains(app.words.t("update.denied"))
        );
    }
}

fn manual(path: &Path, current: &str, automatic: bool) -> bool {
    let previous = fs::read_to_string(path).ok();
    if previous.as_deref() == Some(current) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        if fs::write(&temp, current).is_ok() {
            let _ = fs::rename(&temp, path);
        }
    }
    if automatic {
        return false;
    }
    match previous {
        Some(old) => news::number(&old).is_some_and(|v| Some(v) < news::number(current)),
        // Older builds saved settings but did not keep a version stamp.
        None => path.with_file_name("settings.json").is_file(),
    }
}

fn receipt(dir: &Path, id: &str) -> Option<PathBuf> {
    (id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then(|| dir.join(id))
}

#[derive(Default)]
pub(super) struct Arrival {
    pending: Option<PathBuf>,
    painted: bool,
    window: Option<(File, PathBuf)>,
}

impl Arrival {
    fn register(&mut self, folder: &Path) -> Option<()> {
        let path = folder.join("window");
        let lock = folder.join("window.lock");
        if path.is_symlink() || lock.is_symlink() {
            return None;
        }
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .ok()?;
        file.try_lock().ok()?;
        let pid = std::process::id();
        let marker = folder.join(format!("close-{pid}"));
        let _ = fs::remove_file(&marker);
        fs::write(
            path,
            format!("{pid}\n{}", std::env::current_exe().ok()?.display()),
        )
        .ok()?;
        self.window = Some((file, marker));
        Some(())
    }

    pub(super) fn frame(&mut self) -> bool {
        if self.pending.is_none() {
            return false;
        }
        if !std::mem::replace(&mut self.painted, true) {
            return true;
        }
        if let Some(path) = self.pending.take()
            && let Ok(mut file) = File::options().write(true).create_new(true).open(path)
        {
            let _ = file.write_all(news::CURRENT.as_bytes());
        }
        false
    }
}

impl Desktop {
    pub fn update_launch(&mut self) {
        if self.session.sample {
            return;
        }
        let arrival = &mut self.updater.arrival;
        if let Some(dir) = updates::cache() {
            arrival.register(&dir);
            arrival.pending = std::env::var("FIRECRAB_UPDATE_RECEIPT")
                .ok()
                .and_then(|id| receipt(&dir, &id));
        }
        let replaced = arrival.pending.is_some();
        let failure = std::env::var("FIRECRAB_UPDATE_FAILED").ok();
        let place = std::env::var("FIRECRAB_UPDATE_PLACE").ok();
        if let Some(folder) = self.hints.store().data_folder() {
            self.session.updates.manual = manual(
                &folder.join("last-version"),
                news::CURRENT,
                replaced || failure.is_some(),
            );
            if replaced || failure.is_some() || self.session.updates.manual {
                let _ = fs::remove_file(folder.join("release.json"));
            }
        }
        if replaced || failure.is_some() {
            self.after_install(replaced, failure.as_deref(), place.as_deref());
        }
    }

    fn after_install(&mut self, replaced: bool, failure: Option<&str>, place: Option<&str>) {
        let u = &mut self.session.updates;
        u.done = replaced;
        u.latest = None;
        u.current = news::CURRENT.into();
        u.destination = place
            .filter(|_| replaced)
            .and_then(news::place)
            .map(String::from);
        u.failure = failure.map(|reason| {
            self.words
                .t(match reason {
                    "denied" => "update.denied",
                    "package" | "close" => "update.app_kept",
                    "service" => "update.service_failed",
                    _ => "update.undo",
                })
                .to_owned()
        });
        u.reload(self.words);
        self.updater.selected = 0;
        self.open_group("update");
    }

    pub(in crate::app) fn update_exit_request(&mut self) {
        if let Some((_, path)) = &self.updater.arrival.window {
            self.session.updates.request_close(path);
        }
    }
}
