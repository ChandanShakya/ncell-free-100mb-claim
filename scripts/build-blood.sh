#!/usr/bin/env bash
# Build the experimental Blood GUI and/or CLI (TUI) claim tools.
# Usage: scripts/build-blood.sh [gui|cli|both] [output-dir]
#   gui   native window (Linux needs wgpu-native v29 in /usr/local)
#   cli   terminal UI / headless claim tool
#   both  default
# Output defaults to ./dist
set -euo pipefail

what="${1:-both}"
out="${2:-dist}"
root="$(cd "$(dirname "$0")/.." && pwd)"

case "$what" in
  gui|cli|both) ;;
  -h|--help)
    sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
    ;;
  *)
    echo "usage: $0 [gui|cli|both] [output-dir]" >&2
    exit 2
    ;;
esac

if ! command -v blood >/dev/null 2>&1; then
  echo "error: blood toolchain not found in PATH" >&2
  echo "install: https://github.com/anomalyco/blood (pinned 0.0.25 in blood/workspace.blood)" >&2
  exit 1
fi
if ! command -v curl >/dev/null 2>&1; then
  echo "warning: curl not found; the built tools need curl at runtime (audited TLS transport)" >&2
fi
if [ "$what" != "cli" ] && [ "$(uname -s)" = "Linux" ] && [ ! -e /usr/local/lib/libwgpu_native.so ]; then
  echo "warning: wgpu-native not found in /usr/local; Blood GUI will build but exit at startup on Linux" >&2
  echo "         install wgpu-native v29 into /usr/local first (see blood/README.md)" >&2
fi

case "$out" in
  /*) ;;
  *) out="$root/$out" ;;
esac
mkdir -p "$out"
cd "$root/blood"

echo "==> blood pkg fetch"
blood pkg fetch

# Check only what we build: a whole-workspace check also loads the GUI.
if [ "$what" = "cli" ]; then
  echo "==> blood check claim.tui.main"
  blood check claim.tui.main
elif [ "$what" = "gui" ]; then
  echo "==> blood check claim.gui.main"
  blood check claim.gui.main
else
  echo "==> blood check"
  blood check
fi

if [ "$what" = "cli" ] || [ "$what" = "both" ]; then
  echo "==> building CLI (claim.tui.main)"
  blood build claim.tui.main -o "$out/ncell-claim-blood-cli"
  "$out/ncell-claim-blood-cli" --self-test
fi

if [ "$what" = "gui" ] || [ "$what" = "both" ]; then
  echo "==> building GUI (claim.gui.main)"
  blood build claim.gui.main -o "$out/ncell-claim-blood-gui"
  "$out/ncell-claim-blood-gui" --self-test || true
fi

echo "==> done:"
ls -la "$out"/ncell-claim-blood-* 2>/dev/null || true
