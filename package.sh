set -eu

cd "$(dirname "$0")"
here=$PWD
dist=$here/dist
built=$(cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$dist"
program=$stage/pulse-tui
export CARGO_PROFILE_RELEASE_STRIP=true CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1

case "$(uname -s)" in
Darwin)
  label=macos
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target add "$target"
    cargo build --release -p pulse_tui --target "$target"
  done
  lipo -create -output "$program" \
    "$built/aarch64-apple-darwin/release/pulse-tui" \
    "$built/x86_64-apple-darwin/release/pulse-tui"
  if [ -n "${SIGN_IDENTITY:-}" ]; then
    codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$program"
  else
    codesign --force --sign - "$program"
  fi
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    ditto -c -k "$program" "$stage/notarize.zip"
    xcrun notarytool submit "$stage/notarize.zip" --keychain-profile "$NOTARY_PROFILE" --wait | tee "$stage/notary.txt"
    grep -q "status: Accepted" "$stage/notary.txt"
  fi
  ;;
Linux)
  case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) arch=$(uname -m) ;;
  esac
  label=linux-$arch
  if command -v cargo-zigbuild >/dev/null 2>&1; then
    cargo zigbuild --release -p pulse_tui --target "$arch-unknown-linux-gnu.2.17"
    cp "$built/$arch-unknown-linux-gnu/release/pulse-tui" "$program"
  else
    echo "cargo-zigbuild isn't installed, so this build needs Linux as new as this machine's or newer." >&2
    cargo build --release -p pulse_tui
    cp "$built/release/pulse-tui" "$program"
  fi
  ;;
*)
  echo "pulse-tui builds on macOS and Linux." >&2
  exit 1
  ;;
esac

chmod 755 "$program"
tar -czf "$dist/pulse-tui-$label.tar.gz" -C "$stage" pulse-tui
ls -lh "$dist"
