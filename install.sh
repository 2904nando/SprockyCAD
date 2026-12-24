#!/bin/sh
# SprockyCAD installer for macOS and Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.sh | sh -s -- --channel preview/some-feature
#
# Options: --channel <stable | main | preview/name>   (default: main)
#          --dir <folder to install into>             (default: ~/.local/bin)
set -eu

REPO="2904nando/SprockyCAD"
CHANNEL="main"
DIR="${SPROCKY_INSTALL_DIR:-$HOME/.local/bin}"

while [ $# -gt 0 ]; do
  case "$1" in
    --channel) CHANNEL="$2"; shift 2 ;;
    --dir) DIR="$2"; shift 2 ;;
    *) echo "install.sh: unknown option '$1'" >&2; exit 2 ;;
  esac
done

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Darwin-x86_64) target="x86_64-apple-darwin" ;;
  Linux-x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-gnu" ;;
  *) echo "install.sh: no SprockyCAD build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

if [ "$CHANNEL" = "stable" ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  slug=$(printf %s "$CHANNEL" | sed 's/[^A-Za-z0-9]/-/g')
  base="https://github.com/$REPO/releases/download/channel-$slug"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading SprockyCAD ($CHANNEL, $target)..."
if ! curl -fsSL "$base/sprocky-$target" -o "$tmp/sprocky"; then
  echo "install.sh: channel '$CHANNEL' has no build for $target yet" >&2
  exit 1
fi
curl -fsSL "$base/sprocky-$target.sha256" -o "$tmp/sum"

expected=$(cut -d' ' -f1 "$tmp/sum")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/sprocky" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$tmp/sprocky" | cut -d' ' -f1)
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  echo "install.sh: the download does not match its published checksum; nothing was installed" >&2
  exit 1
fi

mkdir -p "$DIR"
chmod +x "$tmp/sprocky"
mv "$tmp/sprocky" "$DIR/sprocky"

config="${XDG_CONFIG_HOME:-$HOME/.config}/sprocky"
mkdir -p "$config"
printf '%s\n' "$CHANNEL" > "$config/channel"

echo "Installed to $DIR/sprocky"
"$DIR/sprocky" version || true

case ":$PATH:" in
  *":$DIR:"*) ;;
  *)
    echo
    echo "$DIR is not on your PATH. Add it by running:"
    case "${SHELL:-}" in
      */zsh) echo "  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.zshrc && exec zsh" ;;
      */bash) echo "  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.bashrc && exec bash" ;;
      *) echo "  export PATH=\"$DIR:\$PATH\"" ;;
    esac
    ;;
esac
