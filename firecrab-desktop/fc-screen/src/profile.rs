use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, chown};
use std::path::Path;

pub(super) const PREFS: &str = r#"user_pref("signon.rememberSignons", false);
user_pref("signon.autofillForms", false);
user_pref("devtools.policy.disabled", true);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.fullscreen.autohide", false);
user_pref("toolkit.legacyUserProfileCustomizations.stylesheets", true);
user_pref("browser.search.suggest.enabled", false);
user_pref("browser.urlbar.suggest.searches", false);
user_pref("browser.urlbar.suggest.trending", false);
user_pref("browser.urlbar.suggest.topsites", false);
user_pref("browser.newtabpage.enabled", false);
user_pref("browser.newtabpage.activity-stream.feeds.telemetry", false);
user_pref("browser.newtabpage.activity-stream.telemetry", false);
user_pref("browser.newtabpage.activity-stream.showSponsored", false);
user_pref("browser.newtabpage.activity-stream.showSponsoredTopSites", false);
user_pref("browser.discovery.enabled", false);
user_pref("browser.bookmarks.restore_default_bookmarks", false);
user_pref("network.prefetch-next", false);
user_pref("network.dns.disablePrefetch", true);
user_pref("gfx.webrender.software", true);
user_pref("browser.cache.disk.enable", false);
user_pref("browser.startup.page", 0);
user_pref("browser.startup.couldRestoreSession.count", -1);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.firstrunSkipsHomepage", true);
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("browser.sessionstore.resume_from_crash", false);
"#;

const STYLE: &str = ":root { min-width: 0 !important; min-height: 0 !important; }
.titlebar-buttonbox-container, #window-controls, #firefox-view-button { display: none !important; }
";

pub fn create(dir: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let chrome = dir.join("chrome");
    let prefs = dir.join("user.js");
    let style = chrome.join("userChrome.css");
    DirBuilder::new().mode(0o700).create(dir)?;
    DirBuilder::new().mode(0o700).create(&chrome)?;
    fs::write(&prefs, PREFS)?;
    fs::write(&style, STYLE)?;
    for path in [prefs.as_path(), &style, &chrome, dir] {
        chown(path, Some(uid), Some(gid))?;
    }
    Ok(())
}

pub fn configure(
    policies: impl FnOnce() -> io::Result<()>,
    local_hosts: impl FnOnce() -> io::Result<()>,
) -> bool {
    if policies().is_err() {
        return false;
    }
    let _ = local_hosts();
    true
}

pub fn hosts(mut bytes: Vec<u8>, name: &str) -> Vec<u8> {
    for (ip, host) in [("127.0.0.1", "localhost"), ("127.0.1.1", name)] {
        if host.is_empty()
            || host.contains(|c: char| c.is_whitespace() || c.is_control() || c == '#')
        {
            continue;
        }
        let found = bytes.split(|&b| b == b'\n').any(|line| {
            let fields = line.split(|&b| b == b'#').next().unwrap_or_default();
            fields
                .split(u8::is_ascii_whitespace)
                .filter(|s| !s.is_empty())
                .skip(1)
                .any(|item| item.eq_ignore_ascii_case(host.as_bytes()))
        });
        if !found {
            if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(format!("{ip} {host}\n").as_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn failing_to_prepare_hosts_keeps_the_mounted_policies() {
        let mounted = std::cell::Cell::new(false);
        let active = configure(
            || {
                mounted.set(true);
                Ok(())
            },
            || {
                assert!(mounted.get());
                Err(io::ErrorKind::PermissionDenied.into())
            },
        );
        assert!(active);
        assert!(!configure(
            || Err(io::ErrorKind::PermissionDenied.into()),
            || panic!()
        ));
    }

    #[test]
    fn opening_an_address_again_does_not_offer_to_restore_tabs() {
        assert!(PREFS.contains(r#"user_pref("browser.startup.couldRestoreSession.count", -1);"#));
    }

    #[test]
    fn the_profile_belongs_to_the_browser_user_and_keeps_the_tabs_on_a_phone() {
        let dir = std::env::temp_dir().join(format!("screen-profile-{}", std::process::id()));
        let uid = rustix::process::getuid().as_raw();
        let gid = rustix::process::getgid().as_raw();
        create(&dir, uid, gid).unwrap();
        for file in ["", "user.js", "chrome", "chrome/userChrome.css"] {
            let meta = fs::metadata(dir.join(file)).unwrap();
            assert_eq!((meta.uid(), meta.gid()), (uid, gid));
        }
        let prefs = fs::read_to_string(dir.join("user.js")).unwrap();
        assert!(prefs.contains(r#"user_pref("browser.fullscreen.autohide", false);"#));
        assert!(prefs.contains(
            r#"user_pref("toolkit.legacyUserProfileCustomizations.stylesheets", true);"#
        ));
        let style = fs::read_to_string(dir.join("chrome/userChrome.css")).unwrap();
        assert!(style.contains("min-width: 0 !important; min-height: 0 !important;"));
        assert!(style.contains(".titlebar-buttonbox-container, #window-controls, #firefox-view-button { display: none !important; }"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_private_hosts_file_only_adds_missing_whole_names() {
        let both = "127.0.0.1 localhost\n127.0.1.1 test\n";
        for (input, extra) in [
            ("", both),
            ("::1 localhost\n1.2.3.4 alias\ttest", ""),
            ("1.2.3.4 test\n", "127.0.0.1 localhost\n"),
            (
                "127.0.0.1 localhost\n1.2.3.4 test-more",
                "\n127.0.1.1 test\n",
            ),
            ("1.2.3.4 thing # test\n# localhost\n", both),
            ("::1 LOCALHOST TEST\n", ""),
        ] {
            let actual = hosts(input.as_bytes().to_vec(), "test");
            assert_eq!(actual, format!("{input}{extra}").as_bytes());
            assert_eq!(hosts(actual.clone(), "test"), actual);
        }
    }
}
