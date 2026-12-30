set -eu

repo=PulseReader/pulse_tui
into=${PULSE_TUI_INSTALL:-$HOME/.local/bin}

case "$(uname -s)" in
Darwin) label=macos ;;
Linux)
  case "$(uname -m)" in
  x86_64 | amd64) label=linux-x86_64 ;;
  aarch64 | arm64) label=linux-aarch64 ;;
  *)
    echo "There is no pulse-tui build for $(uname -m)." >&2
    exit 1
    ;;
  esac
  ;;
*)
  echo "pulse-tui runs on macOS and Linux." >&2
  exit 1
  ;;
esac

if [ -n "${PULSE_TUI_VERSION:-}" ]; then
  from=https://github.com/$repo/releases/download/v${PULSE_TUI_VERSION#v}
else
  from=https://github.com/$repo/releases/latest/download
fi
from=${PULSE_TUI_FROM:-$from}
file=pulse-tui-$label.tar.gz

fetched=$(mktemp -d)
trap 'rm -rf "$fetched"' EXIT
echo "Downloading $from/$file"
if command -v curl >/dev/null 2>&1; then
  curl -fsSL "$from/$file" -o "$fetched/$file"
else
  wget -q "$from/$file" -O "$fetched/$file"
fi
tar -xzf "$fetched/$file" -C "$fetched"

mkdir -p "$into"
cp "$fetched/pulse-tui" "$into/.pulse-tui.new"
chmod 755 "$into/.pulse-tui.new"
mv -f "$into/.pulse-tui.new" "$into/pulse-tui"
version=$("$into/pulse-tui" --version)
echo "Installed $version in $into."
case ":$PATH:" in
*":$into:"*) ;;
*) echo "To run it by name, add this to your shell's settings: export PATH=\"$into:\$PATH\"" ;;
esac
