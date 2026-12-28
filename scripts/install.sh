#!/bin/sh
# Install ncell-free-100mb-claim (Linux / macOS).
# Usage:
#   ./install.sh [rust-gui|rust-tui|go-gui|go-tui|python-gui|python-tui|blood-gui|blood-tui]   # install local binary next to this script or in ./dist
#   REPO=ChandanShakya/ncell-free-100mb-claim ./install.sh go-gui   # download latest release
# Uninstall: rm ~/.local/bin/ncell-claim-*
set -eu
APP="${1:-rust-gui}"
DEST="${INSTALL_DIR:-$HOME/.local/bin}"
mkdir -p "$DEST"
case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=darwin ;;
  *) echo "Use install.ps1 on Windows." >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ARCH=amd64 ;;
  arm64|aarch64) ARCH=arm64 ;;
  *) echo "Unsupported arch: $(uname -m)" >&2; exit 1 ;;
esac
NAME="ncell-claim-${APP}-${OS}-${ARCH}"
# Local binary first.
for candidate in "./$NAME" "./dist/$NAME" "$(dirname "$0")/$NAME" "$(dirname "$0")/../dist/$NAME"; do
  if [ -f "$candidate" ]; then
    install -m 0755 "$candidate" "$DEST/$NAME"
    echo "Installed $DEST/$NAME"
    echo "Run it: $NAME   (native window; close asks quit/background)"
    exit 0
  fi
done
# Download from GitHub Releases.
REPO="${REPO:-ChandanShakya/ncell-free-100mb-claim}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
echo "Downloading $NAME from github.com/$REPO releases..."
curl -fsSL -o "$TMP/$NAME" "https://github.com/$REPO/releases/latest/download/$NAME"
if curl -fsSL -o "$TMP/SHA256SUMS" "https://github.com/$REPO/releases/latest/download/SHA256SUMS" 2>/dev/null; then
  (cd "$TMP" && grep " $NAME\$" SHA256SUMS | sha256sum -c -) || {
    echo "Checksum verification failed; not installing." >&2; exit 1; }
else
  echo "Warning: SHA256SUMS not found; skipping checksum verification." >&2
fi
install -m 0755 "$TMP/$NAME" "$DEST/$NAME"
echo "Installed $DEST/$NAME"
echo "Run it: $NAME"
echo "Uninstall: rm $DEST/$NAME"
