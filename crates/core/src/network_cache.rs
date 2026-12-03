//! Previous complete SMB directory contents, never a substitute for live filesystem access.

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};

use crate::entry::{Entry, EntryKind};

/// Aggregate raw-entry budget, including captures held by the writer.
pub const MAX_ENTRIES: usize = 50_000;
const MAX_KEYS: usize = 32;
const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;
const MAX_DISK_BYTES: u64 = 128 * 1024 * 1024;
const VERSION: u32 = 1;
const LOCK_NAME: &str = ".network-dirs.lock";
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Bounded, shareable snapshots; construction and admission do no disk I/O.
pub struct NetworkCache {
    shared: Arc<Shared>,
}

struct Shared {
    directory: Option<PathBuf>,
    state: Mutex<State>,
    drained: Condvar,
}

#[derive(Default)]
struct State {
    records: VecDeque<MemoryRecord>,
    revision: u64,
    active: Option<MemoryRecord>,
    running: bool,
    closed: bool,
}

#[derive(Clone)]
struct MemoryRecord {
    key: String,
    revision: u64,
    stamp: Stamp,
    entries: Option<Arc<Vec<Entry>>>,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp {
    started: SystemTime,
    // An invalidation wins ties, even if the old request finishes afterwards.
    tombstone: bool,
    captured: SystemTime,
}

impl MemoryRecord {
    fn len(&self) -> usize {
        self.entries.as_ref().map_or(0, |entries| entries.len())
    }
}

impl State {
    fn retained_entries(&self) -> usize {
        let active = self.active.as_ref().filter(|active| {
            !self
                .records
                .iter()
                .any(|record| record.revision == active.revision)
        });
        self.records.iter().map(MemoryRecord::len).sum::<usize>()
            + active.map_or(0, MemoryRecord::len)
    }

    fn admit(&mut self, mut record: MemoryRecord) -> bool {
        if self.closed
            || self
                .records
                .iter()
                .any(|old| old.key == record.key && old.stamp >= record.stamp)
            || record.len() + self.active.as_ref().map_or(0, MemoryRecord::len) > MAX_ENTRIES
        {
            return false;
        }
        self.records.retain(|old| old.key != record.key);
        self.revision += 1;
        record.revision = self.revision;
        self.records.push_back(record);
        while self.records.len() > MAX_KEYS || self.retained_entries() > MAX_ENTRIES {
            let evict = self.records.iter().position(|old| {
                self.active
                    .as_ref()
                    .is_none_or(|active| active.key != old.key)
            });
            if let Some(index) = evict {
                self.records.remove(index);
            } else {
                return false;
            }
        }
        true
    }
}

impl Default for NetworkCache {
    fn default() -> Self {
        Self::new(None)
    }
}

impl NetworkCache {
    /// `None` keeps the store memory-only, including its invalidation markers.
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self {
            shared: Arc::new(Shared {
                directory,
                state: Mutex::default(),
                drained: Condvar::new(),
            }),
        }
    }

    /// Lexically normalizes resolved SMB directories, excluding bare servers, drives, devices and WebDAV.
    pub fn key(unc: &Path) -> Option<String> {
        key(unc)
    }

    /// May read local disk; call only from a listing worker, never the UI thread.
    pub fn get(&self, key: &str) -> Option<Arc<Vec<Entry>>> {
        if !valid_key(key) {
            return None;
        }
        let revision = {
            let state = self.shared.state.lock();
            if let Some(record) = state.records.iter().find(|record| record.key == key) {
                return record.entries.as_ref().map(Arc::clone);
            }
            state.revision
        };
        let directory = self.shared.directory.as_ref()?;
        let stored = read_record(&directory.join(record_name(key)))?;
        if stored.key != key {
            return None;
        }
        self.restore(stored.into_memory()?, revision)
    }

    fn restore(&self, record: MemoryRecord, observed: u64) -> Option<Arc<Vec<Entry>>> {
        let mut state = self.shared.state.lock();
        if let Some(current) = state
            .records
            .iter()
            .find(|current| current.key == record.key)
        {
            return current.entries.as_ref().map(Arc::clone);
        }
        // Even an intervening eviction can hide a newer admission or invalidation.
        if state.revision != observed {
            return None;
        }
        let entries = record.entries.as_ref().map(Arc::clone);
        let admitted = state.admit(record);
        drop(state);
        admitted.then_some(entries).flatten()
    }

    /// Admits complete raw entries after live publication; `still_current` runs under the store lock.
    pub fn put(
        &self,
        key: &str,
        entries: Arc<Vec<Entry>>,
        started: SystemTime,
        still_current: impl FnOnce() -> bool,
    ) {
        if !valid_key(key) || !valid_entries(&entries) {
            return;
        }
        let entries = raw_entries(entries);
        let mut state = self.shared.state.lock();
        if !still_current() {
            return;
        }
        let admitted = state.admit(MemoryRecord {
            key: key.to_owned(),
            revision: 0,
            stamp: Stamp {
                started,
                tombstone: false,
                captured: SystemTime::now(),
            },
            entries: Some(entries),
            dirty: self.shared.directory.is_some(),
        });
        let launch = admitted && self.shared.directory.is_some() && !state.running;
        if launch {
            state.running = true;
        }
        drop(state);
        if launch {
            start_writer(&self.shared);
        }
    }

    /// Tombstones older captures only if `still_current` succeeds under the store lock.
    pub fn invalidate(&self, key: &str, started: SystemTime, still_current: impl FnOnce() -> bool) {
        if !valid_key(key) {
            return;
        }
        let mut state = self.shared.state.lock();
        if !still_current() {
            return;
        }
        let admitted = state.admit(MemoryRecord {
            key: key.to_owned(),
            revision: 0,
            stamp: Stamp {
                started,
                tombstone: true,
                captured: SystemTime::now(),
            },
            entries: None,
            dirty: self.shared.directory.is_some(),
        });
        let launch = admitted && self.shared.directory.is_some() && !state.running;
        if launch {
            state.running = true;
        }
        drop(state);
        if launch {
            start_writer(&self.shared);
        }
    }

    /// Waits for currently scheduled writes, for deterministic integration tests only.
    #[doc(hidden)]
    pub fn flush(&self) {
        let mut state = self.shared.state.lock();
        while state.running {
            self.shared.drained.wait(&mut state);
        }
    }
}

impl Drop for NetworkCache {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock();
        state.closed = true;
        state.records.clear();
        // No join: an in-progress disk call may outlive the last service.
    }
}

/// Lexical SMB identity; callers resolve mapped drives before calling this function.
pub fn key(unc: &Path) -> Option<String> {
    let text = unc.to_str()?.replace('/', "\\");
    let rest = if let Some(verbatim) = text.strip_prefix("\\\\?\\") {
        if !verbatim.get(..4)?.eq_ignore_ascii_case("unc\\") {
            return None;
        }
        &verbatim[4..]
    } else {
        text.strip_prefix("\\\\")?
    };
    let parts: Vec<_> = rest.split('\\').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2
        || parts
            .iter()
            .any(|part| !valid_name(part) || part.contains(['?', '*', '"', '<', '>', '|']))
        || parts[0].contains('@')
        || parts[1].eq_ignore_ascii_case("davwwwroot")
    {
        return None;
    }
    Some(format!("\\\\{}", parts.join("\\").to_lowercase()))
}

fn valid_key(value: &str) -> bool {
    key(Path::new(value)).is_some_and(|normalized| normalized == value)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['\\', '/', '\0', ':'])
}

fn valid_entries(entries: &[Entry]) -> bool {
    if entries.len() > MAX_ENTRIES {
        return false;
    }
    let mut names = HashSet::with_capacity(entries.len());
    entries
        .iter()
        .all(|entry| valid_name(&entry.name) && names.insert(entry.name.as_ref()))
}

fn raw_entries(entries: Arc<Vec<Entry>>) -> Arc<Vec<Entry>> {
    if entries
        .iter()
        .all(|entry| entry.shown.is_none() && entry.collation.get().is_none())
    {
        return entries;
    }
    Arc::new(
        entries
            .iter()
            .map(|entry| {
                Entry::new(
                    Arc::clone(&entry.name),
                    entry.kind,
                    entry.size,
                    entry.modified,
                    entry.attributes,
                )
                .with_created(entry.created)
            })
            .collect(),
    )
}

fn start_writer(shared: &Arc<Shared>) {
    let worker = Arc::clone(shared);
    if std::thread::Builder::new()
        .name("network-cache".into())
        .spawn(move || write_pending(&worker))
        .is_err()
    {
        let mut state = shared.state.lock();
        state.running = false;
        for record in &mut state.records {
            record.dirty = false;
        }
        drop(state);
        shared.drained.notify_all();
    }
}

fn write_pending(shared: &Shared) {
    loop {
        let record = {
            let mut state = shared.state.lock();
            let next = state.records.iter_mut().find(|record| record.dirty);
            let Some(next) = next else {
                state.running = false;
                drop(state);
                shared.drained.notify_all();
                return;
            };
            next.dirty = false;
            let record = next.clone();
            state.active = Some(record.clone());
            record
        };
        if let Some(directory) = &shared.directory {
            let _ = publish(directory, &record);
        }
        // Release the worker's capture before releasing its budget reservation.
        drop(record);
        shared.state.lock().active = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTime {
    before_epoch: bool,
    seconds: u64,
    nanos: u32,
}

impl StoredTime {
    fn new(time: SystemTime) -> Self {
        let (before_epoch, duration) = match time.duration_since(UNIX_EPOCH) {
            Ok(duration) => (false, duration),
            Err(error) => (true, error.duration()),
        };
        Self {
            before_epoch,
            seconds: duration.as_secs(),
            nanos: duration.subsec_nanos(),
        }
    }

    fn time(self) -> Option<SystemTime> {
        if self.nanos >= 1_000_000_000
            || (self.before_epoch && self.seconds == 0 && self.nanos == 0)
        {
            return None;
        }
        let duration = Duration::new(self.seconds, self.nanos);
        let time = if self.before_epoch {
            UNIX_EPOCH.checked_sub(duration)
        } else {
            UNIX_EPOCH.checked_add(duration)
        }?;
        // Some platforms have coarser timestamp precision; never silently round input.
        (Self::new(time) == self).then_some(time)
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum StoredKind {
    File,
    Dir,
    Link { is_dir: bool },
}

impl From<EntryKind> for StoredKind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::File => Self::File,
            EntryKind::Dir => Self::Dir,
            EntryKind::Link { is_dir } => Self::Link { is_dir },
        }
    }
}

impl From<StoredKind> for EntryKind {
    fn from(kind: StoredKind) -> Self {
        match kind {
            StoredKind::File => Self::File,
            StoredKind::Dir => Self::Dir,
            StoredKind::Link { is_dir } => Self::Link { is_dir },
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredEntry<'a> {
    name: Cow<'a, str>,
    kind: StoredKind,
    size: u64,
    modified: Option<StoredTime>,
    created: Option<StoredTime>,
    attributes: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum StoredData<'a> {
    Snapshot {
        count: usize,
        entries: Vec<StoredEntry<'a>>,
    },
    Tombstone,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRecord<'a> {
    version: u32,
    key: Cow<'a, str>,
    started: StoredTime,
    captured: StoredTime,
    data: StoredData<'a>,
}

impl<'a> StoredRecord<'a> {
    fn new(record: &'a MemoryRecord) -> Self {
        Self {
            version: VERSION,
            key: Cow::Borrowed(&record.key),
            started: StoredTime::new(record.stamp.started),
            captured: StoredTime::new(record.stamp.captured),
            data: record
                .entries
                .as_ref()
                .map_or(StoredData::Tombstone, |entries| StoredData::Snapshot {
                    count: entries.len(),
                    entries: entries
                        .iter()
                        .map(|entry| StoredEntry {
                            name: Cow::Borrowed(&entry.name),
                            kind: entry.kind.into(),
                            size: entry.size,
                            modified: entry.modified.map(StoredTime::new),
                            created: entry.created.map(StoredTime::new),
                            attributes: entry.attributes,
                        })
                        .collect(),
                }),
        }
    }

    fn stamp(&self) -> Option<Stamp> {
        Some(Stamp {
            started: self.started.time()?,
            tombstone: matches!(self.data, StoredData::Tombstone),
            captured: self.captured.time()?,
        })
    }

    fn valid(&self) -> bool {
        if self.version != VERSION || !valid_key(&self.key) || self.stamp().is_none() {
            return false;
        }
        match &self.data {
            StoredData::Tombstone => true,
            StoredData::Snapshot { count, entries } => {
                if *count != entries.len() || *count > MAX_ENTRIES {
                    return false;
                }
                let mut names = HashSet::with_capacity(entries.len());
                entries.iter().all(|entry| {
                    valid_name(&entry.name)
                        && names.insert(entry.name.as_ref())
                        && entry.modified.is_none_or(|time| time.time().is_some())
                        && entry.created.is_none_or(|time| time.time().is_some())
                })
            }
        }
    }

    fn into_memory(self) -> Option<MemoryRecord> {
        let stamp = self.stamp()?;
        let entries = match self.data {
            StoredData::Tombstone => None,
            StoredData::Snapshot { entries, .. } => Some(Arc::new(
                entries
                    .into_iter()
                    .map(|entry| {
                        Entry::new(
                            entry.name.into_owned(),
                            entry.kind.into(),
                            entry.size,
                            entry.modified.and_then(StoredTime::time),
                            entry.attributes,
                        )
                        .with_created(entry.created.and_then(StoredTime::time))
                    })
                    .collect(),
            )),
        };
        Some(MemoryRecord {
            key: self.key.into_owned(),
            revision: 0,
            stamp,
            entries,
            dirty: false,
        })
    }
}

fn record_name(key: &str) -> String {
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("netdir-{hash:016x}.json")
}

fn owned_record(name: &str) -> bool {
    name.strip_prefix("netdir-")
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|hash| {
            hash.len() == 16
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn owned_temp(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".tmp") else {
        return false;
    };
    let mut parts = rest.rsplitn(3, '.');
    let sequence = parts
        .next()
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse::<u64>().ok());
    let pid = parts
        .next()
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse::<u32>().ok());
    sequence.is_some() && pid.is_some() && parts.next().is_some_and(owned_record)
}

fn read_record(path: &Path) -> Option<StoredRecord<'static>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_RECORD_BYTES as u64 {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_RECORD_BYTES {
        return None;
    }
    let record: StoredRecord<'static> = serde_json::from_slice(&bytes).ok()?;
    record.valid().then_some(record)
}

struct BoundedBytes(Vec<u8>);

impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_RECORD_BYTES - self.0.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "directory cache record too large",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn publish(directory: &Path, record: &MemoryRecord) -> io::Result<()> {
    let mut bytes = BoundedBytes(Vec::new());
    serde_json::to_writer(&mut bytes, &StoredRecord::new(record))?;
    fs::create_dir_all(directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(LOCK_NAME))?;
    lock.try_lock()?;
    let destination = directory.join(record_name(&record.key));
    if let Some(old) = read_record(&destination)
        && (old.key != record.key || old.stamp().is_some_and(|stamp| stamp >= record.stamp))
    {
        return Ok(());
    }
    prune(directory, &destination, bytes.0.len() as u64)?;
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = directory.join(format!(
        "{}.{}.{sequence}.tmp",
        record_name(&record.key),
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(&bytes.0)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &destination)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    drop(lock);
    result
}

fn prune(directory: &Path, destination: &Path, incoming_bytes: u64) -> io::Result<()> {
    let mut files = Vec::new();
    let mut total = incoming_bytes;
    for item in fs::read_dir(directory)? {
        let item = item?;
        if !item.file_type()?.is_file() {
            continue;
        }
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if owned_temp(name) {
            // All publishers create temporary files under the same OS lock.
            fs::remove_file(item.path())?;
        } else if owned_record(name) && item.path() != destination {
            let metadata = item.metadata()?;
            total = total.saturating_add(metadata.len());
            files.push((
                metadata.modified().unwrap_or(UNIX_EPOCH),
                item.path(),
                metadata.len(),
            ));
        }
    }
    files.sort_unstable();
    let mut count = files.len() + 1;
    for (_, path, length) in files {
        if count <= MAX_KEYS && total <= MAX_DISK_BYTES {
            break;
        }
        fs::remove_file(path)?;
        total = total.saturating_sub(length);
        count -= 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::sync::{Barrier, mpsc};

    const KEY: &str = r"\\server\share\parent";

    fn started(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn entries(count: usize) -> Arc<Vec<Entry>> {
        Arc::new(
            (0..count)
                .map(|index| Entry::new(format!("{index:05}"), EntryKind::Dir, 0, None, 0))
                .collect(),
        )
    }

    fn named(name: &str) -> Arc<Vec<Entry>> {
        Arc::new(vec![Entry::new(name, EntryKind::Dir, 0, None, 0)])
    }

    fn capture(key: &str, values: Option<Arc<Vec<Entry>>>, seconds: u64) -> MemoryRecord {
        MemoryRecord {
            key: key.to_owned(),
            revision: 0,
            stamp: Stamp {
                started: started(seconds),
                tombstone: values.is_none(),
                captured: started(seconds + 1),
            },
            entries: values,
            dirty: false,
        }
    }

    fn stored_value() -> serde_json::Value {
        serde_json::to_value(StoredRecord::new(&capture(KEY, Some(named("30272")), 1))).unwrap()
    }

    fn assert_names(cache: &NetworkCache, key: &str, names: &[&str]) {
        let found = cache.get(key).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|entry| entry.name.as_ref())
                .collect::<Vec<_>>(),
            names
        );
    }

    fn disk_files(directory: &Path) -> Vec<PathBuf> {
        fs::read_dir(directory)
            .unwrap()
            .map(Result::unwrap)
            .filter(|item| {
                item.file_name().to_str().is_some_and(owned_record)
                    && item.file_type().unwrap().is_file()
            })
            .map(|item| item.path())
            .collect()
    }

    #[test]
    fn ordinary_verbatim_separator_and_case_aliases_share_a_key() {
        for path in [
            r"\\Server\Share\Parent",
            r"\\server\share\parent\\",
            "//SERVER/Share/Parent/",
            r"\\?\UNC\server\share\parent",
            r"\\?\uNc\Server\Share\\Parent\",
        ] {
            assert_eq!(key(Path::new(path)).as_deref(), Some(KEY), "{path}");
            assert_eq!(NetworkCache::key(Path::new(path)).as_deref(), Some(KEY));
        }
        assert_eq!(
            key(Path::new(r"\\SERVER\Share\")).as_deref(),
            Some(r"\\server\share")
        );
        assert_eq!(
            key(Path::new(r"\\Server\共享\ÄBC\")).as_deref(),
            Some(r"\\server\共享\äbc")
        );
        assert_ne!(
            key(Path::new(r"\\server\old\parent")),
            key(Path::new(r"\\server\new\parent"))
        );
    }

    #[test]
    fn only_resolved_smb_directories_have_keys() {
        for path in [
            "",
            "relative",
            r"C:\local",
            r"Y:\mapped",
            r"\\server",
            r"\\server\",
            r"\\?\C:\local",
            r"\\.\pipe\thing",
            r"\\?\Volume{abc}\thing",
            "sftp://host/share",
            "https://host/share",
            "webdav://host/share",
            r"\\host@SSL\DavWWWRoot\folder",
            r"\\host@80\share",
            r"\\host\DavWWWRoot",
            r"\\server\share\..\child",
            r"\\server\share\.\child",
            r"\\server\share\child:stream",
            r"\\server\share\*",
            "\\\\server\\share\\bad\0name",
        ] {
            assert!(key(Path::new(path)).is_none(), "{path:?}");
        }
    }

    #[test]
    fn memory_keeps_hidden_raw_entries_without_runtime_decoration() {
        let cache = NetworkCache::default();
        let decorated = Entry::new("UPPER", EntryKind::File, 91, None, 2)
            .with_shown(Some(Arc::from("localized")));
        let _ = decorated.collation.set(Arc::from([7_u8, 8]));
        cache.put(KEY, Arc::new(vec![decorated]), started(1), || true);
        let restored = cache.get(KEY).unwrap();
        assert_eq!(restored.len(), 1);
        assert!(restored[0].is_hidden());
        assert_eq!(&*restored[0].sort_key, "upper");
        assert!(restored[0].shown.is_none());
        assert!(restored[0].collation.get().is_none());
        assert!(restored[0].concealed_with(false, false, false));
        assert!(!restored[0].concealed_with(true, false, false));
    }

    #[test]
    fn cancellation_is_checked_under_the_admission_lock() {
        let cache = NetworkCache::default();
        cache.put(KEY, named("old"), started(1), || true);
        cache.put(KEY, named("cancelled"), started(2), || {
            assert!(cache.shared.state.try_lock().is_none());
            false
        });
        assert_names(&cache, KEY, &["old"]);
    }

    #[test]
    fn invalidation_cancellation_is_checked_under_the_admission_lock() {
        let cache = NetworkCache::default();
        cache.put(KEY, named("complete"), started(1), || true);
        let revision = cache.shared.state.lock().revision;
        let mut checked = false;
        cache.invalidate(KEY, started(2), || {
            checked = true;
            assert!(cache.shared.state.try_lock().is_none());
            false
        });
        assert!(checked);
        assert_names(&cache, KEY, &["complete"]);
        let state = cache.shared.state.lock();
        assert_eq!(state.revision, revision);
        assert_eq!(state.records.len(), 1);
        assert_eq!(state.records[0].revision, revision);
        assert!(!state.records[0].dirty);
        assert!(!state.running);
        drop(state);
    }

    #[test]
    fn an_invalidation_cancelled_before_admission_preserves_the_new_generation() {
        let cache = NetworkCache::default();
        let current = AtomicU64::new(1);
        let (enter, entered) = mpsc::channel();
        let (waiting, wait) = mpsc::channel();
        std::thread::scope(|scope| {
            let cache = &cache;
            let current = &current;
            let invalidation = scope.spawn(move || {
                entered.recv().unwrap();
                // Generation 1 passed its caller's check, but admission is still locked.
                assert_eq!(current.load(Ordering::SeqCst), 1);
                assert!(cache.shared.state.try_lock().is_none());
                waiting.send(()).unwrap();
                cache.invalidate(KEY, started(1), || current.load(Ordering::SeqCst) == 1);
            });
            // Equal stamps favor tombstones unless admission checks the generation again.
            cache.put(KEY, named("generation2"), started(1), || {
                enter.send(()).unwrap();
                wait.recv().unwrap();
                current.store(2, Ordering::SeqCst);
                true
            });
            invalidation.join().unwrap();
        });
        assert_names(&cache, KEY, &["generation2"]);
        assert_eq!(cache.shared.state.lock().revision, 1);
    }

    #[test]
    fn invalid_names_duplicates_and_over_limit_captures_do_not_replace_complete_data() {
        let cache = NetworkCache::default();
        cache.put(KEY, named("complete"), started(1), || true);
        for name in [
            "",
            ".",
            "..",
            "/absolute",
            r"\absolute",
            "a/b",
            r"a\b",
            "a\0b",
            "a:stream",
        ] {
            cache.put(KEY, named(name), started(2), || true);
            assert_names(&cache, KEY, &["complete"]);
        }
        cache.put(
            KEY,
            Arc::new(vec![named("duplicate")[0].clone(); 2]),
            started(2),
            || true,
        );
        cache.put(KEY, entries(MAX_ENTRIES + 1), started(2), || true);
        cache.put(
            r"\\SERVER\share\parent",
            named("wrong key"),
            started(2),
            || true,
        );
        assert_names(&cache, KEY, &["complete"]);
    }

    #[test]
    fn memory_enforces_aggregate_entry_and_key_limits() {
        let cache = NetworkCache::default();
        cache.put(KEY, entries(30_000), started(1), || true);
        let other = r"\\server\share\other";
        cache.put(other, entries(25_000), started(2), || true);
        assert!(cache.get(KEY).is_none());
        assert_eq!(cache.get(other).unwrap().len(), 25_000);
        for index in 0..=MAX_KEYS {
            cache.put(
                &format!(r"\\server\share\{index}"),
                entries(0),
                started(3),
                || true,
            );
        }
        let state = cache.shared.state.lock();
        assert_eq!(state.records.len(), MAX_KEYS);
        assert_eq!(state.retained_entries(), 0);
        assert!(
            !state
                .records
                .iter()
                .any(|record| record.key == r"\\server\share\0")
        );
        drop(state);
    }

    #[test]
    fn queued_captures_coalesce_and_share_the_active_writer_budget() {
        let directory = tempfile::tempdir().unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        // Freeze dispatch without an actual thread; drive it explicitly after checking the queue.
        cache.shared.state.lock().running = true;
        cache.put(KEY, entries(20_000), started(1), || true);
        {
            let mut state = cache.shared.state.lock();
            state.active = Some(state.records[0].clone());
        }
        for second in 2..6 {
            cache.put(KEY, entries(20_000), started(second), || true);
            let state = cache.shared.state.lock();
            assert_eq!(state.records.len(), 1);
            assert_eq!(state.retained_entries(), 40_000);
        }
        cache.put(KEY, entries(31_000), started(6), || true);
        assert_eq!(cache.get(KEY).unwrap().len(), 20_000);
        for index in 0..40 {
            cache.put(
                &format!(r"\\server\share\{index}"),
                entries(1_000),
                started(7),
                || true,
            );
            let state = cache.shared.state.lock();
            assert!(state.records.len() <= MAX_KEYS);
            assert!(state.retained_entries() <= MAX_ENTRIES);
            assert!(state.records.iter().any(|record| record.key == KEY));
            drop(state);
        }
        cache.shared.state.lock().active = None;
        write_pending(&cache.shared);
        cache.flush();
        assert!(disk_files(directory.path()).len() <= MAX_KEYS);
    }

    #[test]
    fn full_entry_fidelity_survives_reopening_without_collation_or_display_names() {
        let directory = tempfile::tempdir().unwrap();
        let before = UNIX_EPOCH - Duration::new(11_644_473_599, 123_456_700);
        let after = UNIX_EPOCH + Duration::new(1_700_000_000, 987_654_300);
        let source = Arc::new(vec![
            Entry::new("30272", EntryKind::Dir, 0, Some(before), 0x12)
                .with_created(Some(UNIX_EPOCH)),
            Entry::new("文档.TXT", EntryKind::File, u64::MAX, Some(after), u32::MAX)
                .with_created(Some(before)),
            Entry::new(
                "directory-link",
                EntryKind::Link { is_dir: true },
                0,
                None,
                0x410,
            ),
            Entry::new(
                "file-link",
                EntryKind::Link { is_dir: false },
                0,
                Some(UNIX_EPOCH),
                0x400,
            )
            .with_shown(Some(Arc::from("not persisted"))),
        ]);
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        cache.put(KEY, Arc::clone(&source), started(1), || true);
        cache.flush();
        drop(cache);
        let reopened = NetworkCache::new(Some(directory.path().to_owned()));
        let restored = reopened.get(KEY).unwrap();
        for (old, new) in source.iter().zip(restored.iter()) {
            assert_eq!(old.name, new.name);
            assert_eq!(old.kind, new.kind);
            assert_eq!(old.size, new.size);
            assert_eq!(old.modified, new.modified);
            assert_eq!(old.created, new.created);
            assert_eq!(old.attributes, new.attributes);
            assert_eq!(new.sort_key.as_ref(), new.name.to_lowercase());
            assert!(new.shown.is_none());
            assert!(new.collation.get().is_none());
        }
        assert_eq!(restored.len(), source.len());
        let text = fs::read_to_string(directory.path().join(record_name(KEY))).unwrap();
        for field in ["sort_key", "collation", "shown", "not persisted"] {
            assert!(!text.contains(field));
        }
    }

    #[test]
    fn an_empty_snapshot_is_not_a_tombstone() {
        let directory = tempfile::tempdir().unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        cache.put(KEY, entries(0), started(1), || true);
        cache.flush();
        let reopened = NetworkCache::new(Some(directory.path().to_owned()));
        assert!(reopened.get(KEY).unwrap().is_empty());
        cache.invalidate(KEY, started(2), || true);
        cache.flush();
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
    }

    #[test]
    fn malformed_records_are_misses() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(record_name(KEY));
        let invalid = [
            ("/version", serde_json::json!(VERSION + 1)),
            ("/key", serde_json::json!(r"\\other\share\parent")),
            ("/key", serde_json::json!(r"\\SERVER\share\parent")),
            ("/data/count", serde_json::json!(2)),
            ("/data/count", serde_json::json!(MAX_ENTRIES + 1)),
            ("/data/entries/0/name", serde_json::json!("..")),
            ("/data/entries/0/name", serde_json::json!("a:stream")),
            ("/data/entries/0/name", serde_json::json!("a/b")),
            ("/data/entries/0/name", serde_json::json!("a\0b")),
            ("/data/entries/0/kind", serde_json::json!("unknown")),
            ("/started/nanos", serde_json::json!(1_000_000_000_u32)),
            ("/captured/seconds", serde_json::json!(u64::MAX)),
            (
                "/data/entries/0/modified",
                serde_json::json!({"before_epoch": false, "seconds": u64::MAX, "nanos": 0}),
            ),
            (
                "/data/entries/0/created",
                serde_json::json!({"before_epoch": true, "seconds": 0, "nanos": 0}),
            ),
        ];
        for (pointer, replacement) in invalid {
            let mut value = stored_value();
            *value.pointer_mut(pointer).unwrap() = replacement;
            fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            assert!(
                NetworkCache::new(Some(directory.path().to_owned()))
                    .get(KEY)
                    .is_none(),
                "{pointer}"
            );
        }
        for bytes in [b"".as_slice(), b"{", b"null", b"[]", b"not json", b"{}"] {
            fs::write(&path, bytes).unwrap();
            assert!(
                NetworkCache::new(Some(directory.path().to_owned()))
                    .get(KEY)
                    .is_none()
            );
        }
        let mut duplicate = stored_value();
        let child = duplicate["data"]["entries"][0].clone();
        duplicate["data"]["entries"]
            .as_array_mut()
            .unwrap()
            .push(child);
        duplicate["data"]["count"] = serde_json::json!(2);
        fs::write(&path, serde_json::to_vec(&duplicate).unwrap()).unwrap();
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
    }

    #[test]
    fn an_oversized_disk_record_and_too_many_children_are_misses() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(record_name(KEY));
        File::create(&path)
            .unwrap()
            .set_len(MAX_RECORD_BYTES as u64 + 1)
            .unwrap();
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
        let record = capture(KEY, Some(entries(MAX_ENTRIES + 1)), 1);
        fs::write(
            &path,
            serde_json::to_vec(&StoredRecord::new(&record)).unwrap(),
        )
        .unwrap();
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
    }

    #[test]
    fn serialization_stops_at_the_record_byte_budget() {
        let mut bytes = BoundedBytes(Vec::new());
        bytes.write_all(&vec![b'x'; MAX_RECORD_BYTES]).unwrap();
        assert!(bytes.write_all(b"x").is_err());
        assert_eq!(bytes.0.len(), MAX_RECORD_BYTES);
        let directory = tempfile::tempdir().unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        cache.put(
            KEY,
            named(&"x".repeat(MAX_RECORD_BYTES)),
            started(1),
            || true,
        );
        cache.flush();
        assert!(!directory.path().join(record_name(KEY)).exists());
    }

    #[test]
    fn invalidation_and_request_start_order_win_over_late_completion() {
        let cache = NetworkCache::default();
        cache.put(KEY, named("new"), started(10), || true);
        cache.put(KEY, named("late old"), started(1), || true);
        cache.invalidate(KEY, started(2), || true);
        assert_names(&cache, KEY, &["new"]);
        cache.invalidate(KEY, started(10), || true);
        cache.put(KEY, named("same request"), started(10), || true);
        assert!(cache.get(KEY).is_none());
        cache.put(KEY, named("later request"), started(11), || true);
        assert_names(&cache, KEY, &["later request"]);
    }

    #[test]
    fn a_queued_invalidation_coalesces_and_blocks_delayed_disk_captures() {
        let directory = tempfile::tempdir().unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        cache.shared.state.lock().running = true;
        cache.put(KEY, named("old"), started(1), || true);
        let delayed = capture(KEY, Some(named("delayed")), 1);
        cache.invalidate(KEY, started(2), || true);
        cache.put(KEY, named("cancelled late"), started(1), || true);
        {
            let state = cache.shared.state.lock();
            assert_eq!(state.records.len(), 1);
            assert_eq!(state.retained_entries(), 0);
            assert!(state.records[0].stamp.tombstone);
            drop(state);
        }
        write_pending(&cache.shared);
        cache.flush();
        publish(directory.path(), &delayed).unwrap();
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
        let newer = capture(KEY, Some(named("fresh")), 3);
        publish(directory.path(), &newer).unwrap();
        publish(directory.path(), &delayed).unwrap();
        assert_names(
            &NetworkCache::new(Some(directory.path().to_owned())),
            KEY,
            &["fresh"],
        );
    }

    #[test]
    fn a_disk_load_cannot_replace_intervening_memory_or_resurrect_an_eviction() {
        let cache = NetworkCache::default();
        let observed = cache.shared.state.lock().revision;
        cache.put(KEY, named("new"), started(2), || true);
        let result = cache
            .restore(capture(KEY, Some(named("disk old")), 1), observed)
            .unwrap();
        assert_eq!(result[0].name.as_ref(), "new");
        cache.invalidate(KEY, started(3), || true);
        assert!(
            cache
                .restore(capture(KEY, Some(named("disk old")), 1), observed)
                .is_none()
        );
        for index in 0..MAX_KEYS {
            cache.invalidate(&format!(r"\\server\share\{index}"), started(4), || true);
        }
        assert!(
            cache
                .restore(capture(KEY, Some(named("disk old")), 1), observed)
                .is_none()
        );
    }

    #[test]
    fn independent_writers_obey_the_os_lock_and_an_existing_lock_file_is_harmless() {
        let directory = tempfile::tempdir().unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.path().join(LOCK_NAME))
            .unwrap();
        lock.try_lock().unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        cache.put(KEY, named("memory only"), started(1), || true);
        cache.flush();
        assert_names(&cache, KEY, &["memory only"]);
        assert!(!directory.path().join(record_name(KEY)).exists());
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
        drop(lock);
        cache.put(KEY, named("durable"), started(2), || true);
        cache.flush();
        assert_names(
            &NetworkCache::new(Some(directory.path().to_owned())),
            KEY,
            &["durable"],
        );
    }

    #[test]
    fn concurrent_stores_publish_complete_files_with_unique_temporary_names() {
        let directory = tempfile::tempdir().unwrap();
        let barrier = Arc::new(Barrier::new(3));
        std::thread::scope(|scope| {
            for worker in 0..2 {
                let barrier = Arc::clone(&barrier);
                let directory = directory.path();
                scope.spawn(move || {
                    let cache = NetworkCache::new(Some(directory.to_owned()));
                    barrier.wait();
                    for index in 0..10 {
                        let key = format!(r"\\server\share\{index}");
                        cache.put(
                            &key,
                            named(&format!("worker{worker}")),
                            started(worker + 1),
                            || true,
                        );
                        cache.flush();
                    }
                });
            }
            barrier.wait();
        });
        let files = disk_files(directory.path());
        assert!(!files.is_empty());
        assert!(files.len() <= MAX_KEYS);
        for path in files {
            let record = read_record(&path).unwrap();
            assert!(record.valid());
            assert_eq!(
                path.file_name().unwrap().to_str().unwrap(),
                record_name(&record.key)
            );
            let restored = record.into_memory().unwrap().entries.unwrap();
            assert_eq!(restored.len(), 1);
            assert!(matches!(restored[0].name.as_ref(), "worker0" | "worker1"));
        }
        assert!(
            !fs::read_dir(directory.path())
                .unwrap()
                .map(Result::unwrap)
                .any(|item| item.file_name().to_str().is_some_and(owned_temp))
        );
    }

    #[test]
    fn disk_key_eviction_counts_tombstones_and_protects_unrelated_files() {
        let directory = tempfile::tempdir().unwrap();
        let unrelated = directory.path().join("settings.json");
        fs::write(&unrelated, b"keep").unwrap();
        let foreign_temp = directory.path().join("netdir-unknown.json.1.2.tmp");
        fs::write(&foreign_temp, b"keep").unwrap();
        let nested = directory.path().join("netdir-0000000000000000.json");
        fs::create_dir(&nested).unwrap();
        let orphan = directory
            .path()
            .join(format!("{}.123.456.tmp", record_name(KEY)));
        fs::write(&orphan, b"unfinished").unwrap();
        let cache = NetworkCache::new(Some(directory.path().to_owned()));
        for index in 0..40 {
            cache.invalidate(
                &format!(r"\\server\share\{index}"),
                started(index + 1),
                || true,
            );
            cache.flush();
        }
        assert_eq!(disk_files(directory.path()).len(), MAX_KEYS);
        assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
        assert_eq!(fs::read(&foreign_temp).unwrap(), b"keep");
        assert!(nested.is_dir());
        assert!(!orphan.exists());
    }

    #[test]
    fn disk_byte_budget_prunes_oldest_owned_records() {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..9 {
            let path = directory.path().join(format!("netdir-{index:016x}.json"));
            let file = File::create(path).unwrap();
            file.set_len(MAX_RECORD_BYTES as u64).unwrap();
            file.set_times(FileTimes::new().set_modified(started(index + 1)))
                .unwrap();
        }
        publish(directory.path(), &capture(KEY, Some(named("new")), 20)).unwrap();
        let files = disk_files(directory.path());
        assert!(files.len() <= MAX_KEYS);
        assert!(
            files
                .iter()
                .map(|path| fs::metadata(path).unwrap().len())
                .sum::<u64>()
                <= MAX_DISK_BYTES
        );
        assert!(
            !directory
                .path()
                .join("netdir-0000000000000000.json")
                .exists()
        );
        assert!(
            !directory
                .path()
                .join("netdir-0000000000000001.json")
                .exists()
        );
        assert!(
            directory
                .path()
                .join("netdir-0000000000000008.json")
                .exists()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_atomic_replacement_keeps_the_old_destination() {
        use std::os::windows::fs::OpenOptionsExt;

        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join(record_name(KEY));
        publish(directory.path(), &capture(KEY, Some(named("old")), 1)).unwrap();
        let old_bytes = fs::read(&destination).unwrap();
        let held = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&destination)
            .unwrap();
        assert!(publish(directory.path(), &capture(KEY, Some(named("new")), 2)).is_err());
        assert_eq!(fs::read(&destination).unwrap(), old_bytes);
        assert!(
            !fs::read_dir(directory.path())
                .unwrap()
                .map(Result::unwrap)
                .any(|item| item.file_name().to_str().is_some_and(owned_temp))
        );
        drop(held);
    }

    #[test]
    fn owned_names_are_strict_and_stable() {
        assert_eq!(record_name(""), "netdir-cbf29ce484222325.json");
        assert!(owned_temp("netdir-0123456789abcdef.json.123.0.tmp"));
        for name in [
            "netdir-0123456789ABCDEF.json",
            "netdir-0123456789abcdef.json.backup",
            "netdir-0123456789abcdef.json.+123.0.tmp",
            "netdir-0123456789abcdef.json.1.2.tmp.backup",
            "netdir-0123456789abcdef.json.1..tmp",
            "netdir-0123456789abcdef.json.4294967296.0.tmp",
        ] {
            assert!(!owned_record(name));
            assert!(!owned_temp(name));
        }
    }

    #[test]
    fn publication_never_overwrites_a_valid_hash_collision() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join(record_name(KEY));
        let other = capture(r"\\other\share", Some(named("foreign key")), 1);
        let bytes = serde_json::to_vec(&StoredRecord::new(&other)).unwrap();
        fs::write(&destination, &bytes).unwrap();
        publish(directory.path(), &capture(KEY, Some(named("ours")), 2)).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), bytes);
        assert!(
            NetworkCache::new(Some(directory.path().to_owned()))
                .get(KEY)
                .is_none()
        );
    }

    #[test]
    fn unavailable_storage_is_a_miss_and_does_not_disable_memory() {
        let directory = tempfile::tempdir().unwrap();
        let not_directory = directory.path().join("file");
        fs::write(&not_directory, b"untouched").unwrap();
        let cache = NetworkCache::new(Some(not_directory.clone()));
        cache.put(KEY, named("memory"), started(1), || true);
        cache.flush();
        assert_names(&cache, KEY, &["memory"]);
        assert!(
            NetworkCache::new(Some(not_directory.clone()))
                .get(KEY)
                .is_none()
        );
        assert_eq!(fs::read(not_directory).unwrap(), b"untouched");
    }
}
