#!/bin/sh
set -eu

repo="TheMille-Dev/WebUntis-MCP"
install_dir="${WEBUNTIS_MCP_INSTALL_DIR:-$HOME/.local/bin}"
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"

if [ "$(uname -s)" != "Linux" ]; then
    echo "This installer currently supports Linux only." >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64) target="x86_64-unknown-linux-gnu" ;;
    aarch64|arm64) target="aarch64-unknown-linux-gnu" ;;
    *)
        echo "Unsupported Linux architecture: $(uname -m)" >&2
        exit 1
        ;;
esac

archive="webuntis-timetable-mcp-${target}.tar.gz"
release_url="https://github.com/${repo}/releases/latest/download"
temp_dir="$(mktemp -d)"
trap 'rm -rf "$temp_dir"' 0
trap 'exit 1' HUP INT TERM

curl --fail --location --silent --show-error \
    "${release_url}/${archive}" \
    --output "${temp_dir}/${archive}"
curl --fail --location --silent --show-error \
    "${release_url}/SHA256SUMS" \
    --output "${temp_dir}/SHA256SUMS"

expected_hash="$(awk -v file="$archive" '$2 == file { print $1; exit }' "${temp_dir}/SHA256SUMS")"
if [ "${#expected_hash}" -ne 64 ]; then
    echo "No valid checksum was published for ${archive}." >&2
    exit 1
fi

actual_hash="$(sha256sum "${temp_dir}/${archive}" | awk '{print $1}')"
if [ "$expected_hash" != "$actual_hash" ]; then
    echo "Checksum verification failed." >&2
    exit 1
fi

tar -xzf "${temp_dir}/${archive}" -C "$temp_dir"
mkdir -p "$install_dir"
install -m 755 "${temp_dir}/webuntis-timetable-mcp" "${install_dir}/webuntis-timetable-mcp"

config_dir="${config_home}/webuntis-timetable-mcp"
mkdir -p "$config_dir"
chmod 700 "$config_dir"
if [ -f "${config_dir}/.env" ]; then
    chmod 600 "${config_dir}/.env"
else
    cat > "${config_dir}/.env" <<'EOF'
# Fill in your WebUntis settings here (all four lines are required).
# How to find them: open WebUntis in your browser and log in.
#   WEBUNTIS_SERVER_BASE = address bar up to /WebUntis, e.g.
#     https://<school>.webuntis.com/WebUntis
#   WEBUNTIS_SCHOOL = "school" value in the login URL (?school=...), case-sensitive
#   WEBUNTIS_USER / WEBUNTIS_PASSWORD = your normal WebUntis login
WEBUNTIS_SERVER_BASE=https://<your-school>.webuntis.com/WebUntis
WEBUNTIS_SCHOOL=<school-name>
WEBUNTIS_USER=<your-username>
WEBUNTIS_PASSWORD=<your-password>
EOF
    chmod 600 "${config_dir}/.env"
fi

printf 'Installed %s\n' "${install_dir}/webuntis-timetable-mcp"
if [ ! -f "${config_dir}/.env" ]; then
    printf 'Create %s/.env with your WebUntis settings before connecting an agent.\n' "$config_dir"
fi
case ":${PATH}:" in
    *":${install_dir}:"*) ;;
    *) printf 'Add %s to PATH, or use its full path in your MCP config.\n' "$install_dir" ;;
esac
