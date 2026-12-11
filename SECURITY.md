# Security policy

## Reporting a vulnerability

Please report security issues privately through
[GitHub Security Advisories](https://github.com/TheMille-Dev/WebUntis-MCP/security/advisories/new)
("Report a vulnerability" on the Security tab), or by opening a private
vulnerability report on the repository. Do **not** open a public issue for
security problems, and never include real credentials in a report — use
redacted examples.

You can expect an initial response within a few days. Fixes are released as
patch versions; affected release hashes are listed in the release notes.

## Scope & threat model

This is a local, single-user MCP server. It connects an AI agent running on
your machine to **your own** WebUntis account. Things it does by design:

- Your WebUntis password is stored in a local `.env` file (protect it with
  `chmod 600` on Linux/macOS or an ACL restricted to your user on Windows —
  the installers do this). It is kept in memory, sent only to your school's
  WebUntis server over HTTPS, and is **never** logged, never a tool argument,
  and never exposed to the agent or the MCP client.
- The server is read-only: no tool modifies anything in WebUntis.
- Diagnostics go to stderr and contain profile names and error codes only —
  no credentials, tokens, or timetable contents.
- Releases are checksum-verified (`SHA256SUMS`); the installers verify the
  download before installing.

Out of scope: the security of WebUntis itself, of your school's server, of
the MCP client/agent you connect it to, and of the machine storing `.env`.
If your WebUntis password is compromised, change it at your school — this
project cannot revoke server-side sessions.

## Supported versions

Only the latest release receives security fixes.
