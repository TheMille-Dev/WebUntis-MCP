# Contributing

Contributions are welcome — especially reports from students at other schools,
since WebUntis deployments differ a lot between schools.

## Setup

Requires Rust 1.88 or later (see `rust-version` in `Cargo.toml`).

```sh
cargo build --release   # binary in target/release/
cargo test              # unit tests + mock-WebUntis integration test
```

Copy `.env.example` to `.env` and fill in your own school's values to try the
server live. The tests do **not** need real credentials: they use fixtures
and a local mock HTTP server.

## Before opening a pull request

Run the same checks CI runs:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Guidelines:

- Keep the surface small and read-only. New tools must be read-only,
  annotated (`read_only_hint = true`), and must not accept credentials as
  arguments.
- Handle unexpected upstream shapes defensively: skip and count malformed
  entries instead of failing whole responses, and classify errors with the
  `[CONFIG]/[INPUT]/[AUTH]/[NETWORK]/[UPSTREAM]/[DATA]` codes in
  `src/untis.rs`.
- Never log credentials, tokens, or timetable contents. Diagnostics go to
  stderr only; stdout is the MCP protocol channel.
- Add tests for new parsing/config behaviour. If you test against a real
  school, redact personal data from any fixtures.
- Update `README.md`, `.env.example` (if config changes) and `CHANGELOG.md`
  with behaviour changes. Note breaking changes explicitly.

## Reporting bugs

Please include: your OS, how you installed (release asset name or commit),
the exact tool error text (`[CODE] …`), and — if you can — whether the same
request works in the WebUntis web/app. Never paste your `.env` or password.
If your school returns a timetable in a shape this server mishandles, a
redacted sample of the response structure is extremely helpful.
