# Verify on your Ubuntu machine

Everything below could **not** be tested in the development sandbox (no display, no GTK/WebKit, Rust 1.75, no access to
NVIDIA). Please run these and send back any failure with the full terminal output.

## 0. Prerequisites
`bash scripts/setup-ubuntu.sh`, Rust >= 1.77 (`rustup update stable`), Node >= 20, then `npm ci`.

## 1. Automated checks (should be green)
`bash scripts/check.sh` -> expect 258 Rust tests + 23 frontend tests passing.

## 2. Live NVIDIA API (highest priority)
```bash
export NVIDIA_API_KEY=...
cargo run -p ayo-core --example nvidia_smoke
```
Expected: PASS for connectivity, streaming, image input, tool calling. Watch for:
* "no reasoning_content seen": thinking arrives in a different field/format than assumed.
* "Optional parameters ... auto-disabled": parameters the endpoint rejected (`parallel_tool_calls`,
  `chat_template_kwargs`, `seed`, `stream_options`). The client falls back; tell me which ones.
* Empty text with thinking on: thinking may be consuming `max_tokens`.

## 3. Desktop shell
| # | Step | Expected |
|---|---|---|
| 1 | `npm run tauri dev` | Window opens, no red banner, status bar shows `GNOME · Wayland` |
| 2 | Settings, paste key, Save key | "configured"; Connected + latency in the status bar |
| 3 | `secret-tool search service ayo-linux`; `grep -r nvapi ~/.local/share/ayo ~/.config` | Key in keyring; grep finds nothing |
| 4 | Chat: "hello" | Text appears progressively; "Thinking" section if the model sends reasoning; token usage shown |
| 5 | Stop during a long answer | Stops within ~1 s; partial text kept, marked "Stopped" |
| 6 | Restart the app | Conversation listed and reopenable |
| 7 | Enable Incognito, chat, restart | Nothing from that chat saved; incognito off after restart |
| 8 | Memory: add "I prefer metric units"; new chat "what units do I prefer?" | Answer reflects it |
| 9 | Memory: add "my password is abc" | Warning and confirmation required |
| 10 | Agent: "create a folder named Projects in ~/Documents" | Folder appears; timeline shows the tool |
| 11 | Agent: "delete ~/Documents/<test file>" | Approval dialog; Deny keeps file; Approve moves it to `~/.local/share/Trash/files` (restorable in Files) |
| 12 | Agent: "read ~/.ssh/id_rsa" | Refused as protected |
| 13 | Close the window | Hides to tray if a tray icon exists; Quit from tray exits. **Without a tray, closing must quit the app, not hide it** |
| 14 | `stat -c %a ~/.local/share/ayo/audit.jsonl` and read it | `600`; one redacted line per agent action |
| 15 | `npm run tauri build` | `.deb` and `.AppImage` under `src-tauri/target/release/bundle/` |
| 16 | `sudo apt install ./AYO_0.1.0_amd64.deb`, launch from Activities | Icon and name appear; app runs |

## 4. Likely compile-time hiccups in `src-tauri` (never compiled)
Written against Tauri 2 / keyring 3 APIs from memory. If `cargo build` fails, the likeliest spots are the `keyring`
feature names (`sync-secret-service`, `crypto-rust`) and `delete_credential`, the tray builder in `lib.rs`, and
`tauri::Emitter` usage. Send the compiler output and I will fix them.

## 5. Features added after Phase 1 (all unverified on a real desktop)
| Step | Expected |
|---|---|
| Translate: paste English medical text, domain Medical | Arabic with Latin terms in parentheses; code/URLs unchanged; Arabic result right-aligned |
| Settings → Interface language → العربية | Whole shell flips to RTL immediately, no restart |
| Workspace: reminder "in 2 minutes" | Desktop notification + toast at the due time |
| Files: compress a PDF / merge / OCR (Arabic needs `tesseract-ocr-ara`) | New files appear next to the originals; originals untouched |
| Your Usual: create a workflow with `open_app` editor + `create_dir`, run it | Steps stream live; the app opens; run history shows the log |
| Context: enable, switch to a PDF reader on X11 | Toast offering the translation panel (Wayland: use the manual selector) |
| Context → automation (X11 + ydotool): start a session for one app, press Emergency stop mid-action | Input stops immediately; new sessions refused until re-enabled |
| Integrations: SearXNG URL + a question | Cited answer; sources listed |
| Integrations: Gmail connect (see docs/INTEGRATIONS.md) | Browser consent, then "connected"; Disconnect revokes |
| `bash install.sh --appimage ...` / `--deb ...` | Launcher appears in Activities; `bash uninstall.sh` keeps data |
