//! All faces share a wish. Only the face that claimed that exact entry may finish it.
use super::Store;
use crate::session::{edit::Wish, updates::now};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    #[serde(flatten)]
    pub wish: Wish,
    #[serde(skip_serializing_if = "Option::is_none")]
    claim: Option<Claim>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pid: u32,
    start: u64,
    at: u64,
}

impl Claim {
    fn active(self) -> bool {
        now().checked_sub(self.at).is_some_and(|age| age < 300)
            && started(self.pid) == Some(self.start)
    }
}

#[cfg(target_os = "macos")]
fn started(pid: u32) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let len = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the buffer is aligned for proc_bsdinfo and we read only a complete reply.
    unsafe {
        if libc::proc_pidinfo(
            pid.try_into().ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            len,
        ) != len
        {
            return None;
        }
        let info = info.assume_init();
        Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn started(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22, after the parenthesized name which can itself contain ')'.
    let mut fields = stat.rsplit_once(") ")?.1.split_whitespace();
    if fields.next()? == "Z" {
        return None;
    }
    fields.nth(18)?.parse().ok()
}

#[cfg(windows)]
fn started(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: all outputs are writable and the queried handle is closed exactly once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let ok = GetProcessTimes(handle, &mut start, &mut exit, &mut kernel, &mut user);
        CloseHandle(handle);
        (ok != 0 && exit.dwHighDateTime == 0 && exit.dwLowDateTime == 0)
            .then_some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }
}

impl Store {
    pub(crate) fn edits(&self) -> &std::collections::HashMap<String, Entry> {
        &self.now.edits
    }

    pub(crate) fn applying(&self, id: &str) -> bool {
        self.edits()
            .get(id)
            .and_then(|entry| entry.claim)
            .is_some_and(Claim::active)
    }

    fn replace_edit(&mut self, id: &str, next: Option<Entry>) -> io::Result<bool> {
        if let Some(file) = &self.file
            && !super::file::replace_edit(file, id, self.now.edits.get(id), next.as_ref())?
        {
            self.stamp = None;
            self.refresh();
            return Ok(false);
        }
        if let Some(value) = next {
            self.now.edits.insert(id.into(), value);
        } else {
            self.now.edits.remove(id);
        }
        Ok(true)
    }

    pub(crate) fn remember_edit(&mut self, id: &str, wish: Option<Wish>) -> io::Result<bool> {
        if self.applying(id) {
            return Ok(false);
        }
        self.replace_edit(
            id,
            wish.map(|wish| Entry {
                wish,
                claim: None,
                failed: false,
            }),
        )
    }

    pub(crate) fn claim_edit(&mut self, id: &str, wish: &Wish) -> io::Result<Option<Claim>> {
        if self.applying(id) || self.edits().get(id).is_none_or(|entry| &entry.wish != wish) {
            return Ok(None);
        }
        let pid = std::process::id();
        let claim = Claim {
            pid,
            start: started(pid).ok_or(io::ErrorKind::NotFound)?,
            at: now(),
        };
        let next = Entry {
            wish: wish.clone(),
            claim: Some(claim),
            failed: false,
        };
        Ok(self.replace_edit(id, Some(next))?.then_some(claim))
    }

    pub(crate) fn finish_edit(&mut self, id: &str, claim: Claim, failed: bool) -> io::Result<bool> {
        let Some(entry) = self.edits().get(id).filter(|e| e.claim == Some(claim)) else {
            return Ok(false);
        };
        let next = failed.then(|| Entry {
            wish: entry.wish.clone(),
            claim: None,
            failed: true,
        });
        self.replace_edit(id, next)
    }
}

#[test]
fn abandoned_and_reused_process_ids_and_five_minute_claims_can_be_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut store = Store::at(file.clone());
    let wish = Wish::default();
    for change in 0..3 {
        store.remember_edit("a", Some(wish.clone())).unwrap();
        let claim = store.claim_edit("a", &wish).unwrap().unwrap();
        assert!(claim.active());
        let mut old = store.edits()["a"].clone();
        let c = old.claim.as_mut().unwrap();
        match change {
            0 => c.pid = u32::MAX,
            1 => c.start += 1,
            _ => c.at -= 300,
        }
        assert!(store.replace_edit("a", Some(old)).unwrap());
        let mut reader = Store::at(file.clone());
        assert!(reader.claim_edit("a", &wish).unwrap().is_some());
        assert!(!store.finish_edit("a", claim, false).unwrap());
        assert!(reader.applying("a"));
        std::fs::remove_file(&file).unwrap();
        store = Store::at(file.clone());
    }
}
