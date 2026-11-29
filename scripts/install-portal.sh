#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd -- "$SCRIPT_DIR/.." && pwd)"

echo "Installing nautilusrs.portal into /usr/share/xdg-desktop-portal/portals/ ..."
sudo install -Dm644 "$ROOT_DIR/packaging/nautilusrs.portal" /usr/share/xdg-desktop-portal/portals/nautilusrs.portal

echo "Updating ~/.config/xdg-desktop-portal/hyprland-portals.conf ..."
mkdir -p "$HOME/.config/xdg-desktop-portal"
cat > "$HOME/.config/xdg-desktop-portal/hyprland-portals.conf" <<'EOF'
[preferred]
default=hyprland;gtk;
org.freedesktop.impl.portal.FileChooser=nautilusrs;nautilus;gtk;
EOF

echo "Restarting xdg-desktop-portal user service ..."
systemctl --user restart xdg-desktop-portal || true
echo "Done. nautilus-rs is now the active FileChooser portal backend."
