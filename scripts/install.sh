#!/bin/sh
# Installs Pulse on macOS and Linux:
#   curl -fsSL https://github.com/NoelRevotn/Pulse/releases/latest/download/install.sh | sh
#
# Downloads the latest release to ~/.pulse/bin, checks it against the
# release's SHA256SUMS, then opens Pulse's setup window. This script never
# touches Claude Code's settings: the window shows that change and asks first.
#
# PULSE_DOWNLOAD: another place to download from (a folder or URL holding the
# same files), for testing before a release exists.
set -eu

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) asset=pulse-macos-arm64 ;;
  Darwin-x86_64) asset=pulse-macos-x64 ;;
  Linux-x86_64) asset=pulse-linux-x64 ;;
  *) echo "Pulse has no build for $(uname -s) $(uname -m) yet." >&2; exit 1 ;;
esac
base="${PULSE_DOWNLOAD:-https://github.com/NoelRevotn/Pulse/releases/latest/download}"
bin="$HOME/.pulse/bin"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fetch() {
  if [ -d "$base" ]; then cp "$base/$1" "$tmp/$1"
  else curl -fsSL "$base/$1" -o "$tmp/$1"; fi
}

echo "Downloading Pulse..."
fetch "$asset"
fetch SHA256SUMS
want="$(awk -v a="$asset" '{ f = $NF; sub(/^\*/, "", f) } f == a { print tolower($1); exit }' "$tmp/SHA256SUMS")"
if command -v sha256sum >/dev/null; then got="$(sha256sum "$tmp/$asset" | cut -d' ' -f1)"
else got="$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1)"; fi
if [ -z "$want" ] || [ "$got" != "$want" ]; then
  echo "The download does not match its checksum; nothing was installed." >&2
  exit 1
fi

mkdir -p "$bin"
# Replace by rename: a running bar keeps its old copy until it exits.
cp "$tmp/$asset" "$bin/pulse.new"
chmod +x "$bin/pulse.new"
mv -f "$bin/pulse.new" "$bin/pulse"
echo "Pulse is installed in $bin. Opening setup..."
nohup "$bin/pulse" setup >/dev/null 2>&1 &
