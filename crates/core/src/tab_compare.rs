//! Tab file comparison: matches regular files across two folders and verifies their contents
//! using single-pass streaming SHA-1, MD5, and CRC32 checksums.
//!
//! Pure domain logic operating on [`Fs`], never touching the UI thread.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use md5::Digest as _;

use crate::entry::Entry;
use crate::fs::Fs;
use crate::sort::natural_cmp;

/// Streaming read buffer size (256 KiB) for computing SHA-1, MD5, and CRC32 in one pass.
const HASH_CHUNK: usize = 256 * 1024;
/// Minimum elapsed time between throttled byte-progress notifications.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);
/// Minimum byte delta between throttled byte-progress notifications (1 MiB).
const PROGRESS_BYTES: u64 = 1024 * 1024;

/// Checksums of a single file, computed in one sequential read pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHashes {
    /// Lowercase hex SHA-1 digest (40 chars).
    pub sha1: String,
    /// Lowercase hex MD5 digest (32 chars).
    pub md5: String,
    /// Lowercase hex CRC32 digest (8 chars).
    pub crc32: String,
}

/// Checksums for both sides of a matched file pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairHashes {
    /// Digests of the left (source) tab's file.
    pub left: FileHashes,
    /// Digests of the right (target) tab's file.
    pub right: FileHashes,
}

/// Why two matched files differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffReason {
    /// File sizes differ; content cannot match (hashes skipped unless requested on demand).
    SizeMismatch,
    /// Same size, but at least one of SHA-1, MD5, or CRC32 differs.
    HashMismatch,
}

/// Comparison result for a single file across the two tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabFileStatus {
    /// Both sides have the file and SHA-1, MD5, and CRC32 all match.
    Same,
    /// Both sides have the file and they differ.
    Differs(DiffReason),
    /// Exists only in the left (source) tab's folder.
    OnlyLeft,
    /// Exists only in the right (target) tab's folder.
    OnlyRight,
    /// At least one side is an online-only cloud placeholder; skipped to avoid downloading.
    CloudPlaceholder,
    /// Reading one or both sides failed.
    Unreadable(String),
}

/// Comparison entry for one filename across the two tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedFile {
    /// Display name (the left side's spelling when present, otherwise the right side's).
    pub name: Arc<str>,
    /// Exact filename on the left side, if present.
    pub left_name: Option<Arc<str>>,
    /// Exact filename on the right side, if present.
    pub right_name: Option<Arc<str>>,
    /// File size on the left side in bytes, if present.
    pub left_size: Option<u64>,
    /// File size on the right side in bytes, if present.
    pub right_size: Option<u64>,
    /// Last modified timestamp on the left side, if known.
    pub left_modified: Option<SystemTime>,
    /// Last modified timestamp on the right side, if known.
    pub right_modified: Option<SystemTime>,
    /// Checksums of the left file, when computed.
    pub left_hashes: Option<FileHashes>,
    /// Checksums of the right file, when computed.
    pub right_hashes: Option<FileHashes>,
    /// Outcome for this file.
    pub status: TabFileStatus,
}

/// Aggregate counts for a completed tab file comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabCompareSummary {
    /// Total distinct entries in the result list.
    pub total: usize,
    /// Matched files whose SHA-1, MD5, and CRC32 all match.
    pub same: usize,
    /// Matched files that differ in size or hash.
    pub differs: usize,
    /// Files present only in the left tab.
    pub only_left: usize,
    /// Files present only in the right tab.
    pub only_right: usize,
    /// Matched pairs skipped because one or both sides are cloud placeholders.
    pub skipped_cloud: usize,
    /// Matched pairs that could not be read.
    pub unreadable: usize,
}

/// Live progress reported while hashing matched files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompareProgress {
    /// Matched equal-size files finished so far.
    pub done_files: usize,
    /// Total matched equal-size files to hash.
    pub total_files: usize,
    /// Bytes hashed so far across both sides.
    pub done_bytes: u64,
    /// Total bytes across both sides of files scheduled for hashing.
    pub total_bytes: u64,
    /// Name of the file currently being hashed.
    pub current_file: String,
}

/// Full comparison output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabCompareOutcome {
    /// Naturally sorted comparison rows.
    pub files: Vec<ComparedFile>,
    /// Summary counts across `files`.
    pub summary: TabCompareSummary,
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Computes SHA-1, MD5, and CRC32 from `reader` in a single streaming pass.
/// Returns `Ok(None)` when `cancel` is set.
pub fn hash_reader<R: io::Read>(
    mut reader: R,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> io::Result<Option<FileHashes>> {
    let mut sha1 = sha1::Sha1::new();
    let mut md5 = md5::Md5::new();
    let mut crc = crc32fast::Hasher::new();
    let mut buf = vec![0u8; HASH_CHUNK];

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let slice = &buf[..n];
        sha1.update(slice);
        md5.update(slice);
        crc.update(slice);
        on_bytes(n as u64);
    }

    Ok(Some(FileHashes {
        sha1: to_hex(&sha1.finalize()),
        md5: to_hex(&md5.finalize()),
        crc32: format!("{:08x}", crc.finalize()),
    }))
}

/// Computes SHA-1, MD5, and CRC32 for `path` through `fs`.
/// Returns `Ok(None)` when `cancel` is set.
pub fn hash_file(
    fs: &dyn Fs,
    path: &Path,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> io::Result<Option<FileHashes>> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let reader = fs.open_sequential(path)?;
    hash_reader(reader, cancel, on_bytes)
}

/// Computes SHA-1, MD5, and CRC32 for a pair of files (`left` and `right`).
/// Returns `Ok(None)` when `cancel` is set.
pub fn hash_pair(
    fs: &dyn Fs,
    left: &Path,
    right: &Path,
    cancel: &AtomicBool,
) -> Result<Option<PairHashes>, String> {
    let Some(left_hashes) = hash_file(fs, left, cancel, &mut |_| {}).map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let Some(right_hashes) =
        hash_file(fs, right, cancel, &mut |_| {}).map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    Ok(Some(PairHashes {
        left: left_hashes,
        right: right_hashes,
    }))
}

/// Loads regular file entries in `dir` via `fs.read_dir` when no snapshot was supplied.
fn load_entries(fs: &dyn Fs, dir: &Path, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in fs.read_dir(dir)? {
        let entry = item?;
        if !entry.is_dir_like() && !entry.concealed(show_hidden) {
            out.push(entry);
        }
    }
    Ok(out)
}

/// Pairs regular files from `left` and `right`.
///
/// Normally matches case-insensitively by `sort_key`. When either folder contains multiple files
/// sharing the same `sort_key` (for example `A.txt` and `a.txt` on WSL or SFTP), falls back to
/// exact case-sensitive `name` matching inside that bucket so no file is silently overwritten.
fn pair_entries<'a>(
    left: &'a [Entry],
    right: &'a [Entry],
) -> Vec<(Option<&'a Entry>, Option<&'a Entry>)> {
    let mut left_buckets: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in left.iter().filter(|e| !e.is_dir_like()) {
        left_buckets
            .entry(&*entry.sort_key)
            .or_default()
            .push(entry);
    }
    let mut right_buckets: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in right.iter().filter(|e| !e.is_dir_like()) {
        right_buckets
            .entry(&*entry.sort_key)
            .or_default()
            .push(entry);
    }

    let mut keys: Vec<&str> = Vec::with_capacity(left_buckets.len() + right_buckets.len());
    let mut seen: HashSet<&str> = HashSet::with_capacity(left_buckets.len() + right_buckets.len());
    for key in left_buckets.keys().chain(right_buckets.keys()) {
        if seen.insert(*key) {
            keys.push(*key);
        }
    }

    let mut pairs = Vec::new();
    for key in keys {
        let lb = left_buckets.get(key).map_or(&[][..], Vec::as_slice);
        let rb = right_buckets.get(key).map_or(&[][..], Vec::as_slice);
        if lb.len() == 1 && rb.len() == 1 {
            pairs.push((Some(lb[0]), Some(rb[0])));
            continue;
        }
        // Exact case-sensitive match inside colliding or one-sided buckets.
        let mut right_used = vec![false; rb.len()];
        for &l in lb {
            if let Some(rix) = rb
                .iter()
                .enumerate()
                .position(|(ix, r)| !right_used[ix] && r.name == l.name)
            {
                right_used[rix] = true;
                pairs.push((Some(l), Some(rb[rix])));
            } else {
                pairs.push((Some(l), None));
            }
        }
        for (ix, &r) in rb.iter().enumerate() {
            if !right_used[ix] {
                pairs.push((None, Some(r)));
            }
        }
    }
    pairs
}

/// Compares regular files currently in `left_dir` and `right_dir`.
///
/// Pass `None` for `left_entries` / `right_entries` to force a fresh `fs.read_dir` scan.
/// Returns `Ok(None)` if `cancel` is set before completion.
#[allow(
    clippy::too_many_arguments,
    reason = "explicit inputs keep tab comparison pure and testable without Workspace coupling"
)]
#[allow(
    clippy::too_many_lines,
    reason = "single sequential comparison flow with progress and cancellation"
)]
pub fn compare_tab_files(
    fs: &dyn Fs,
    left_dir: &Path,
    left_entries: Option<&[Entry]>,
    right_dir: &Path,
    right_entries: Option<&[Entry]>,
    show_hidden: bool,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(CompareProgress),
) -> io::Result<Option<TabCompareOutcome>> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let loaded_left;
    let left_slice = if let Some(entries) = left_entries {
        entries
    } else {
        loaded_left = load_entries(fs, left_dir, show_hidden)?;
        &loaded_left
    };
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let loaded_right;
    let right_slice = if let Some(entries) = right_entries {
        entries
    } else {
        loaded_right = load_entries(fs, right_dir, show_hidden)?;
        &loaded_right
    };
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let pairs = pair_entries(left_slice, right_slice);
    let mut to_hash: Vec<(usize, &Entry, &Entry)> = Vec::new();
    let mut files = Vec::with_capacity(pairs.len());
    let mut total_bytes = 0u64;

    for (left, right) in pairs {
        match (left, right) {
            (Some(l), Some(r)) => {
                let row_ix = files.len();
                let (status, needs_hash) = if l.is_cloud_placeholder() || r.is_cloud_placeholder() {
                    (TabFileStatus::CloudPlaceholder, false)
                } else if l.size != r.size {
                    (TabFileStatus::Differs(DiffReason::SizeMismatch), false)
                } else {
                    total_bytes = total_bytes.saturating_add(l.size).saturating_add(r.size);
                    (TabFileStatus::Same, true)
                };
                if needs_hash {
                    to_hash.push((row_ix, l, r));
                }
                files.push(ComparedFile {
                    name: Arc::clone(&l.name),
                    left_name: Some(Arc::clone(&l.name)),
                    right_name: Some(Arc::clone(&r.name)),
                    left_size: Some(l.size),
                    right_size: Some(r.size),
                    left_modified: l.modified,
                    right_modified: r.modified,
                    left_hashes: None,
                    right_hashes: None,
                    status,
                });
            }
            (Some(l), None) => files.push(ComparedFile {
                name: Arc::clone(&l.name),
                left_name: Some(Arc::clone(&l.name)),
                right_name: None,
                left_size: Some(l.size),
                right_size: None,
                left_modified: l.modified,
                right_modified: None,
                left_hashes: None,
                right_hashes: None,
                status: TabFileStatus::OnlyLeft,
            }),
            (None, Some(r)) => files.push(ComparedFile {
                name: Arc::clone(&r.name),
                left_name: None,
                right_name: Some(Arc::clone(&r.name)),
                left_size: None,
                right_size: Some(r.size),
                left_modified: None,
                right_modified: r.modified,
                left_hashes: None,
                right_hashes: None,
                status: TabFileStatus::OnlyRight,
            }),
            (None, None) => {}
        }
    }

    let total_files = to_hash.len();
    let mut done_files = 0usize;
    let mut done_bytes = 0u64;
    let mut last_emit = Instant::now();
    let mut last_bytes = 0u64;

    on_progress(CompareProgress {
        done_files,
        total_files,
        done_bytes,
        total_bytes,
        current_file: to_hash
            .first()
            .map_or_else(String::new, |(_, l, _)| l.name.to_string()),
    });

    for (row_ix, l, r) in to_hash {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let current_name = l.name.to_string();
        on_progress(CompareProgress {
            done_files,
            total_files,
            done_bytes,
            total_bytes,
            current_file: current_name.clone(),
        });

        let left_path = left_dir.join(&*l.name);
        let right_path = right_dir.join(&*r.name);

        let mut report_chunk = |n: u64| {
            done_bytes = done_bytes.saturating_add(n);
            if done_bytes.saturating_sub(last_bytes) >= PROGRESS_BYTES
                || last_emit.elapsed() >= PROGRESS_INTERVAL
            {
                last_bytes = done_bytes;
                last_emit = Instant::now();
                on_progress(CompareProgress {
                    done_files,
                    total_files,
                    done_bytes,
                    total_bytes,
                    current_file: current_name.clone(),
                });
            }
        };

        let left_res = hash_file(fs, &left_path, cancel, &mut report_chunk);
        let left_hashes = match left_res {
            Ok(Some(h)) => h,
            Ok(None) => return Ok(None),
            Err(err) => {
                files[row_ix].status = TabFileStatus::Unreadable(err.to_string());
                done_files += 1;
                continue;
            }
        };

        let right_res = hash_file(fs, &right_path, cancel, &mut report_chunk);
        let right_hashes = match right_res {
            Ok(Some(h)) => h,
            Ok(None) => return Ok(None),
            Err(err) => {
                files[row_ix].left_hashes = Some(left_hashes);
                files[row_ix].status = TabFileStatus::Unreadable(err.to_string());
                done_files += 1;
                continue;
            }
        };

        let all_match = left_hashes.sha1 == right_hashes.sha1
            && left_hashes.md5 == right_hashes.md5
            && left_hashes.crc32 == right_hashes.crc32;
        files[row_ix].left_hashes = Some(left_hashes);
        files[row_ix].right_hashes = Some(right_hashes);
        files[row_ix].status = if all_match {
            TabFileStatus::Same
        } else {
            TabFileStatus::Differs(DiffReason::HashMismatch)
        };
        done_files += 1;
    }

    on_progress(CompareProgress {
        done_files,
        total_files,
        done_bytes,
        total_bytes,
        current_file: String::new(),
    });

    files.sort_by(|a, b| {
        natural_cmp(&a.name.to_lowercase(), &b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut summary = TabCompareSummary {
        total: files.len(),
        ..TabCompareSummary::default()
    };
    for file in &files {
        match file.status {
            TabFileStatus::Same => summary.same += 1,
            TabFileStatus::Differs(_) => summary.differs += 1,
            TabFileStatus::OnlyLeft => summary.only_left += 1,
            TabFileStatus::OnlyRight => summary.only_right += 1,
            TabFileStatus::CloudPlaceholder => summary.skipped_cloud += 1,
            TabFileStatus::Unreadable(_) => summary.unreadable += 1,
        }
    }

    Ok(Some(TabCompareOutcome { files, summary }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use crate::fake::FakeFs;
    use std::path::PathBuf;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn insert_file(fs: &FakeFs, dir: &Path, name: &str, bytes: &[u8]) {
        fs.add_file(dir, name, bytes.len() as u64);
        fs.set_content(dir.join(name), bytes.to_vec());
    }

    #[test]
    fn hash_reader_matches_known_sha1_md5_crc32_vectors() {
        let cancel = AtomicBool::new(false);
        let empty = hash_reader(io::Cursor::new(b""), &cancel, &mut |_| {})
            .unwrap()
            .unwrap();
        assert_eq!(empty.sha1, "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(empty.md5, "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(empty.crc32, "00000000");

        let abc = hash_reader(io::Cursor::new(b"abc"), &cancel, &mut |_| {})
            .unwrap()
            .unwrap();
        assert_eq!(abc.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(abc.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(abc.crc32, "352441c2");

        // Multi-chunk (> 256 KiB) hashes cleanly in one pass.
        let big = vec![b'x'; HASH_CHUNK + 123];
        let mut counted = 0u64;
        let big_hash = hash_reader(io::Cursor::new(&big), &cancel, &mut |n| counted += n)
            .unwrap()
            .unwrap();
        assert_eq!(counted, big.len() as u64);
        assert_eq!(big_hash.sha1.len(), 40);
        assert_eq!(big_hash.md5.len(), 32);
        assert_eq!(big_hash.crc32.len(), 8);
    }

    #[test]
    fn compare_tab_files_classifies_same_differs_single_sided_and_skips_dirs() {
        let fs = FakeFs::new();
        let left = p(r"C:\v1");
        let right = p(r"C:\v2");
        fs.insert_dir(&left, vec![Entry::new("sub", EntryKind::Dir, 0, None, 0)]);
        fs.insert_dir(&right, vec![Entry::new("sub2", EntryKind::Dir, 0, None, 0)]);

        insert_file(&fs, &left, "same.txt", b"hello");
        insert_file(&fs, &right, "SAME.txt", b"hello");

        insert_file(&fs, &left, "modified.txt", b"abcd");
        insert_file(&fs, &right, "modified.txt", b"abxy");

        insert_file(&fs, &left, "resized.bin", b"12345");
        insert_file(&fs, &right, "resized.bin", b"12");

        insert_file(&fs, &left, "left_only.txt", b"L");
        insert_file(&fs, &right, "right_only.txt", b"R");

        let cancel = AtomicBool::new(false);
        let mut last_progress = CompareProgress::default();
        let outcome = compare_tab_files(
            fs.as_ref(),
            &left,
            None,
            &right,
            None,
            false,
            &cancel,
            &mut |pg| last_progress = pg,
        )
        .unwrap()
        .unwrap();

        assert_eq!(
            outcome.summary,
            TabCompareSummary {
                total: 5,
                same: 1,
                differs: 2,
                only_left: 1,
                only_right: 1,
                skipped_cloud: 0,
                unreadable: 0,
            }
        );

        let by_name = |n: &str| {
            outcome
                .files
                .iter()
                .find(|f| &*f.name == n)
                .unwrap()
                .clone()
        };
        assert_eq!(by_name("same.txt").status, TabFileStatus::Same);
        assert!(by_name("same.txt").left_hashes.is_some());
        assert_eq!(
            by_name("same.txt").left_hashes,
            by_name("same.txt").right_hashes
        );

        let modified = by_name("modified.txt");
        assert_eq!(
            modified.status,
            TabFileStatus::Differs(DiffReason::HashMismatch)
        );
        assert_ne!(modified.left_hashes, modified.right_hashes);

        let resized = by_name("resized.bin");
        assert_eq!(
            resized.status,
            TabFileStatus::Differs(DiffReason::SizeMismatch)
        );
        assert!(resized.left_hashes.is_none());
        assert!(resized.right_hashes.is_none());

        // On-demand hashing works for size mismatches.
        let pair = hash_pair(
            fs.as_ref(),
            &left.join("resized.bin"),
            &right.join("resized.bin"),
            &cancel,
        )
        .unwrap()
        .unwrap();
        assert_ne!(pair.left.sha1, pair.right.sha1);

        assert_eq!(by_name("left_only.txt").status, TabFileStatus::OnlyLeft);
        assert_eq!(by_name("right_only.txt").status, TabFileStatus::OnlyRight);
        assert_eq!(last_progress.done_files, 2);
        assert_eq!(last_progress.total_files, 2);
        assert_eq!(last_progress.done_bytes, last_progress.total_bytes);
    }

    #[test]
    fn case_sensitive_collisions_do_not_overwrite_each_other() {
        let fs = FakeFs::new();
        let left = p(r"\\wsl.localhost\Ubuntu\a");
        let right = p(r"\\wsl.localhost\Ubuntu\b");
        fs.insert_dir(&left, Vec::new());
        fs.insert_dir(&right, Vec::new());
        insert_file(&fs, &left, "ReadMe.md", b"upper");
        insert_file(&fs, &left, "readme.md", b"lower");
        insert_file(&fs, &right, "readme.md", b"lower");

        let cancel = AtomicBool::new(false);
        let outcome = compare_tab_files(
            fs.as_ref(),
            &left,
            None,
            &right,
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap()
        .unwrap();

        assert_eq!(outcome.summary.total, 2);
        assert_eq!(outcome.summary.same, 1);
        assert_eq!(outcome.summary.only_left, 1);
        assert!(
            outcome
                .files
                .iter()
                .any(|f| &*f.name == "ReadMe.md" && f.status == TabFileStatus::OnlyLeft)
        );
        assert!(
            outcome
                .files
                .iter()
                .any(|f| &*f.name == "readme.md" && f.status == TabFileStatus::Same)
        );
    }

    #[test]
    fn cloud_placeholders_and_missing_dirs_and_cancel_are_handled() {
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        let fs = FakeFs::new();
        let left = p(r"C:\cloud_a");
        let right = p(r"C:\cloud_b");
        fs.insert_dir(
            &left,
            vec![Entry::new(
                "online.bin",
                EntryKind::File,
                100,
                None,
                RECALL_ON_DATA_ACCESS,
            )],
        );
        fs.insert_dir(&right, Vec::new());
        insert_file(&fs, &right, "online.bin", &[1u8; 100]);

        let cancel = AtomicBool::new(false);
        let outcome = compare_tab_files(
            fs.as_ref(),
            &left,
            None,
            &right,
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap()
        .unwrap();
        assert_eq!(outcome.summary.skipped_cloud, 1);
        assert_eq!(outcome.files[0].status, TabFileStatus::CloudPlaceholder);

        // Missing directory produces a top-level io::Error.
        let err = compare_tab_files(
            fs.as_ref(),
            &left,
            None,
            &p(r"C:\does_not_exist"),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);

        // Pre-set cancel returns Ok(None).
        cancel.store(true, Ordering::Relaxed);
        let cancelled = compare_tab_files(
            fs.as_ref(),
            &left,
            None,
            &right,
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert!(cancelled.is_none());
    }
}
