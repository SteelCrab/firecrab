use super::model::private_debug;
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation;

mod text;
pub use text::mask;

pub(super) const ITEMS: usize = 5000;
pub(super) const KEEP: usize = 4000;
const LINE: usize = 2 * 1024 * 1024;

pub(super) struct Delta {
    pub head: Head,
    pub items: BTreeMap<usize, Item>,
    pub len: usize,
    pub rewrite: bool,
}
impl Delta {
    pub fn merge(&mut self, mut next: Self) {
        self.head = next.head;
        self.len = next.len;
        self.rewrite |= next.rewrite;
        self.items.split_off(&self.len);
        self.items.append(&mut next.items);
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut dir = fs::DirBuilder::new();
    dir.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    match dir.create(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => {
        }
        r => r?,
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
fn private_file(path: &Path) -> io::Result<File> {
    if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub struct Store {
    root: PathBuf,
}
pub(super) struct Lease {
    file: File,
    pub running: Mutex<()>,
}
pub struct Held {
    pub(super) lease: Arc<Lease>,
    path: PathBuf,
    head: Option<Head>,
    items: Vec<Item>,
    dirty: BTreeSet<usize>,
    rewrite: bool,
}
pub struct History {
    pub head: Head,
    pub shown: Shown,
}
#[derive(Serialize, Deserialize)]
enum Row {
    Head(Head),
    State {
        #[serde(default)]
        changed: Option<std::time::SystemTime>,
        phase: Phase,
        session: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        title: Option<String>,
    },
    Item(usize, Item),
}

impl Store {
    pub fn new(folder: &Path) -> io::Result<Self> {
        let root = folder.join("ai");
        private_dir(&root)?;
        Ok(Self { root })
    }
    fn path(&self, vm: &str, id: &ChatId) -> io::Result<PathBuf> {
        if vm.is_empty()
            || vm == "."
            || vm == ".."
            || !vm
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let folder = self.root.join(vm);
        private_dir(&folder)?;
        Ok(folder.join(format!("{id}.jsonl")))
    }
    pub fn lock(&self, vm: &str, id: &ChatId, face: &str) -> io::Result<Option<Held>> {
        let path = self.path(vm, id)?;
        let lock = private_file(&path.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        let mut who = private_file(&path.with_extension("who"))?;
        who.set_len(0)?;
        who.write_all(mask(face).as_bytes())?;
        let mut held = Held {
            lease: Arc::new(Lease {
                file: lock,
                running: Mutex::new(()),
            }),
            path,
            head: None,
            items: vec![],
            dirty: BTreeSet::new(),
            rewrite: false,
        };
        if held.path.exists() && held.path.metadata()?.len() > 0 {
            let (mut h, len, migrated) = read(&held.path)?;
            private_file(&held.path)?.set_len(len)?;
            held.head = Some(h.head.clone());
            held.rewrite = migrated
                || h.shown
                    .items
                    .iter()
                    .any(|i| matches!(i, Item::Note(Note::Damaged(_))));
            if h.shown.phase.running() {
                held.items = h.shown.items.clone();
                h.lost();
                held.save(&h.head, &h.shown)?;
            } else {
                held.items = h.shown.items;
            }
        }
        Ok(Some(held))
    }
    pub fn follow(&self, vm: &str, id: &ChatId) -> io::Result<History> {
        let path = self.path(vm, id)?;
        let (mut history, _, _) = read(&path)?;
        let mut who = String::new();
        if let Ok(file) = File::open(path.with_extension("who")) {
            let _ = file.take(128).read_to_string(&mut who);
        }
        history.shown.following = Some(who);
        Ok(history)
    }
    pub fn index(&self) -> io::Result<Index> {
        let mut index = Index::default();
        for (_, file) in self.files()? {
            if let Ok(h) = Self::catalog_entry(&file.path) {
                index.add(h);
            }
        }
        Ok(index)
    }
    pub(super) fn catalog_entry(path: &Path) -> io::Result<History> {
        let (mut h, _, _) = read(path)?;
        if h.head.phase.running()
            && let Ok(lock) = File::open(path.with_extension("lock"))
            && lock.try_lock().is_ok()
        {
            h.lost();
        }
        Ok(h)
    }
    pub(super) fn files(&self) -> io::Result<HashMap<ChatId, Stamp>> {
        let mut files = HashMap::new();
        for folder in fs::read_dir(&self.root)?.flatten() {
            if !folder.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(entries) = fs::read_dir(folder.path()) else {
                continue;
            };
            for file in entries.flatten() {
                let path = file.path();
                if path.extension().is_none_or(|e| e != "jsonl") {
                    continue;
                }
                let Some(id) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| ChatId::try_from(s.to_owned()).ok())
                else {
                    continue;
                };
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                files.insert(
                    id,
                    Stamp {
                        path,
                        len: meta.len(),
                        modified: meta.modified().ok(),
                    },
                );
            }
        }
        Ok(files)
    }
}

#[derive(PartialEq)]
pub(super) struct Stamp {
    pub path: PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
}
impl History {
    fn lost(&mut self) {
        let mut talk = Talk::restore(
            self.head.provider,
            Rights::default(),
            std::mem::take(&mut self.shown),
        );
        talk.on(Event::End(EndOf::Lost), std::time::SystemTime::UNIX_EPOCH);
        self.shown = talk.shown().clone();
        self.head.update(&self.shown);
    }
}

fn line(out: &mut impl Write, row: &Row) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(row)?;
    if bytes.len() >= LINE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    bytes.push(b'\n');
    out.write_all(&bytes)
}

fn bounded(mut item: Item) -> io::Result<Item> {
    text::item(&mut item);
    let size = serde_json::to_vec(&item)?.len();
    if size + 48 < LINE {
        return Ok(item);
    }
    if let Item::Agent(s) | Item::Person(s) | Item::Thought(s) = &mut item
        && s.id.len() < 1024
    {
        s.cut = size;
        s.text.clear();
        return Ok(item);
    }
    Ok(match item {
        Item::Step(mut step) if step.id.len() < 1024 => {
            step.what = What::Search(String::new());
            step.output = Tail {
                text: String::new(),
                cut: size,
            };
            Item::Step(step)
        }
        Item::Ask(mut ask) if ask.id.len() < 1024 => {
            ask.what = What::Question(vec![]);
            ask.choices.clear();
            ask.always.clear();
            Item::Ask(ask)
        }
        _ => Item::Note(Note::Cut),
    })
}

impl Drop for Lease {
    fn drop(&mut self) {
        // A concurrent spawn can briefly inherit the open file description.
        let _ = self.file.unlock();
    }
}

impl Held {
    pub fn history(&self) -> io::Result<History> {
        read(&self.path).map(|(h, _, _)| h)
    }
    pub fn save(&mut self, head: &Head, s: &Shown) -> io::Result<()> {
        let mut head = head.clone();
        head.update(s);
        let total = s.items.len();
        let mut removed = match self.items.first() {
            Some(Item::Note(Note::Older(n)))
                if total > ITEMS
                    && *n < total
                    && !matches!(s.items.first(), Some(Item::Note(Note::Older(_)))) =>
            {
                *n
            }
            _ => 0,
        };
        let mut rewrite = false;
        if total - removed + usize::from(removed > 0) > ITEMS {
            removed = total - KEEP + 1;
            rewrite = true;
        }
        let offset = usize::from(removed > 0);
        let len = total - removed + offset;
        let mut items = BTreeMap::new();
        if rewrite {
            items.insert(0, Item::Note(Note::Older(removed)));
        }
        for (i, item) in s.items[removed..].iter().enumerate() {
            let i = i + offset;
            if self.items.get(i) == Some(item) {
                continue;
            }
            if matches!(self.items.get(i), Some(Item::Person(_))) {
                rewrite = true;
            }
            items.insert(i, item.clone());
        }
        self.update(Delta {
            head,
            items,
            len,
            rewrite,
        })
    }

    pub(super) fn update(&mut self, delta: Delta) -> io::Result<()> {
        let mut head = delta.head;
        if self.path.file_stem() != Some(head.chat.as_str().as_ref())
            || self.path.parent().and_then(Path::file_name) != Some(head.vm.as_ref())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        text::head(&mut head);
        self.rewrite |= delta.rewrite || self.items.len() > delta.len;
        self.items.truncate(delta.len);
        for (i, item) in delta.items {
            let item = bounded(item)?;
            if i == self.items.len() {
                self.items.push(item);
            } else if let Some(current) = self.items.get_mut(i) {
                *current = item;
            } else {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.dirty.insert(i);
        }
        if self.items.len() != delta.len {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.rewrite
            || self
                .head
                .as_ref()
                .is_some_and(|old| old.title != head.title)
        {
            self.rewrite(&head)?;
        } else {
            let mut file = private_file(&self.path)?;
            let length = file.seek(SeekFrom::End(0))?;
            if let Err(error) = self.append(&mut file, &head) {
                file.set_len(length)?;
                return Err(error);
            }
        }
        self.head = Some(head);
        self.rewrite = false;
        self.dirty.clear();
        Ok(())
    }
    fn append(&self, file: &mut File, head: &Head) -> io::Result<()> {
        if let Some(prev) = &self.head {
            if prev.changed != head.changed
                || prev.phase != head.phase
                || prev.session != head.session
                || prev.model != head.model
                || prev.effort != head.effort
            {
                line(
                    file,
                    &Row::State {
                        changed: Some(head.changed),
                        phase: head.phase.clone(),
                        session: head.session.clone(),
                        model: head.model.clone(),
                        effort: head.effort.clone(),
                        title: None,
                    },
                )?;
            }
        } else {
            line(file, &Row::Head(head.clone()))?;
        }
        for &i in &self.dirty {
            if let Some(item) = self.items.get(i) {
                line(file, &Row::Item(i, item.clone()))?;
            }
        }
        file.flush()
    }
    fn rewrite(&self, head: &Head) -> io::Result<()> {
        let tmp = self.path.with_extension("new");
        let mut file = io::BufWriter::new(private_file(&tmp)?);
        file.get_ref().set_len(0)?;
        line(&mut file, &Row::Head(head.clone()))?;
        for (i, item) in self.items.iter().enumerate() {
            line(&mut file, &Row::Item(i, item.clone()))?;
        }
        file.flush()?;
        file.get_ref().sync_data()?;
        drop(file);
        fs::rename(tmp, &self.path)
    }
    pub(super) fn index(&self) -> Option<Index> {
        let head = self.head.as_ref()?;
        if head.phase.running() {
            return None;
        }
        let mut idx = Index::default();
        idx.insert(head.clone(), &self.items);
        Some(idx)
    }
    pub fn rename(&mut self, title: &str) -> io::Result<()> {
        let mut head = self.head.clone().ok_or(io::ErrorKind::NotFound)?;
        head.changed = std::time::SystemTime::now();
        head.title = mask(&title.chars().take(40).collect::<String>());
        self.rewrite(&head)?;
        self.head = Some(head);
        Ok(())
    }
    pub fn forget(self) -> io::Result<()> {
        fs::remove_file(&self.path)?;
        let _ = fs::remove_file(self.path.with_extension("who"));
        Ok(())
    }
}
fn read(path: &Path) -> io::Result<(History, u64, bool)> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut reader = BufReader::new(File::open(path)?);
    let mut buf = vec![];
    let mut seen = 0;
    let mut damaged = 0;
    let mut head: Option<Head> = None;
    let mut items = BTreeMap::new();
    loop {
        buf.clear();
        (&mut reader)
            .take((LINE + 1) as u64)
            .read_until(b'\n', &mut buf)?;
        if buf.len() > LINE {
            let extra = if buf.ends_with(b"\n") {
                0
            } else {
                reader.skip_until(b'\n')?
            };
            seen += (buf.len() + extra) as u64;
            damaged += 1;
            continue;
        }
        if !buf.ends_with(b"\n") {
            break;
        }
        seen += buf.len() as u64;
        let Ok(row) = serde_json::from_slice(&buf) else {
            damaged += 1;
            continue;
        };
        match row {
            Row::Head(h) => head = Some(h),
            Row::State {
                changed,
                phase,
                session,
                model,
                effort,
                title,
            } => {
                let Some(h) = head.as_mut() else {
                    damaged += 1;
                    continue;
                };
                if let Some(at) = changed {
                    h.changed = at;
                }
                h.phase = phase;
                h.session = session;
                h.model = model;
                h.effort = effort;
                if let Some(t) = title {
                    h.title = t;
                }
            }
            Row::Item(i, item) => {
                items.insert(i, item);
            }
        }
    }
    let mut head = head.ok_or(io::ErrorKind::InvalidData)?;
    head.changed = head.changed.max(head.made);
    let mut lines = items.into_values().collect::<Vec<_>>();
    let before = lines.len();
    lines.retain(|i| !matches!(i, Item::Note(Note::LegacyControl)));
    let migrated = lines.len() != before;
    text::head(&mut head);
    lines.iter_mut().for_each(text::item);
    if damaged > 0 {
        lines.insert(0, Item::Note(Note::Damaged(damaged)));
    }
    let shown = Shown {
        phase: head.phase.clone(),
        items: lines,
        session: head.session.clone(),
        model: head.model.clone(),
        effort: head.effort.clone(),
        title: Some(head.title.clone()),
        ..Shown::default()
    };
    head.update(&shown);
    Ok((History { head, shown }, seen, migrated))
}

#[derive(Default)]
pub struct Index {
    entries: Vec<(Head, String)>,
}
private_debug!(History, Index);
impl Index {
    pub(super) fn remove(&mut self, id: &ChatId) {
        self.entries.retain(|(head, _)| &head.chat != id);
    }
    pub fn add(&mut self, h: History) {
        self.insert(h.head, &h.shown.items)
    }
    pub(super) fn merge(&mut self, other: Index) {
        for (head, words) in other.entries {
            self.remove(&head.chat);
            self.entry(head, words);
        }
    }
    pub(super) fn insert(&mut self, mut head: Head, items: &[Item]) {
        text::head(&mut head);
        head.changed = head.changed.max(head.made);
        head.title = one_line(&head.title);
        let mut words = String::new();
        for item in items {
            if let Item::Person(s) | Item::Agent(s) = item {
                // Newlines in the index only separate messages.
                words.push('\n');
                words.push_str(&one_line(&mask(&s.text)));
            }
        }
        self.entry(head, words)
    }
    fn entry(&mut self, h: Head, words: String) {
        let at = self
            .entries
            .partition_point(|(head, _)| head.changed > h.changed);
        self.entries.insert(at, (h, words));
    }
    pub fn heads(&self) -> impl Iterator<Item = &Head> {
        self.entries.iter().map(|(h, _)| h)
    }
    pub fn find(&self, words: &str, limit: usize) -> Vec<Hit> {
        if words.trim().is_empty() || words.chars().take(161).count() > 160 {
            return vec![];
        }
        let Ok(query) = regex::RegexBuilder::new(&regex::escape(&one_line(words)))
            .case_insensitive(true)
            .build()
        else {
            return vec![];
        };
        self.entries
            .iter()
            .filter_map(|(head, s)| {
                let title_ranges = matches_in(&head.title, &query);
                let piece = match query.find(s) {
                    Some(found) => excerpt(s, found),
                    None if title_ranges.is_empty() => return None,
                    None => String::new(),
                };
                let ranges = matches_in(&piece, &query);
                Some(Hit {
                    head: head.clone(),
                    piece,
                    at: ranges.first().cloned().unwrap_or_default(),
                    ranges,
                    title_ranges,
                    when: head.changed,
                })
            })
            .take(limit.min(40))
            .collect()
    }
}

fn one_line(text: &str) -> String {
    super::prose::visible(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn matches_in(text: &str, query: &regex::Regex) -> Vec<std::ops::Range<usize>> {
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut letters = text.grapheme_indices(true);
    let (mut start, mut end) = (0, 0);
    for hit in query.find_iter(text) {
        while end <= hit.start() {
            let Some((i, g)) = letters.next() else {
                return ranges;
            };
            start = i;
            end = i + g.len();
        }
        while end < hit.end() {
            let Some((i, g)) = letters.next() else {
                return ranges;
            };
            end = i + g.len();
        }
        if let Some(last) = ranges.last_mut().filter(|last| last.end > start) {
            last.end = end;
        } else {
            ranges.push(start..end);
        }
    }
    ranges
}

fn excerpt(text: &str, hit: regex::Match<'_>) -> String {
    let first = text[..hit.start()].rfind('\n').map_or(0, |i| i + 1);
    let line = text[first..].split('\n').next().unwrap_or_default();
    let start = line
        .grapheme_indices(true)
        .find(|(i, g)| i + g.len() > hit.start() - first)
        .map_or(0, |(i, _)| i);
    let mut end = start;
    let mut width = 0;
    for g in line[start..].graphemes(true) {
        if end >= hit.end() - first {
            break;
        }
        end += g.len();
        width += 1;
    }
    let spare = 80usize.saturating_sub(width);
    let right = line[end..].graphemes(true).take(spare).count();
    let left = (spare / 2).max(spare - right);
    let (used, start) = line[..start]
        .grapheme_indices(true)
        .rev()
        .take(left)
        .enumerate()
        .last()
        .map_or((0, start), |(n, (at, _))| (n + 1, at));
    let end = line[end..]
        .grapheme_indices(true)
        .nth(spare - used)
        .map_or(line.len(), |(i, _)| end + i);
    line[start..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn head() -> Head {
        Head::new(
            "dev",
            ChatId::new().unwrap(),
            &NewChat::new(Provider::Claude, "start"),
            SystemTime::UNIX_EPOCH,
        )
    }

    #[test]
    fn a_match_keeps_the_whole_emoji_or_accented_letter() {
        let mut h = head();
        h.title = "a👨‍👩‍👧e\u{301}".into();
        let mut index = Index::default();
        index.insert(
            h.clone(),
            &[Item::Agent(Said {
                text: h.title.clone(),
                ..Said::default()
            })],
        );
        for (query, whole) in [("👩", "👨‍👩‍👧"), ("e", "e\u{301}")] {
            let hit = index.find(query, 1).pop().unwrap();
            assert_eq!(&hit.head.title[hit.title_ranges[0].clone()], whole);
            assert_eq!(&hit.piece[hit.at], whole);
        }
    }

    #[test]
    fn a_long_excerpt_does_not_cut_the_edges_of_a_flag() {
        let flags = "🇰🇷".repeat(80);
        let text = format!("{flags}a{flags}");
        let found = regex::Regex::new("a").unwrap().find(&text).unwrap();
        let piece = excerpt(&text, found);
        assert!(piece.starts_with("🇰🇷") && piece.ends_with("🇰🇷"));
    }

    #[test]
    fn the_worker_receives_only_changes_and_can_combine_them_before_saving() {
        let h = head();
        let mut talk = Talk::new(h.provider, Rights::default());
        talk.say("start");
        for _ in 0..4000 {
            talk.on(Event::Note(Note::Cut), h.made);
        }
        let _ = talk.delta(&h);
        talk.on(
            Event::Step(Step::new("s", What::Search("path".into()))),
            h.made,
        );
        let mut first = talk.delta(&h);
        assert_eq!(first.items.len(), 1);
        talk.on(
            Event::StepOutput {
                id: "s".into(),
                add: "second".into(),
            },
            h.made,
        );
        first.merge(talk.delta(&h));
        assert_eq!(first.items.len(), 1);
        assert!(matches!(first.items.get(&4001),Some(Item::Step(s)) if s.output.text=="second"));
        assert!(talk.delta(&h).items.is_empty());
    }

    #[test]
    fn a_chat_saved_during_manual_control_recovers_all_messages_without_control_notes() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path()).unwrap();
        let mut h = head();
        let mut writer = store.lock("dev", &h.chat, "window").unwrap().unwrap();
        h.phase = Phase::Working;
        let mut shown = Shown {
            phase: Phase::Working,
            ..Shown::default()
        };
        for n in 0..3 {
            shown.items.push(Item::Note(Note::Cut));
            shown.items.push(Item::Person(Said {
                text: n.to_string(),
                ..Said::default()
            }));
        }
        writer.save(&h, &shown).unwrap();
        let mut old = std::fs::read_to_string(&writer.path)
            .unwrap()
            .replace("Working", "Held");
        for name in ["Held", "Interrupted", "Resumed"] {
            old = old.replacen("Cut", name, 1);
        }
        std::fs::write(&writer.path, old).unwrap();
        drop(writer);
        assert_eq!(store.follow("dev", &h.chat).unwrap().shown.items.len(), 3);
        let mut writer = store.lock("dev", &h.chat, "window").unwrap().unwrap();
        let mut saved = writer.history().unwrap();
        assert_eq!(saved.shown.phase, Phase::Ended(EndOf::Lost));
        saved.shown.items.push(Item::Note(Note::Cut));
        writer.save(&saved.head, &saved.shown).unwrap();
        let items = writer.history().unwrap().shown.items;
        for (n, item) in items.iter().take(3).enumerate() {
            assert!(matches!(item,Item::Person(line) if line.text == n.to_string()));
        }
        assert_eq!(items.len(), 5);
    }

    #[test]
    fn a_failed_append_rolls_back_even_the_lines_written_before_the_error() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path()).unwrap();
        let mut head = head();
        let mut held = store.lock("dev", &head.chat, "window").unwrap().unwrap();
        held.save(&head, &Shown::default()).unwrap();
        let before = held.path.metadata().unwrap().len();
        held.items.push(Item::Note(Note::Cut));
        held.items.push(Item::Note(Note::Program("x".repeat(LINE))));
        held.dirty.extend([0, 1]);
        head.phase = Phase::Working;
        assert!(
            held.update(Delta {
                head,
                items: BTreeMap::new(),
                len: 2,
                rewrite: false
            })
            .is_err()
        );
        assert_eq!(held.path.metadata().unwrap().len(), before);
        assert_eq!(held.history().unwrap().head.phase, Phase::Idle);
    }
}
