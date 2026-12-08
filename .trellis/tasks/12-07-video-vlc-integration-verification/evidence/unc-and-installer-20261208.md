# UNC and installer verification (2026-12-08)

On the frozen release artifacts `dist/arke-0.27.0.exe` (SHA-256
`e6eb5c1fb298d089572619a6ad5f74dfbc38b799e4c9832741cda4ab46495ad7`) and its setup
(`9bae802a7f71edb5fc77599b11c7e3ded10bbe358073a26e583b411250a1ff41`). Lab:
`C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/release-20261208/`.

## UNC (existing SMB share `\\Dky-20250824ebo\d`, wired-typical ~6.6 MB/s write)

Fixtures copied to a scoped folder (removed afterwards). Headless host measurements
(`unc-latency.py`, `unc-latency-results.json`; open = spawn→Ready, first frame = Ready/Play→first
published frame; runtime already prepared):

| Case | Ready | First frame | Close (self-exit) |
| --- | --- | --- | --- |
| local FHD60 control | 282 ms | 156 ms | 0.1 s |
| FHD60 over UNC | 453 ms | 265 ms | 0.9 s |
| 3-audio/2-subtitle MKV over UNC | 1406 ms | 141 ms | 5.9 s |
| portrait over UNC | 297 ms | 281 ms | 1.1 s |
| dead file on the share | controlled Error ("can't be decoded") | — | 0.1 s |
| dead server name | controlled Error ("can't be decoded") | — | 0.1 s |

All within the parent thresholds (local ≤5 s, share ≤8 s). The multi-track close takes ~6 s to
retire the network demux on its own; the app's Close path kills the host immediately after
sending Close, so the UI is unaffected — noted as an observation, not a pass claim for graceful
host shutdown on slow shares.

UNC media-matrix subset on the same share (`matrix-v1.py`, root = UNC path): FHD60 40 frames,
3-audio/2-subtitle switching + subtitle Off, portrait, 2 s clip — 4/4 passed; the adjacent
`.ass`/`.srt` autoload case also passed over UNC (softsubs loaded from the share).

## Clean per-user install → self-contained offline first use → uninstall

`installer-test.ps1` (result: `installer-test-results.json`, plus `install.log`/`uninstall.log`):

- `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOICONS /CURRENTUSER /DIR=<lab>`; installed
  `arke.exe` SHA-256 equals the release EXE; one per-user uninstall entry appears.
- First use runs the isolated GUI harness on a folder holding one local video: the installed app
  extracts its own embedded runtime into the harness profile
  (`…\firstuse\profile\Local\Arke\runtimes\vlc\3.0.24\x64\9657a58…`), shows the picture
  (`video display callbacks=1`, screenshot) — no VLC install, no `ARKE_VLC_RUNTIME`, no network
  dependency in the path (updates disabled in that profile; no download step exists in the
  installer).
- Silent uninstall: exit 0, `arke.exe` removed, the per-user entry gone, profile-only changes
  (`ARKE_UNINSTALL_SANDBOX=1`).
- Guard: the machine-wide (HKLM) uninstall entry is fingerprinted before/after every step and
  was byte-identical at the end. The Windows Apps entry for the user's `C:\Program Files\Arke`
  install was verified pointing at that directory with version 0.27.0 and size 54,751 KB after
  the run; the user's three running processes were untouched throughout.

Disclosure: the first (unguarded) attempt of this test inherited the existing machine-wide
install's elevation and rewrote that HKLM entry; it was detected, the canonical values were
restored (backup of the polluted state kept as `hklm-key-polluted-backup.json`), and every later
attempt ran with the guard above. No user media, settings or program files were modified.

## Not covered here

Physical 4K60 presentation, native ARM64 hardware, signed A→B update/rollback and the native
license/source closure remain open (see `rendering-proof/evidence/remediation-20261208.md` and
`runtime-delivery/evidence/native-license-inventory.md`).
