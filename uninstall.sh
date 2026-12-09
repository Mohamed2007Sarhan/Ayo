#!/usr/bin/env bash
# Remove AYO. Your data (~/.local/share/ayo, settings, memories) is kept unless you pass --purge.
#   ./uninstall.sh            remove the program, launcher and autostart entry
#   ./uninstall.sh --purge    ALSO delete conversations, memories, workspace, audit log and the stored API key
set -euo pipefail
purge=0; [[ "${1:-}" == "--purge" ]] && purge=1
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f "${XDG_BIN_HOME:-$HOME/.local/bin}/ayo-linux.AppImage" "$DATA/applications/ayo-linux.desktop" "$DATA/icons/hicolor/512x512/apps/ayo-linux.png" "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/ayo-linux.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
if dpkg -s ayo-linux >/dev/null 2>&1; then echo "Removing the .deb package (sudo)..."; sudo apt remove -y ayo-linux; fi
if [[ $purge -eq 1 ]]; then
  read -r -p "Permanently delete all AYO data in $DATA/ayo and its keyring entry? [y/N] " a
  if [[ "$a" =~ ^[Yy]$ ]]; then
    rm -rf "$DATA/ayo" "${XDG_CONFIG_HOME:-$HOME/.config}/ayo" "${XDG_CACHE_HOME:-$HOME/.cache}/ayo"
    command -v secret-tool >/dev/null 2>&1 && secret-tool clear service ayo-linux >/dev/null 2>&1 || true
    echo "Data deleted."
  fi
else
  echo "Your data in $DATA/ayo was kept. Use --purge to delete it."
fi
echo "AYO removed."
