# Changelog

All notable changes to this project are documented here. The format is based
on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2026-12-11

First production release.

### Added

- Tools: `get_substitutions`, `get_homework`, `get_exams`, `get_absences`,
  `get_messages` (in addition to `get_timetable`).
- Multiple accounts/profiles via prefixed variables
  (`WEBUNTIS_<NAME>_SERVER_BASE`, …) and the optional `account` tool argument.
- Login-token caching with one automatic re-login on authentication rejection;
  timetable response caching (`WEBUNTIS_CACHE_TTL_SECS`, default 60 s).
- Request timeouts (30 s total / 10 s connect) and retries with backoff for
  transient network and HTTP 5xx/429 failures.
- Long timetable ranges are fetched automatically in 63-day windows instead
  of being rejected.
- Structured tool errors prefixed with `[CONFIG]`, `[INPUT]`, `[AUTH]`,
  `[NETWORK]`, `[UPSTREAM]` or `[DATA]`; startup diagnostics on stderr.
- Server identity (`webuntis-timetable-mcp` + version), protocol instructions,
  and read-only/idempotent/open-world tool annotations.
- GitHub Actions CI (format, clippy, tests on Linux/Windows/macOS) and a
  release workflow building Linux (x86_64/ARM64), Windows (x86_64) and macOS
  (x86_64/ARM64) assets with `SHA256SUMS`; `install.sh` (fixed repository and
  targets, creates the `.env` template) and `install.ps1` for Windows.
- `SECURITY.md`, `CONTRIBUTING.md`, and this changelog. A mock-WebUntis HTTP
  integration test covering the login/token/cache flow.

### Changed

- **Breaking:** `WEBUNTIS_SERVER_BASE` and `WEBUNTIS_SCHOOL` are now required;
  the previous built-in default school/URL were removed. The server refuses to
  start with a message naming the missing value.
- **Breaking:** lesson notes are now returned as a `notes` list (all texts,
  deduplicated) instead of the single `lstext` field; `code` is only present
  for non-regular lessons; `is_substitution` strictly means the teacher or
  subject was replaced (room-only changes set `is_room_change` only).
- Timetable lessons are sorted chronologically; malformed entries are skipped
  and reported via `skipped_entries` instead of failing the whole response.
- Lesson elements are read from all `position<N>` fields (previously only
  positions 1–7).

### Fixed

- Student resource IDs returned as strings are no longer quoted incorrectly.
- Login is serialized across parallel tool calls so simultaneous requests
  cannot invalidate each other's tokens.
- Windows: the `.env` can now be found via `WEBUNTIS_ENV_FILE`, next to the
  executable/repository root, and in `%APPDATA%\webuntis-timetable-mcp\`
  (previously only `XDG_CONFIG_HOME`/`HOME` were searched).
