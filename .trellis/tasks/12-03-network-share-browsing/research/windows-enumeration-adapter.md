# Research: Windows directory enumeration adapter

- **Query**: Investigate the production `Fs::read_dir` Windows adapter, enumeration APIs/flags/buffers, hidden per-entry work, UNC/mapped/local differences, directory decorations, and direct recursive name-search reuse for a reported >7,000-child UNC directory taking >=5 seconds.
- **Scope**: Internal, including locally installed sources of the pinned Rust toolchain and Windows bindings. No broad review of `service.rs` or Explorer listing rendering.
- **Date**: 2026-12-03
- **Repository root**: `C:/Users/14244/Desktop/Code/Arke`

## Findings

### Files Found

| File Path | Description |
|---|---|
| `crates/app/src/main.rs:710-720` | Production `RoutingFs(RealFs, Remotes)` composition. |
| `crates/remote/src/routing.rs:35-43` | URL transport routing; ordinary filesystem paths go to `RealFs`. |
| `crates/core/src/fs.rs:233-248` | Windows fast adapter followed by standard-library fallback. |
| `crates/core/src/winfs.rs:833-1059` | Find handle, large-fetch enumeration, fallback policy, network detection, record-to-entry conversion. |
| `crates/core/src/entry.rs:127-229` | Entry construction, cached collation, fallback metadata conversion. |
| `crates/core/src/collate.rs:49-71,96-124` | Lazy Windows locale sort keys; no file access. |
| `crates/app/src/win_net.rs:133-153,230-286` | UNC/mapped-drive probing and mapping resolution. |
| `crates/app/src/localized.rs:8-27` | Conditional `desktop.ini` reads for localized names, not icons. |
| `crates/app/src/explorer_localized.rs:25-83` | Localized names run after listing completion on a separate thread. |
| `crates/core/src/filetype.rs:104-131` | Folder classification and file-only system/type icons. |
| `crates/core/src/search.rs:579-617,721-829` | Recursive searches reuse `Fs::read_dir`, with multiple directories in flight. |

### Code Patterns

#### 1. Actual production call chain

`main.rs:710-720` constructs `Services.fs` as `Arc<RoutingFs>` with `Arc::new(RealFs)`. `RoutingFs::read_dir` delegates paths not parsed as remote URLs to its local adapter (`routing.rs:35-43`). A Windows UNC SMB path is therefore **not** an SFTP/WebDAV listing through `Remotes`.

The decisive adapter dispatch (`fs.rs:234-247`):

```rust
#[cfg(windows)]
if let Some(listed) = crate::winfs::read_dir(path) {
    return listed;
}
let rd = std::fs::read_dir(path)?;
Ok(Box::new(rd.filter_map(|item| match item {
    Ok(de) => Entry::from_dir_entry(&de).map(Ok),
    Err(err) => Some(Err(err)),
})))
```

`DirIter` is a `Send` iterator of `io::Result<Entry>` (`fs.rs:18-19`); construction and consumption may block and belong on background threads (`fs.rs:104-109,219-227`). There is no asynchronous/cancellable Win32 enumeration interface in this adapter.

#### 2. APIs and buffers: large fetch is already enabled

`winfs.rs:859-877` constructs `dir.join("*")` as a NUL-terminated UTF-16 pattern and calls:

```rust
FindFirstFileExW(
    PCWSTR(pattern.as_ptr()),
    FindExInfoBasic,
    (&raw mut data).cast(),
    FindExSearchNameMatch,
    None,
    FIND_FIRST_EX_LARGE_FETCH,
)
```

- `FindExInfoBasic`: basic find data, without requesting alternate short names.
- `FindExSearchNameMatch`: all matching names; this is not a directories-only enumeration.
- Additional flag is **already `FIND_FIRST_EX_LARGE_FETCH`**, numeric value 2 in the installed `windows` 0.62.2 bindings. No on-disk-only or case-sensitive flag is added.
- Application output storage is **one `WIN32_FIND_DATAW` record** per call; the iterator saves the first record and then uses `FindNextFileW` (`winfs.rs:981-1014`). The binding has a 260-unit `cFileName` and 14-unit `cAlternateFileName`; the ordinary Win32 C layout is 592 bytes. This is the output record, **not** the SMB fetch buffer.
- Arke does **not** pass an explicit bulk byte count to these enumeration APIs. The effective kernel/redirector fetch size and SMB request count cannot be established from this code.
- `BUF_BYTES = 64 * 1024` in `winfs.rs:58-61` is the **change-notification buffer**, not the listing fetch size. Likewise, the 64 KiB `desktop.ini` cap is unrelated to enumeration buffering.
- `FindNextFileW` is called for successive returned records, including skipped dot entries. A Win32 API call is not evidence of a network round trip or a kernel syscall on every child.
- End-of-list closes the handle; a later error is yielded once, then iteration ends (`winfs.rs:1003-1006`). `FindClose` also runs on drop (`833-840`).

A separate folder-size walker uses the same FindFirst/FindNext APIs and large-fetch flag (`winfs.rs:1099-1154`), but emits `SizeItem` instead of allocating `Entry` for every file. It is not the immediate-directory browsing adapter.

#### 3. Conditions that bypass the fast adapter

`winfs.rs:851-897`:

1. Embedded NUL is rejected without trying Windows.
2. A `dir\\*` pattern longer than **247 UTF-16 units before the terminator** returns `None`; `RealFs` falls back to `std::fs::read_dir`. This happens even when the supplied path is already verbatim, because the check is unconditional.
3. A volume recorded in the process-wide `no_large_fetch` set goes directly to std.
4. Unsupported errors `1, 50, 87, 124` record the lowercase volume key and retry through std (`916-929,942-955`). An unfamiliar error also falls back, but is not remembered.
5. Known path/access/network errors return immediately rather than causing a second network attempt; error 2 is treated as an empty listing.

Volume identity is the first path component lowercased (`volume_of`, `950-955`), e.g. `x:` versus `\\nas\share`; it does not resolve a drive letter to its UNC target. The unsupported capability record is process-wide, not persistent. Existing tests assert these distinct key shapes (`1261-1269`).

**Pinned std fallback was independently verified, not just inferred from Arke comments:**

`C:/Users/14244/.rustup/toolchains/1.100.0-x86_64-pc-windows-msvc/lib/rustlib/src/rust/library/std/src/sys/fs/windows.rs:1219-1248` uses `maybe_verbatim`, `FindFirstFileExW`, `FindExInfoBasic`, `FindExSearchNameMatch`, and **additional flags 0**. Its iterator uses `FindNextFileW` at `123-153`. This agrees with Arke's fallback commentary. Toolchain pin: `rust-toolchain.toml:2-6`.

The length/unsupported fallback is therefore a **verified route to enumeration without the large-fetch hint**. Whether the user's directory takes this route, and its latency impact, are unmeasured.

#### 4. Per-entry construction does not stat/open every child

For the fast adapter, `entry_of` (`winfs.rs:1017-1059`) gets all of these from the single find record:

| Property | Work done | Extra file/network access here? |
|---|---|---|
| Name | Scan UTF-16 for NUL; skip `.`/`..`; `OsString::from_wide`; lossy UTF-8 conversion | No |
| Directory | `FILE_ATTRIBUTE_DIRECTORY` bit | No |
| Symlink/junction | Reparse bit plus `dwReserved0 & NAME_SURROGATE` | No; target not followed |
| Size | Combine high/low words for ordinary files; directories/links use zero | No |
| Modified/created time | FILETIME conversion | No |
| Attributes | Copy bits | No |
| Lowercase key | `Entry::new` scans uppercase characters and allocates lowercase only when needed | No |

Actual kind discrimination (`winfs.rs:1028-1038`):

```rust
let is_dir = attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
let kind = if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    && data.dwReserved0 & NAME_SURROGATE != 0
{
    EntryKind::Link { is_dir }
} else if is_dir {
    EntryKind::Dir
} else {
    EntryKind::File
};
```

`Entry::new` initializes empty `collation` and `shown` fields; it does not call shell APIs, read `desktop.ini`, inspect a link target, or query metadata (`entry.rs:127-153`). `is_dir_like` and `is_link` inspect `kind` only (`232-235,324-327`). FILETIME conversion uses checked time arithmetic (`time.rs:45-59`), not a filesystem call.

For the std fallback, `Entry::from_dir_entry` does call `DirEntry::metadata` (`entry.rs:201-208`), but the pinned Windows std implementation returns `Ok(self.data.into())` from the stored find record (`windows.rs:165-194` in the toolchain path above). Directory/link discrimination then only uses that metadata (`entry.rs:210-229,371-385`). **Removing a presumed child-by-child metadata round trip is not supported by this implementation.**

Separate APIs do perform extra work when explicitly called: `RealFs::stat` invokes `symlink_metadata` (`fs.rs:255-261`); `listed_name` does a targeted FindFirst with flags 0 (`winfs.rs:1061-1097`). Neither is called by `entry_of` or `Entry::new`.

Collation is deferred, not hidden enumeration I/O: `Entry::collation` calls `LCMapStringEx` through `collate::key` on first demand (`entry.rs:155-160`; `collate.rs:96-124`). Each new key uses a sizing call and a result call. `collate::prepare` uses up to eight threads for >=4,096 entries (`collate.rs:22-23,49-71`). This is local CPU/API work, not per-entry server metadata. Sorting/publication timing is left to the main agent.

#### 5. Custom folder icons versus localized names

No directory-custom-icon lookup occurs in the adapter or Entry construction. Folder-like entries map to `FileKind::Folder`; `wants_system_icon` and `wants_type_icon` require `EntryKind::File` (`filetype.rs:104-131`). No parsing of `IconResource`/folder icon data was found on this construction path.

There **is** separate folder-name enrichment:

- `follow_localized` requires a completed model (`explorer_localized.rs:25-29`), excludes remote URLs (`39-42`), selects directory-like entries with ReadOnly/System bits (`43-48`), and reads candidates on `localized-names` (`58-71`). This guard does not exclude UNC SMB paths.
- `localized::read` opens `<child>/desktop.ini`, capped at 64 KiB, and resolves `LocalizedResourceName` (`localized.rs:8-27`). Through `RealFs::read` this is a file open, handle metadata length check, and read (`fs.rs:272-281`).
- This work is after enumeration, not an extra call inside every Entry construction. It can create additional network traffic for marked folders, but is not proof of the reported initial enumeration delay.
- File media is separate too. Do not infer an unconditional network prohibition from `media.rs`'s old module comment: `Explorer::media_ok` allows network media when `network_thumbnails` is true (`explorer.rs:4567-4579`); its default is false (`settings.rs:899`). Type icons use extension-only keys (`media.rs:202-210`). Rendering review remains out of scope.

#### 6. UNC, mapped drives, and local differences

The **enumeration implementation and large-fetch flag are the same** for local paths, ordinary UNC paths and mapped drives. The fast adapter does not require `is_network` before calling FindFirst.

`fs::is_network_path` delegates to `winfs::is_network` (`fs.rs:192-203`; `winfs.rs:957-978`): ordinary UNC and exact `\\?\UNC\` prefixes are recognized; ordinary drive letters use `GetDriveTypeW == DRIVE_REMOTE`; local/device paths do not. A verbatim drive-letter path (`\\?\Z:\...`) is not recognized by this helper's branches, even if Z is mapped. This is a classification detail, not a measured defect in the user's ordinary UNC scenario.

The app's `WinNetProbe` is a distinct mechanism: it returns UNC paths directly or resolves mapped letters through `GetDriveTypeW` plus `WNetGetConnectionW`, using a 1,024-u16 output buffer (`win_net.rs:133-140,230-286`). It also handles remembered disconnected mappings (`289-305`). These mapping/probe calls are not performed once per child by the enumeration adapter.

#### 7. Recursive name-search reuse and its limit

`Explorer::start_services` injects the same `Services.fs` into `SearchService`, plus the network-index source (`explorer.rs:1538-1545`).

- Network recursive walks have eight listing workers; local walks have one (`search.rs:45-47,590-605`). Plain name searches do not read file contents (`606-617`).
- Each worker calls `fs.read_dir(...).ok().map(Iterator::collect)` before returning that directory (`search.rs:747-768`). Thus the adapter is reused, but a recursive walk does not stream the individual children of one in-flight directory to the gatherer.
- Further real directories are queued only after that directory's collected result arrives; links/junctions are not traversed; NAS snapshot/recycle names are skipped except when searching inside them (`739-743,795-813`).
- The eight workers parallelize **different folders**, not segments of one flat 7,000-child directory. That setting is not evidence of a way to accelerate the user's one immediate listing.
- A current network index can substitute for the walk (`599-605,675-718`); its storage/currentness limitations are documented in `cache-storage-and-injection.md`.
- Cancellation lets the coordinator stop waiting every 50 ms (`721-728,781-789`); it does not interrupt an in-flight `FindFirstFileExW`/`FindNextFileW` or the worker's full collect.

### Architectural constraints and smallest existing seams

These are implementation boundaries for planning, not selected changes or speedup claims:

- Long-path fast-path eligibility is localized to `winfs::read_dir`'s pattern/fallback boundary. Any consideration there must preserve NUL rejection, std-compatible long-path semantics, unsupported-provider fallback, and iterator error/handle ownership. Enabling `LARGE_FETCH` for ordinary short paths is already done.
- Entry construction already uses listing metadata only. CPU allocation, UTF conversion and lazy collation are real work, but no profile attributes the >=5 s report to them.
- Adapter-level changes would affect local listings and recursive name searches as well as UNC browsing. Directory snapshots at a higher layer have a different semantic boundary from replacing all `Fs::read_dir` results with cached data.
- Post-list localized names are independently identifiable I/O, not custom-folder-icon metadata hidden in Entry construction.

### External References

No live web documentation was fetched. Locally verified dependency sources:

- Rust 1.100.0 Windows std source at the absolute toolchain path above, especially lines `165-194` and `1219-1248`.
- `C:/Users/14244/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/windows-0.62.2/src/Windows/Win32/Storage/FileSystem/mod.rs:4741,4778-4784,8497-8514` — numeric flags and find-record layout.
- [FindFirstFileExW reference](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstfileexw) — link also cited by the pinned std source; not retrieved in this session. No undocumented numerical SMB fetch size is asserted.

### Related Specs

- `CONTRIBUTING.md:42-65` — background I/O, test isolation, centralized paths, English code/docs.
- `.trellis/spec/arke-core/backend/index.md:15-21` — core specs remain marked "To fill"; not a source of additional adapter requirements.
- `.trellis/spec/arke-app/backend/everything-search.md:109` — network shares retain the `NetIndex` search path.

## Caveats / Not Found

- No access to the user's share, NAS/SMB configuration, packet trace, ETW/ProcMon trace, or run-specific timings. No tests or benchmarks were executed.
- The >=5-second figure is user-reported, not measured here. Neither a measured per-entry syscall bottleneck nor a measured speedup is established.
- The source comment claiming fewer server round trips with large fetches is rationale, not a measurement of this share. API-call counts do not determine SMB request counts.
- No alternative `NtQueryDirectoryFile`/`GetFileInformationByHandleEx` production immediate-listing path was found in the inspected adapter.
- Main-agent-owned service publication, refresh orchestration, `handle_io`, and listing rendering were deliberately not broadly reviewed.
