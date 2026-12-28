# Releasing

1. Bump the version in `Cargo.toml` and update `Cargo.lock` with `cargo update -w`.
2. Add a `## <version>` entry to `CHANGELOG.md` with `### Fixed`, `### Added` and `### Changed`. Leave empty sections blank.
3. Commit, tag `v<version>`, and push both. GitHub creates the release and builds Linux.
4. Run `powershell -ExecutionPolicy Bypass -File packaging\release.ps1 v<version>` to build Windows on this PC and macOS on the Mac over SSH, and upload them.
5. If a local build is unavailable, run the Release workflow manually on GitHub with the missing platforms.
