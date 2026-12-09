#!/usr/bin/env bash
# Install build prerequisites for AYO on Ubuntu 24.04 / 26.04 (and Debian-based distros).
# Only uses apt for system libraries and rustup for the Rust toolchain; asks before using sudo.
set -euo pipefail

PKGS=(build-essential curl wget file pkg-config libssl-dev libxdo-dev
      libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev)

echo "This will install: ${PKGS[*]}"
read -r -p "Run 'sudo apt-get install' for these packages? [y/N] " ans
[[ "$ans" =~ ^[Yy]$ ]] || { echo "Skipped system packages."; }
if [[ "$ans" =~ ^[Yy]$ ]]; then sudo apt-get update && sudo apt-get install -y "${PKGS[@]}"; fi

if ! command -v cargo >/dev/null || [[ "$(rustc --version | awk '{print $2}')" < "1.77" ]]; then
  echo "Rust >= 1.77 is required (Tauri 2). Install with rustup:"
  echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
fi
command -v node >/dev/null || echo "Node.js >= 20 is required (https://nodejs.org or your distro's nodejs package)."
echo "Next: npm ci && ./scripts/check.sh && npm run tauri dev"
