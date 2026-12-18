#!/usr/bin/env bash
#
# Build and sign the standalone Goble Computer Use helper app bundle used for
# macOS TCC (Accessibility + Screen Recording). The app keeps its own bundle
# identity (`goble-cua-helper.app` / `com.goble.computer-use`, dev variant
# `goble-cua-helper-dev.app` / `com.goble.computer-use.dev`) so macOS attributes
# permissions to this helper rather than the host app.
#
# The Swift helper source is reused from the MIT-licensed DSH macOS helper; see
# crates/goble-cua/native/macos/ATTRIBUTION.md and THIRD-PARTY-NOTICES.md.
#
# Usage (on macOS):
#   scripts/build-macos-cua-helper.sh
#   scripts/build-macos-cua-helper.sh --variant release --identity "Developer ID Application: ..."
#
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
NATIVE_DIR="$ROOT_DIR/crates/goble-cua/native/macos"

case "$(uname -m)" in
    arm64|aarch64) DEFAULT_ARCH="arm64" ;;
    x86_64|amd64) DEFAULT_ARCH="x86_64" ;;
    *) DEFAULT_ARCH="$(uname -m)" ;;
esac

VARIANT="dev"
ARCH="$DEFAULT_ARCH"
IDENTITY="${APPLE_SIGNING_IDENTITY:--}"
KEYCHAIN=""
OUTDIR=""
SCRATCH_PATH=""

usage() {
    cat <<EOF
Usage: $(basename "$0") [options]

Build and ad-hoc or Developer ID sign the Goble macOS CUA helper .app bundle.

Options:
  --variant dev|release  Bundle identity variant (default: dev)
  --arch arm64|x86_64    Target architecture (default: host)
  --identity ID          codesign identity or SHA-1 (default: \$APPLE_SIGNING_IDENTITY or "-" ad-hoc)
  --keychain PATH        Absolute keychain path for --identity
  --output-directory DIR Output directory for content-addressed generations
                         (default: crates/goble-cua/native/macos/bin/darwin-<arch>)
  --scratch-path DIR     Swift build scratch directory
  -h, --help             Show this help

The generated app bundle is signed with hardened runtime and verified with
`codesign --verify --strict`. Release builds still need notarization by the
release pipeline; this script does not publish or release artifacts.
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --variant) VARIANT="${2:?--variant needs a value}"; shift 2 ;;
        --arch) ARCH="${2:?--arch needs a value}"; shift 2 ;;
        --identity) IDENTITY="${2:?--identity needs a value}"; shift 2 ;;
        --keychain) KEYCHAIN="${2:?--keychain needs a path}"; shift 2 ;;
        --output-directory|--outdir) OUTDIR="${2:?--output-directory needs a path}"; shift 2 ;;
        --scratch-path) SCRATCH_PATH="${2:?--scratch-path needs a path}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1 (try --help)" >&2; exit 2 ;;
    esac
done

[[ "$(uname -s)" == "Darwin" ]] || {
    echo "error: build-macos-cua-helper.sh only runs on macOS" >&2
    exit 1
}
[[ "$VARIANT" == "release" || "$VARIANT" == "dev" ]] || {
    echo "error: --variant must be release or dev" >&2
    exit 2
}
case "$ARCH" in
    arm64|aarch64) ARCH="arm64" ;;
    x86_64|x64) ARCH="x86_64" ;;
    *) echo "error: unsupported arch $ARCH" >&2; exit 2 ;;
esac
ARCH_DIR="arm64"
[[ "$ARCH" == "x86_64" ]] && ARCH_DIR="x64"

if [[ -z "$OUTDIR" ]]; then
    OUTDIR="$NATIVE_DIR/bin/darwin-$ARCH_DIR"
fi
for tool in /usr/bin/xcrun /usr/bin/codesign; do
    [[ -x "$tool" ]] || { echo "error: required tool $tool not found" >&2; exit 1; }
done
command -v python3 >/dev/null 2>&1 || { echo "error: python3 is required" >&2; exit 1; }

ARGS=(/usr/bin/xcrun python3 "$NATIVE_DIR/build_app.py"
    --arch "$ARCH" --variant "$VARIANT" --identity "$IDENTITY"
    --output-directory "$OUTDIR")
if [[ -n "$SCRATCH_PATH" ]]; then
    ARGS+=(--scratch-path "$SCRATCH_PATH")
fi
if [[ -n "$KEYCHAIN" ]]; then
    ARGS+=(--keychain "$KEYCHAIN")
fi

echo "==> Building $VARIANT macOS CUA helper ($ARCH) into $OUTDIR" >&2
exec "${ARGS[@]}"
