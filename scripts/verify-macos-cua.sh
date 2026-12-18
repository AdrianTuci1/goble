#!/usr/bin/env bash
#
# Local macOS verification for the Goble macOS computer-use backend (TODO JT2).
# Linux cannot compile Apple frameworks, so this script runs only on a Mac with
# Xcode Command Line Tools / Swift 6 and a logged-in desktop session for the
# native smoke checks. It never publishes or releases artifacts.
#
# It:
#   1. builds and signs the standalone `goble-cua-helper.app` (dev identity by default),
#   2. verifies the code signature and runs the Swift unit tests,
#   3. runs the packaged native protocol smoke (capabilities/permission status/cleanup),
#   4. runs `cargo test -p goble-cua` and `goble-core` CUA tests,
#   5. runs the Rust `goble-cua-helper` -> Swift helper bridge smoke and prints PASS.
#
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
NATIVE_DIR="$ROOT_DIR/crates/goble-cua/native/macos"

VARIANT="dev"
case "$(uname -m)" in
    arm64|aarch64) DEFAULT_ARCH="arm64" ;;
    x86_64|amd64) DEFAULT_ARCH="x86_64" ;;
    *) DEFAULT_ARCH="$(uname -m)" ;;
esac
ARCH="$DEFAULT_ARCH"
IDENTITY="${APPLE_SIGNING_IDENTITY:--}"
KEYCHAIN=""
SKIP_NATIVE_TEST=0
SKIP_SWIFT_TESTS=0
SKIP_RUST_TESTS=0
SKIP_BRIDGE_SMOKE=0
KEEP_GOING=0

usage() {
    cat <<EOF
Usage: $(basename "$0") [options]

Build and verify the macOS computer-use helper/provider locally on macOS.

Options:
  --variant dev|release    Helper bundle variant (default: dev)
  --arch arm64|x86_64      Target architecture (default: host)
  --identity ID            codesign identity/SHA-1 (default: \$APPLE_SIGNING_IDENTITY or "-")
  --keychain PATH          Absolute keychain path for --identity
  --skip-native-test       Skip the packaged native JSONL smoke (GUI/permission-free)
  --skip-swift-tests       Skip Swift unit tests
  --skip-rust-tests        Skip cargo tests
  --skip-bridge-smoke      Skip Rust helper -> Swift helper bridge smoke
  -h, --help               Show this help

Run this in a logged-in macOS 14+ desktop session. The smoke checks do not
request Accessibility or Screen Recording permissions and do not operate on
other applications. Full AX/input/screenshot behavior requires granting the
built helper app both permissions in System Settings > Privacy & Security.
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --variant) VARIANT="${2:?--variant needs a value}"; shift 2 ;;
        --arch) ARCH="${2:?--arch needs a value}"; shift 2 ;;
        --identity) IDENTITY="${2:?--identity needs a value}"; shift 2 ;;
        --keychain) KEYCHAIN="${2:?--keychain needs a path}"; shift 2 ;;
        --skip-native-test) SKIP_NATIVE_TEST=1; shift ;;
        --skip-swift-tests) SKIP_SWIFT_TESTS=1; shift ;;
        --skip-rust-tests) SKIP_RUST_TESTS=1; shift ;;
        --skip-bridge-smoke) SKIP_BRIDGE_SMOKE=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "error: unknown argument: $1 (try --help)" >&2; exit 2 ;;
    esac
done

[[ "$(uname -s)" == "Darwin" ]] || {
    echo "error: verify-macos-cua.sh only runs on macOS (Apple frameworks/Swift are unavailable on Linux)" >&2
    exit 1
}
case "$ARCH" in
    arm64|aarch64) ARCH="arm64"; ARCH_DIR="arm64" ;;
    x86_64|x64) ARCH="x86_64"; ARCH_DIR="x64" ;;
    *) echo "error: unsupported arch $ARCH" >&2; exit 2 ;;
esac
command -v python3 >/dev/null 2>&1 || { echo "error: python3 is required" >&2; exit 1; }
command -v cargo >/dev/null 2>&1 || { echo "error: cargo is required" >&2; exit 1; }
command -v xcrun >/dev/null 2>&1 || { echo "error: xcrun (Xcode CLT) is required" >&2; exit 1; }

echo "==> [1/5] Build and sign standalone helper app ($VARIANT, $ARCH)"
BUILD_ARGS=(--variant "$VARIANT" --arch "$ARCH" --identity "$IDENTITY")
if [[ -n "$KEYCHAIN" ]]; then
    BUILD_ARGS+=(--keychain "$KEYCHAIN")
fi
"$ROOT_DIR/scripts/build-macos-cua-helper.sh" "${BUILD_ARGS[@]}"
BIN_DIR="$NATIVE_DIR/bin/darwin-$ARCH_DIR"
EXECUTABLE="$(/usr/bin/xcrun python3 - "$BIN_DIR" "$VARIANT" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
variant = sys.argv[2]
app_name = "goble-cua-helper-dev.app" if variant == "dev" else "goble-cua-helper.app"
bundle = json.loads((root / "current.json").read_text())["bundle"]
path = root / bundle / app_name / "Contents/MacOS/goble-cua-native"
if not path.is_file():
    raise SystemExit(f"missing built helper executable: {path}")
print(path)
PY
)"
APP_BUNDLE="$(cd "$(dirname "$EXECUTABLE")/../../.." && pwd)"
echo "    executable: $EXECUTABLE"
echo "    app bundle: $APP_BUNDLE"
/usr/bin/codesign --verify --strict --verbose=2 "$APP_BUNDLE"

if [[ "$SKIP_SWIFT_TESTS" -eq 0 ]]; then
    echo "==> [2/5] Swift unit tests"
    /usr/bin/xcrun python3 "$NATIVE_DIR/tests/test_swift.py"
else
    echo "==> [2/5] Swift unit tests (skipped)"
fi

if [[ "$SKIP_NATIVE_TEST" -eq 0 ]]; then
    echo "==> [3/5] Native helper protocol smoke (capabilities, permission status, cleanup)"
    /usr/bin/xcrun python3 "$NATIVE_DIR/tests/smoke.py" "$EXECUTABLE"
else
    echo "==> [3/5] Native helper protocol smoke (skipped)"
fi

export GOBLE_CUA_MACOS_HELPER="$EXECUTABLE"
if [[ "$SKIP_RUST_TESTS" -eq 0 ]]; then
    echo "==> [4/5] Rust tests (goble-cua + goble-core CUA)"
    cargo test --manifest-path "$ROOT_DIR/Cargo.toml" -p goble-cua
    cargo test --manifest-path "$ROOT_DIR/Cargo.toml" -p goble-core --lib cua
else
    echo "==> [4/5] Rust tests (skipped)"
fi

if [[ "$SKIP_BRIDGE_SMOKE" -eq 0 ]]; then
    echo "==> [5/5] Rust goble-cua-helper -> Swift helper bridge smoke"
    cargo build --manifest-path "$ROOT_DIR/Cargo.toml" -p goble-cua --bin goble-cua-helper
    TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
    RUST_HELPER="$TARGET_DIR/debug/goble-cua-helper"
    [[ -x "$RUST_HELPER" ]] || { echo "error: built Rust helper not found at $RUST_HELPER" >&2; exit 1; }
    GOBLE_CUA_MACOS_HELPER="$EXECUTABLE" python3 "$NATIVE_DIR/tests/bridge_smoke.py" "$RUST_HELPER"
else
    echo "==> [5/5] Rust helper bridge smoke (skipped)"
fi

echo
echo "PASS: macOS CUA helper built, signed, verified and bridged through goble-cua-helper"
echo "      Helper app: $APP_BUNDLE"
echo "      Enable [cua] enabled = true and grant Accessibility + Screen Recording to this app in"
echo "      System Settings > Privacy & Security for full AX/input/screenshot behavior."
