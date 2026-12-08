# WebUntis Timetable MCP

A minimal, read-only MCP server for one WebUntis account. It exposes only
`get_timetable`; credentials stay local and are never tool arguments.

## Install on Linux

After a versioned GitHub release is published, install the prebuilt binary:

```sh
curl -fsSL https://github.com/KnitnatsnoK/WebUntisServer/releases/latest/download/install.sh | sh
```

The installer supports Linux x86_64 and ARM64, verifies the release checksum,
installs to `~/.local/bin`, and creates the private configuration directory
`~/.config/webuntis-timetable-mcp`. It does not require Rust or root access.

## Configure credentials

Create `${XDG_CONFIG_HOME:-$HOME/.config}/webuntis-timetable-mcp/.env`:

```env
WEBUNTIS_SERVER_BASE=https://<your-school>.webuntis.com/WebUntis
WEBUNTIS_SCHOOL=<school-name>
WEBUNTIS_USER=<your-username>
WEBUNTIS_PASSWORD=<your-password>
WEBUNTIS_USERAGENT=Mozilla/5.0
```

The server defaults to the HGKA WebUntis URL and school if the first two
settings are omitted. Protect the file because it contains your password:

```sh
chmod 600 "${XDG_CONFIG_HOME:-$HOME/.config}/webuntis-timetable-mcp/.env"
```

## Build from source

Requires Rust 1.88 or later.

```sh
cargo build --release
```

The executable is `target/release/webuntis-timetable-mcp`.

## Connect an agent

Add the installed executable to your agent's MCP configuration:

```json
{
  "mcpServers": {
    "webuntis": {
      "command": "/home/<user>/.local/bin/webuntis-timetable-mcp"
    }
  }
}
```

The server uses standard MCP stdio. The agent starts it and discovers
`get_timetable`; credentials are loaded from the private config file, not the
agent configuration.

## Claude Code setup

After installing the binary and creating the credentials file above, register
the MCP server for all your Claude Code projects:

```sh
claude mcp add --scope user --transport stdio webuntis -- \
  "$HOME/.local/bin/webuntis-timetable-mcp"
```

Claude Code starts the server when needed. Run `claude mcp list` to check its
status, or `/mcp` inside Claude Code to review or approve the connection. Do not
put WebUntis credentials in the MCP command or Claude configuration; the server
loads them from its local `.env` file.

If you built from source instead of installing a release, replace the command
path with `"$PWD/target/release/webuntis-timetable-mcp"` while in the project
directory. A reusable prompt for timetable requests is in
[CLAUDE_CODE_AGENT_PROMPT.md](./CLAUDE_CODE_AGENT_PROMPT.md).

## Tool

`get_timetable(start?, end?)` accepts optional `YYYY-MM-DD` dates. If omitted,
it returns Monday through Friday of the current week. The response includes the
date range and lessons with subjects, teachers, rooms, substitution details,
and notes. Date ranges are limited to 63 days.
