#!/usr/bin/env bash
# Assemble a distributable folder for the Rust port and zip it — the
# `cargo build` counterpart of the PyInstaller spec's dist/ layout.
#
# Usage:
#   scripts/package.sh [target-triple]     default: the host triple
#
# The bundle layout mirrors what the frozen Python build shipped: the binary,
# the bundled Starfield font faces (width_fit/font_checker read them from
# data/fonts beside the executable), and the licence/readme pair.
set -euo pipefail

cd "$(dirname "$0")/.."

TARGET="${1:-}"
if [ -z "$TARGET" ]; then
    TARGET="$(rustc -vV | sed -n 's/^host: //p')"
fi

VERSION="${RELEASE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
NAME="bethesda-strings-editor-${TARGET}-${VERSION}"
STAGE="target/package/${NAME}"
# cargo build --release (no --target) puts the binary at target/release
BIN="target/${TARGET}/release/bs-gui"
[ -x "$BIN" ] || BIN="target/release/bs-gui"

if [ ! -x "$BIN" ]; then
    echo "binary missing: $BIN — run 'cargo build --release' first" >&2
    exit 1
fi

rm -rf "$STAGE"
mkdir -p "$STAGE/data/fonts"

install -m 755 "$BIN" "$STAGE/bs-gui"
cp ../data/fonts/*.ttf "$STAGE/data/fonts/"
cp ../README.md ../LICENSE "$STAGE/"

(
    cd target/package
    # python first: the windows runners' `zip` on PATH is a broken shim that
    # rejects -qr ("Command Line Error: Unknown switch"), and CI runners all
    # ship python
    if command -v python >/dev/null 2>&1; then
        python -m zipfile -c "${NAME}.zip" "${NAME}"
    elif command -v zip >/dev/null 2>&1; then
        zip -qr "${NAME}.zip" "${NAME}"
    else
        7z a -tzip -qr "${NAME}.zip" "${NAME}" >/dev/null
    fi
)

echo "packed: target/package/${NAME}.zip"
ls -lh "target/package/${NAME}.zip"
