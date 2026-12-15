#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="0.1.0"
TARGET="x86_64-unknown-linux-gnu"
PKG_NAME="xrcs-v${VERSION}-${TARGET}"
EPOCH="${SOURCE_DATE_EPOCH:-1735689600}"

cd "$ROOT"
cargo build --release --locked -p xrcs-cli

if nm -D target/release/xrcs | grep -qE '\b(libR|R_NilValue|Rf_eval)\b'; then
  echo "ERROR: ADR-003 violation: libR symbol found in target/release/xrcs" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/$PKG_NAME/bin" "$STAGE/$PKG_NAME/share/applications" "$ROOT/dist"

install -m 0755 target/release/xrcs "$STAGE/$PKG_NAME/bin/xrcs"
cp LICENSE NOTICE.md README.md "$STAGE/$PKG_NAME/"
cat > "$STAGE/$PKG_NAME/share/applications/xrcs.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=xr-code-studio
Comment=Co-scientist Workbench for Extended R (xr)
Exec=xrcs desktop
Terminal=false
Categories=Development;Science;
EOF

TAR_OUT="$ROOT/dist/${PKG_NAME}.tar.gz"
tar --sort=name \
    --mtime="@${EPOCH}" \
    --owner=0 --group=0 --numeric-owner \
    -C "$STAGE" -cf - "$PKG_NAME" | gzip -n > "$TAR_OUT"

(
  cd "$ROOT/dist"
  sha256sum "${PKG_NAME}.tar.gz" > SHA256SUMS.txt
)
echo "Packaged: $TAR_OUT"
cat "$ROOT/dist/SHA256SUMS.txt"
