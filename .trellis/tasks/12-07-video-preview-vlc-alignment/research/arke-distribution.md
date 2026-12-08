# Arke Runtime Distribution Constraints

Inspected 2026-12-07. Planning evidence only; no packaging, updater or license-policy changes are authorized by this document.

## Confirmed Source Contracts

| Contract | Evidence |
| --- | --- |
| Release builds support x64 and ARM64; omitted `--arch` means both. | `tools/xtask/src/main.rs:456-501` |
| Portable release assets are a single versioned `.exe`; packaging copies the compiled binary and generates its checksum. | `tools/xtask/src/main.rs:686-731` |
| Setup is built around that EXE through Inno Setup. Its `[Files]` section currently installs only `arke.exe`. | `tools/xtask/src/main.rs:669-683,733-743`; `installer/arke.iss:123-124` |
| Setup supports per-user and all-user installation and declares Windows 10 build 17763 as its minimum. | `installer/arke.iss:63-70` |
| Portable updating stages and renames one EXE, rolling the old EXE back if its replacement rename fails; it has no native-runtime-directory transaction. | `crates/app/src/update.rs:546-579` |
| Installed copies receive setup assets while portable copies receive EXE assets. Changing only the installer would leave portable playback without a bundled runtime. | `crates/app/src/update.rs:599-624` |
| Downloaded updates are signature-verified before installation, with asset name and version included in the verified contract. A new component delivery path must not bypass this trust boundary. | `crates/app/src/update.rs:473-510`; `tools/xtask/src/main.rs:570-598` |
| Release builds regenerate license texts using cargo-about against Rust dependency metadata; those texts are embedded in the EXE and copied into release output. | `tools/xtask/src/main.rs:208-247,688-692,753-754` |
| Arke is AGPL-3.0-only, but current dependency allowlists omit GPL/LGPL and explicitly prohibit GPL dependencies. Native DLLs/plugins would not become audited merely because cargo-about succeeds. | `Cargo.toml:16-21`; `deny.toml:1-26`; `about.toml:1-27`; `THIRD_PARTY_NOTICES.md:27-35` |
| Current application dependencies use Windows Media Foundation and D3D11; no libVLC binding/runtime is declared there. | `crates/app/Cargo.toml:14-68` |

## Distribution Decision and Alternatives

The user approved bundling on 2026-12-07, accepting package growth and the portable/setup/update/license-notice scope. This approves the planning direction, not implementation or a blanket license-policy exception.

1. **Ship a version-pinned runtime with Arke (selected).** No separate VLC installation is required; fixture results can be reproduced with known DLL/plugin versions. Costs include larger artifacts, native dependency maintenance, license review/notices, and a complete portable/setup/update strategy. Upstream 3.0.24 x64/ARM64 packages have been verified; actual trimmed size and the exact shipped component set still need a packaging probe.
2. **Require a separately installed compatible VLC/runtime.** Arke's own download stays smaller, but playback becomes conditional on the user's installation, architecture, plugin set and version. A missing/incompatible runtime requires an explicit supported error/setup flow. Do not present it as out-of-box parity.
3. **Keep only the current Windows engine.** Avoids a new distributed runtime, but broad format parity with VLC is not established; platform codec availability remains relevant. Additional track controls alone do not establish that compatibility outcome.

These are product/deployment trade-offs, not permission to download or install external software. The stable libVLC baseline, exact runtime/plugin set, custom-frame-output feasibility and architecture availability are researched separately in `libvlc-embedding.md`.

## Required Decisions and Checks Before Implementation

- Bundled deployment is selected; resolve the exact dependency-license policy adjustments in the reviewed plan after auditing native components. Do not broadly permit GPL/LGPL dependencies or bypass checks.
- Define behavior for both x64 and ARM64 rather than silently dropping an existing release target.
- Specify portable first-run/offline behavior, runtime location, upgrades and rollback; preserving a one-file download may be possible with extraction, but no extraction design is selected here.
- Pin artifact versions and hashes, use a trusted distribution source, audit native dependency/plugin licenses and record the appropriate notices/source obligations.
- Keep DLL/plugin resolution away from previewed media directories and other untrusted search paths; do not import user-wide VLC configuration or permit local media to broaden the supported network-input scope.
- Validate clean-machine installation, portable launch, update from a pre-runtime version, repeated update, uninstall and interrupted update without mismatched DLL/plugin sets.
- No CI/CD, release publishing, permission, installer or updater edits have been made during this planning research.
