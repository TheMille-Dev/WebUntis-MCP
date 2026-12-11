# WebUntis MCP

[![CI](https://github.com/TheMille-Dev/WebUntis-MCP/actions/workflows/ci.yml/badge.svg)](https://github.com/TheMille-Dev/WebUntis-MCP/actions/workflows/ci.yml)

A read-only [MCP](https://modelcontextprotocol.io/) server for
[WebUntis](https://webuntis.com/) timetables, substitutions, homework, exams,
absences and messages. One small Rust binary, stdio transport: your agent
starts it on demand, calls a tool, and it exits. Credentials live in a local
`.env` file — never in the MCP config, never as tool arguments.

> Not affiliated with Untis GmbH. WebUntis is a trademark of its respective owner.

## Tools

| Tool | What it returns | Dates if omitted |
| --- | --- | --- |
| `get_timetable` | Your lessons: subjects, teachers, rooms, cancellations, substitutions, room changes, notes | Mon–Fri of the current week |
| `get_substitutions` | Only changed lessons (cancelled / substituted / room changed) | Mon–Fri of the current week |
| `get_homework` | Homework assignments (as provided by WebUntis) | Today + 6 days |
| `get_exams` | Exams and tests (as provided by WebUntis) | Today + 29 days |
| `get_absences` | Registered absences with excuse status | Today + 29 days |
| `get_messages` | Inbox messages/notifications | — |

All date arguments are optional `YYYY-MM-DD`. Long timetable ranges work too:
they are fetched automatically in 63-day windows. Every tool accepts an
optional `account` argument to select a non-default profile (see
[Multiple accounts](#multiple-accounts)).

## Quick start

### 1. Install the binary

**Linux** (x86_64 / ARM64, verifies the release checksum):

```sh
curl -fsSL https://github.com/TheMille-Dev/WebUntis-MCP/releases/latest/download/install.sh | sh
```

The script is part of this repository; if the one-liner above is unavailable,
download `install.sh` from the [latest release](https://github.com/TheMille-Dev/WebUntis-MCP/releases/latest)
and run it. It installs to `~/.local/bin` and creates
`~/.config/webuntis-timetable-mcp/.env` from a template.

**Windows**: download `webuntis-timetable-mcp-x86_64-pc-windows-msvc.zip` from
the [latest release](https://github.com/TheMille-Dev/WebUntis-MCP/releases/latest),
extract it somewhere permanent (e.g. `%LOCALAPPDATA%\Programs\WebUntisMCP`),
or clone this repo and run `.\install.ps1`, which downloads the release,
verifies its checksum, installs the `.exe`, creates the `.env` template under
`%APPDATA%\webuntis-timetable-mcp\`, restricts its permissions to your user,
and adds the install directory to your user `PATH`.

**macOS**: download the `…-apple-darwin.tar.gz` for your architecture, extract
it, and put the binary on your `PATH`
(`xattr -d com.apple.quarantine webuntis-timetable-mcp` if Gatekeeper blocks it).

**From source** (any OS, needs Rust 1.88+):

```sh
cargo build --release
# binary: target/release/webuntis-timetable-mcp (.exe on Windows)
```

### 2. Find your WebUntis settings

You need four values. Finding them takes about a minute:

1. Open WebUntis in your browser and open the **login page** (or your timetable).
2. Look at the **address bar**:
   - `WEBUNTIS_SERVER_BASE` — everything up to and including `/WebUntis`,
     e.g. `https://<school>.webuntis.com/WebUntis`. Some schools use their own
     domain, e.g. `https://untis.<school>.tld/WebUntis` — copy whatever host
     your browser shows.
   - `WEBUNTIS_SCHOOL` — the `school` value in the page URL after `?school=`,
     copied exactly (it is case-sensitive).
     Example: `…/WebUntis/?school=example` → `example`.
3. `WEBUNTIS_USER` and `WEBUNTIS_PASSWORD` — the same credentials you use to
   log in to WebUntis in the browser.

There are **no default values** for server or school — every school is
configured explicitly, and the server refuses to start with a clear error
telling you which value is missing or still a placeholder.

### 3. Create your `.env`

Copy [`.env.example`](./.env.example) to `.env` and fill in the four values.
Where the file must live depends on how you installed:

| Setup | `.env` location |
| --- | --- |
| Linux installer | `${XDG_CONFIG_HOME:-~/.config}/webuntis-timetable-mcp/.env` |
| Windows installer | `%APPDATA%\webuntis-timetable-mcp\.env` |
| Built from source | `.env` in the repository root (found automatically), or anywhere — point `WEBUNTIS_ENV_FILE` at it |

Lookup order at startup: `WEBUNTIS_ENV_FILE`, then `.env` next to the
executable (and the repository root for `target/release` builds), then the
config locations above, then `.env` in the current working directory.

Protect the file — it contains your password:

```sh
chmod 600 ~/.config/webuntis-timetable-mcp/.env   # Linux/macOS
```

```powershell
icacls "$env:APPDATA\webuntis-timetable-mcp\.env" /inheritance:r /grant:r "$env:USERNAME:F"   # Windows
```

If your password contains spaces, `#`, or quotes, wrap it in single quotes in
`.env`: `WEBUNTIS_PASSWORD='my pa#ssword'`.

### 4. Connect your agent

Generic MCP client config (Claude Desktop, Cursor, VS Code, … — see
[`mcp-config.example.json`](./mcp-config.example.json)):

```json
{
  "mcpServers": {
    "webuntis": {
      "command": "/home/<you>/.local/bin/webuntis-timetable-mcp"
    }
  }
}
```

Claude Code:

```sh
claude mcp add --scope user --transport stdio webuntis -- webuntis-timetable-mcp
claude mcp list   # verify, then ask Claude e.g. "What's on my timetable this week?"
```

Kilo (project `kilo.json`):

```json
{
  "mcp": {
    "webuntis": {
      "type": "local",
      "command": ["webuntis-timetable-mcp"],
      "enabled": true
    }
  }
}
```

If your `.env` is not in a location the server searches automatically, add
`"WEBUNTIS_ENV_FILE": "<absolute path to .env>"` to the environment of the
server entry (`env` in generic config, `environment` in Kilo). Never put the
credentials themselves in the MCP config.

A reusable prompt for timetable questions is in
[CLAUDE_CODE_AGENT_PROMPT.md](./CLAUDE_CODE_AGENT_PROMPT.md).

## Multiple accounts

Add a second school by prefixing every variable with a profile name:

```env
WEBUNTIS_WORK_SERVER_BASE=https://<other-school>.webuntis.com/WebUntis
WEBUNTIS_WORK_SCHOOL=<other-school-name>
WEBUNTIS_WORK_USER=<username>
WEBUNTIS_WORK_PASSWORD=<password>
```

Then pass `account: "work"` to any tool. The unprefixed variables are the
default profile. Profile names are case-insensitive.

## Configuration reference

| Variable | Required | Meaning |
| --- | --- | --- |
| `WEBUNTIS_SERVER_BASE` | yes | WebUntis base URL of your school, e.g. `https://<school>.webuntis.com/WebUntis` |
| `WEBUNTIS_SCHOOL` | yes | School identifier from the login URL (`?school=…`), case-sensitive |
| `WEBUNTIS_USER` | yes | Your WebUntis username |
| `WEBUNTIS_PASSWORD` | yes | Your WebUntis password |
| `WEBUNTIS_USERAGENT` | no | User agent sent to WebUntis (default `Mozilla/5.0`) |
| `WEBUNTIS_CACHE_TTL_SECS` | no | Timetable cache lifetime in seconds (default `60`, `0` disables) |
| `WEBUNTIS_ENV_FILE` | no | Explicit path to the `.env` file (usually set by the MCP client config) |

The same variables with a profile prefix (`WEBUNTIS_<NAME>_…`) define
additional accounts.

## Behaviour & errors

- Requests use a 30 s timeout, retry transient network/HTTP-5xx failures
  three times with backoff, cache the login token (re-logging in once if
  WebUntis rejects it), and cache timetable responses per profile.
- Malformed individual lessons are skipped and counted in `skipped_entries`
  instead of failing the whole response.
- Tool errors are prefixed with a code: `[CONFIG]` (missing/invalid settings,
  also reported at startup), `[AUTH]` (credentials or school rejected),
  `[NETWORK]`, `[UPSTREAM]`, `[DATA]` (unexpected response shape), `[INPUT]`
  (bad arguments such as an unknown profile name). Diagnostics go to stderr;
  stdout carries only MCP protocol messages.
- `is_substitution` means the teacher or subject was replaced (originals are
  in `original_teachers`/`original_subjects`); `is_room_change` is separate;
  `code` carries the WebUntis status (`CANCELLED`, `CHANGED`, …) when it is
  not a regular lesson.

## Troubleshooting

- **`[CONFIG] … is missing or still a placeholder`** — fill in every required
  value in `.env` (see [Find your WebUntis settings](#2-find-your-webuntis-settings)).
- **`[AUTH] … check WEBUNTIS_USER, WEBUNTIS_PASSWORD and WEBUNTIS_SCHOOL`** —
  username/password don't match, or the school value is wrong/case-mismatched.
  Verify by logging in at `WEBUNTIS_SERVER_BASE` in your browser.
- **Empty lists from homework/exams/messages** — some schools do not enable
  these features, or none exist in the requested range. Widen the dates.
  A `[AUTH] … denied access (HTTP 403) even after re-login` error on
  homework/messages means WebUntis itself refuses that feature for your
  account (permission or module not enabled at your school) — credentials
  are fine, as the other tools keep working.
- **Server does not appear in your agent** — run the binary by hand; it
  prints the startup error (or, if it starts, MCP servers wait silently on
  stdin — that is expected). Check `kilo mcp list` / `claude mcp list`.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test            # includes a mock-WebUntis HTTP integration test
cargo build --release
```

CI runs the same checks on Linux, Windows and macOS. Releases are built by
GitHub Actions (`.github/workflows/release.yml`) for Linux (x86_64/ARM64),
Windows (x86_64) and macOS (x86_64/ARM64) with a `SHA256SUMS` file.

## Security

Credentials stay on your machine, are never tool arguments, and are never
logged. See [SECURITY.md](./SECURITY.md) for the threat model and how to
report a vulnerability.

## License

[MIT](./LICENSE)
