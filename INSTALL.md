# Installation

## Requirements
Ubuntu 26.04 GNOME (Wayland or X11); Ubuntu 24.04 also targeted. 64-bit, ~4 GB RAM. No GPU needed (inference runs on NVIDIA's cloud API).

## 1. Build from source
```bash
bash scripts/setup-ubuntu.sh        # libwebkit2gtk-4.1-dev, GTK3, appindicator, ... (asks before sudo); needs Rust >= 1.77, Node >= 20
npm ci
bash scripts/check.sh               # 281 automated tests, no display needed
npm run tauri build              # .deb + .AppImage in src-tauri/target/release/bundle/   (UNVERIFIED: first real build is on your machine)
```
## 2. Install
```bash
bash install.sh                     # picks a built package; --appimage FILE | --deb FILE | --autostart
bash uninstall.sh                   # keeps your data;  bash uninstall.sh --purge  deletes it too
```
AppImage needs FUSE: `sudo apt install libfuse2t64` (24.04+). Data lives in `~/.local/share/ayo` (mode 700).

## 3. NVIDIA API key
Create one at https://build.nvidia.com. Then **Settings → AI → Save key** (stored in GNOME Keyring), or `export NVIDIA_API_KEY=...` when launching
from a terminal. Verify first: `cargo run -p ayo-core --example nvidia_smoke`.

## 4. Optional tools (features degrade with a clear message if missing)
```bash
sudo apt install qpdf ghostscript poppler-utils tesseract-ocr tesseract-ocr-ara libreoffice-writer   # file toolkit, Arabic OCR, DOCX→PDF
sudo apt install ydotool x11-utils                                                                      # input automation (X11), window detection (xprop)
```
Settings → Files shows which tools are installed. Input automation additionally needs the `ydotoold` service and `/dev/uinput` access.

## 5. Linux permission notes
* **Wayland**: no focused-window API for ordinary apps → choose your activity manually; input automation is refused (focus cannot be verified).
  Screen capture (not implemented yet) will go through the XDG portal prompt.
* **Tray**: GNOME needs the AppIndicator extension (enabled on Ubuntu). If the tray cannot be created, closing the window quits the app.
* **Keyring**: needs a Secret Service provider (GNOME Keyring); otherwise use `NVIDIA_API_KEY`.
* **Microphone/screen**: not requested by this version (voice and capture are not implemented).

## 6. Optional integrations
See [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) (SearXNG web search, Gmail OAuth).
