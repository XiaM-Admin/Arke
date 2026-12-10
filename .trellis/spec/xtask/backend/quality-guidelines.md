# Quality Guidelines

## 1. Scope

`xtask` is the release tool behind `cargo xtask`. It uses `anyhow` (the workspace's tool-side error library) and prints progress to stdout. It never ships.

## 2. Error Handling

- Subcommand functions return `anyhow::Result<()>`; add `.context(...)` at each step so a failure names the file or command.
- `main` maps `Ok` to `ExitCode::SUCCESS` and `Err` to `ExitCode::FAILURE`, printing the error once.
- No `unwrap` on environment variables or file reads; secrets missing is a clean error, not a panic.
- A partially written `dist/` or changelog is worse than a failed run: write to a temp name and rename, or fail before writing.

## 3. Secrets and Destructive Steps

- `MINISIGN_SECRET_KEY` and `GITHUB_TOKEN` come from the environment; never print, never write them to a file, never include them in an error.
- Deletion (`dist/` cleanup) and upload (`publish`) happen only in their own explicit subcommands.
- `sign-check` is the safe way to validate a key without publishing.

## 4. Testing

- Unit tests live in `main.rs` under `#[cfg(test)]`; they cover parsing and pure transformations, not network uploads.
- A test must never call `publish`, edit a real `CHANGELOG.md` in place, or consume a real changeset.
- `cargo nextest run -p xtask` and `cargo lint` are the checks.

## 5. Review Checklist

- New subcommand appears in the `//!` list and in `CONTRIBUTING.md`.
- Version calculation still matches `CONTRIBUTING.md` (stable, RC, nightly).
- No secret can reach stdout, a log file, or a `Debug` output.
- Failure paths leave the repository unchanged.

## Reference Files

- `tools/xtask/src/main.rs` — command list, dispatch and `ExitCode` mapping.
- `tools/xtask/src/notes.rs` — changeset and changelog handling.
- `tools/xtask/src/i18n.rs` — locale status/missing/merge.
- `CONTRIBUTING.md` — the release procedure this tool implements.
