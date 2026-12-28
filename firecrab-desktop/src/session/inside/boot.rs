use super::{Message, Pages, send};
use crate::guest::access::FIRST_START;
use crate::guest::shell::{Limit, Shell};
use std::time::{Duration, Instant};

pub(super) struct Installation {
    until: Instant,
    probe: Option<u64>,
}

impl Pages {
    pub(in crate::session) fn first_start(&mut self, id: &str) {
        let Some(row) = self.rows.iter_mut().find(|r| r.id() == id) else {
            return;
        };
        let Ok(Some(local)) = row.link.local_access() else {
            return;
        };
        local.access.wait_for_ssh(&row.link.vm, Duration::ZERO);
        row.installation = Some(Installation {
            until: Instant::now() + FIRST_START,
            probe: None,
        });
        self.check_installations();
    }

    pub(crate) fn first_start_pending(&self, id: &str) -> bool {
        self.row(id)
            .and_then(|r| r.installation.as_ref())
            .is_some_and(|i| i.until > Instant::now())
    }

    pub(super) fn check_installations(&mut self) {
        let Some(tx) = &self.send else { return };
        for row in &mut self.rows {
            let Some(installation) = &mut row.installation else {
                continue;
            };
            let Some(time) = installation.until.checked_duration_since(Instant::now()) else {
                row.installation = None;
                continue;
            };
            if installation.probe.is_some() || row.blocked.is_some() {
                continue;
            }
            let Ok(Some(local)) = row.link.local_access() else {
                continue;
            };
            let vm = row.link.vm.clone();
            let access = local.access.clone();
            let tx = tx.clone();
            self.serial += 1;
            let serial = self.serial;
            installation.probe = Some(serial);
            std::thread::spawn(move || {
                let limit = Limit {
                    time: time.min(Limit::READ.time),
                    bytes: 4096,
                    ..Limit::READ
                };
                let ready = access
                    .run(&vm, "true", &[], limit)
                    .is_ok_and(|out| out.code == 0);
                send(&tx, Message::Ssh(serial, ready));
            });
        }
    }

    pub(super) fn checked_ssh(&mut self, serial: u64, ready: bool) {
        for row in &mut self.rows {
            if let Some(installation) = &mut row.installation
                && installation.probe == Some(serial)
            {
                installation.probe = None;
                if ready {
                    row.installation = None;
                }
                return;
            }
        }
    }
}

#[test]
fn the_installation_notice_ends_only_when_its_own_probe_succeeds() {
    let mut pages = super::tests::sample();
    let id = pages.rows[0].id().to_owned();
    pages.rows[0].installation = Some(Installation {
        until: Instant::now() + FIRST_START,
        probe: Some(7),
    });
    pages.checked_ssh(5, true);
    assert!(pages.first_start_pending(&id));
    pages.checked_ssh(7, false);
    assert!(pages.first_start_pending(&id));
    pages.rows[0].installation.as_mut().unwrap().probe = Some(8);
    pages.checked_ssh(8, true);
    assert!(!pages.first_start_pending(&id));
}
