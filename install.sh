#!/usr/bin/env bash
# Install AYO for the current user (no root needed for the AppImage path) or system-wide from the .deb.
#   ./install.sh                  use a built package from src-tauri/target/release/bundle or ./dist-packages
#   ./install.sh --appimage FILE  install this AppImage for the current user
#   ./install.sh --deb FILE       install this .deb with apt (asks for sudo)
#   ./install.sh --autostart      also start AYO at login (user autostart entry; you can remove it any time)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
mode=""; file=""; autostart=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --appimage) mode=appimage; file="${2:?path required}"; shift 2;;
    --deb) mode=deb; file="${2:?path required}"; shift 2;;
    --autostart) autostart=1; shift;;
    -h|--help) sed -n '2,8p' "$0"; exit 0;;
    *) echo "unknown option: $1" >&2; exit 2;;
  esac
done
if [[ -z "$mode" ]]; then
  for dir in "$HERE/dist-packages" "$HERE/src-tauri/target/release/bundle"; do
    f=$(find "$dir" -name '*.AppImage' 2>/dev/null | head -1 || true); [[ -n "$f" ]] && { mode=appimage; file="$f"; break; }
    f=$(find "$dir" -name '*.deb' 2>/dev/null | head -1 || true); [[ -n "$f" ]] && { mode=deb; file="$f"; break; }
  done
fi
[[ -n "$mode" && -f "$file" ]] || { echo "No package found. Build one first: npm ci && npm run tauri build" >&2; exit 1; }

echo "Checking dependencies..."
missing=()
if [[ "$mode" == appimage ]]; then
  command -v fusermount >/dev/null 2>&1 || command -v fusermount3 >/dev/null 2>&1 || missing+=("libfuse2t64 (or libfuse2) for AppImages")
fi
for opt in qpdf gs pdftotext tesseract soffice ydotool xprop; do command -v "$opt" >/dev/null 2>&1 || missing+=("$opt (optional)"); done
((${#missing[@]})) && printf 'Not found: %s\n' "${missing[@]}" && echo "Optional tools only enable the matching features; see INSTALL.md."

if [[ "$mode" == deb ]]; then
  echo "Installing $file with apt (sudo password is requested by sudo, never by AYO)."
  sudo apt install -y "$file"
  exec_cmd="ayo-linux"
else
  mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
  install -m 0755 "$file" "$BIN_DIR/ayo-linux.AppImage"
  [[ -f "$HERE/src-tauri/icons/icon.png" ]] && install -m 0644 "$HERE/src-tauri/icons/icon.png" "$ICON_DIR/ayo-linux.png"
  cat > "$APP_DIR/ayo-linux.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=AYO
Comment=Local-first AI desktop assistant
Exec=$BIN_DIR/ayo-linux.AppImage
Icon=ayo-linux
Terminal=false
Categories=Utility;
StartupWMClass=ayo-linux
DESK
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
  exec_cmd="$BIN_DIR/ayo-linux.AppImage"
fi
mkdir -p "${XDG_DATA_HOME:-$HOME/.local/share}/ayo" && chmod 700 "${XDG_DATA_HOME:-$HOME/.local/share}/ayo"
if [[ $autostart -eq 1 ]]; then
  mkdir -p "$AUTOSTART_DIR"
  printf '[Desktop Entry]\nType=Application\nName=AYO\nExec=%s\nX-GNOME-Autostart-enabled=true\n' "$exec_cmd" > "$AUTOSTART_DIR/ayo-linux.desktop"
  echo "Autostart enabled ($AUTOSTART_DIR/ayo-linux.desktop)."
fi
echo "Installed. Set your key in Settings > AI, or export NVIDIA_API_KEY before launching from a terminal."
