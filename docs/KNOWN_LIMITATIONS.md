# Known limitations and troubleshooting

## Limitations (Phase 1)
* **Tauri shell unverified** and **live NVIDIA behaviour unverified** (see VERIFY_ON_UBUNTU.md).
* Thinking is read from `reasoning_content` / `reasoning`. If Nemotron embeds `<think>...</think>` in `content`, it
  will show in the answer until the parser is adapted (needs a real response to confirm).
* The agent has filesystem tools and a read-only command allowlist only. No app launching, browser, window management,
  clipboard, screenshots or compression yet. No elevated commands, by design.
* Trash uses the home filesystem; moving across filesystems fails safely (nothing deleted). `.trashinfo` times are UTC.
* Agent tool calls run sequentially even if the model requests parallel calls (each needs its own validation/approval).
* Memory search is keyword (FTS5/BM25) only; no semantic embeddings yet.
* Sensitive-data detection is heuristic. The database is not encrypted at rest (directory is mode 0700).
* No attachments, voice, screen features or global shortcuts in the UI yet.
* Wayland: global shortcuts and screen capture will need portals (later phases); Settings -> System reports this.
* `Cargo.lock` is pinned for Rust 1.75 compatibility (harmless on newer Rust).

## Troubleshooting
| Symptom | Fix |
|---|---|
| "No API key" | Settings -> AI. Desktop launchers do not see shell exports, so use the keyring rather than `export` for launcher use |
| "could not save to the system keyring" | Start a Secret Service provider (`gnome-keyring-daemon --start`) or use the env var |
| 401/403 | Key invalid or expired; create a new one |
| 429 | NVIDIA rate limit; the client retries with backoff, then reports it |
| Empty reply with Thinking on | Raise Max output tokens or turn Thinking off |
| "model not listed by the server" | Model id differs on your account; edit Settings -> Model |
| `tauri dev` cannot find `webkit2gtk-4.1` | `sudo apt install libwebkit2gtk-4.1-dev` (Ubuntu 24.04+) |
| Window closes and the app vanishes | No tray host (GNOME without AppIndicator): enable the extension and report it |
| Blank window on Wayland with an NVIDIA GPU | Try `WEBKIT_DISABLE_COMPOSITING_MODE=1 npm run tauri dev` |
