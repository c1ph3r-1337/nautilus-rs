#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_PATH="$ROOT_DIR/target/release/nautilus-rs"

if [[ ! -x "$BIN_PATH" ]]; then
  echo "Building release binary..."
  (cd "$ROOT_DIR" && cargo build --release --bin nautilus-rs)
fi

mkdir -p "$HOME/.local/share/applications" "$HOME/.local/share/dbus-1/services"

sed "s|/usr/local/bin/nautilus-rs|$BIN_PATH|g" \
  "$ROOT_DIR/packaging/org.gnome.NautilusRs.desktop" \
  > "$HOME/.local/share/applications/org.gnome.NautilusRs.desktop"

sed "s|/usr/local/bin/nautilus-rs|$BIN_PATH|g" \
  "$ROOT_DIR/packaging/org.gnome.NautilusRs.service" \
  > "$HOME/.local/share/dbus-1/services/org.gnome.NautilusRs.service"

sed "s|/usr/local/bin/nautilus-rs|$BIN_PATH|g" \
  "$ROOT_DIR/packaging/org.freedesktop.impl.portal.desktop.nautilusrs.service" \
  > "$HOME/.local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nautilusrs.service"

xdg-mime default org.gnome.NautilusRs.desktop inode/directory
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo "Installed org.gnome.NautilusRs.desktop and registered default inode/directory handler."
