# AYO

A free, private, local-first AI assistant for your Linux desktop. No subscriptions, credits, payments or telemetry.

AYO is a native desktop app: a Tauri 2 shell, a Rust core that does the work, and a React/TypeScript interface. The model runs on NVIDIA's cloud through your own API key (Nemotron, `nvidia/nemotron-3.5-super-vl-120b-a12b`). Your notes, memory and files stay in a local SQLite database under `~/.local/share/ayo`.

> **Status: phase 1 of 8.** The Rust core is built and tested (258 automated tests). The desktop shell and the live model calls are written but not yet verified on a real machine, and several headline features (voice, screen capture, floating assistant) are not built. [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) has the honest per-feature table; [TEST_REPORT.md](TEST_REPORT.md) records what was and was not tested.

## What works today

- **Chat with an agent that can act.** Streaming replies with cancel, retries, timeouts, tool calls and image input. The agent gets typed file tools (read, search, create, edit, organise) behind path allow-lists, a confirmation gate, Trash instead of delete, and an audit log. Prompt-injection cases are tested.
- **Memory that stays on your machine.** SQLite with full-text search, dedupe, expiry, archive, import and export, and an incognito mode. Plus **Lore Web**: entities, facts, relations and sources you can edit or delete.
- **A workspace.** Notes, tasks, reminders with natural-language times, outputs, search.
- **File work.** PDF compress, merge, split, rotate, text and OCR; image resize, compress, convert, to PDF; DOCX, ODT, TXT, Markdown; ZIP and TAR; duplicate finding and organising. Originals are never overwritten.
- **Translation** Arabic to English and back, with domain handling, code and URL protection, and history.
- **Your Usual.** Repeatable workflows built from the agent's own validated tools, with confirmations, logs and failure recovery.
- **Research** through your own SearXNG instance, with cited sources and an SSRF-safe fetcher.
- **Gmail, read only.** OAuth with PKCE, tokens in the keyring, and no code that can send, delete or archive mail.
- **Privacy controls.** API key in the system keyring, redaction in every error, proactive suggestions with quiet hours you can pause.

## Not built yet

Voice (wake word, speech in and out), screen capture, Silent Ask, Hover-to-Ask, the floating assistant, global shortcuts, AT-SPI, and packaging builds. The Tauri shell compiles for the first time on your machine, not here. Every row is marked in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

## Requirements

Ubuntu 24.04 or 26.04, GNOME, 64-bit, about 4 GB of RAM. Rust >= 1.77 and Node >= 20 to build. No GPU needed: inference runs on NVIDIA's API.

## Quick start

```bash
git clone https://github.com/Mohamed2007Sarhan/ayo.git
cd ayo
bash scripts/setup-ubuntu.sh        # system libraries; asks before sudo
npm ci
bash scripts/check.sh               # 281 automated tests, no display or network needed
export NVIDIA_API_KEY=YOUR_KEY   # or save it in Settings -> AI
npm run tauri dev                # run the desktop app
```

Build installable packages with `npm run tauri build`; the `.deb` and `.AppImage` land in `src-tauri/target/release/bundle/`. Then `bash install.sh`, or `bash install.sh --appimage FILE`, `--deb FILE`, `--autostart`. `bash uninstall.sh` keeps your data, `--purge` removes it too.

### The API key

Create one at <https://build.nvidia.com>. Then either save it in **Settings -> AI** (stored in the system keyring, never in a file), or `export NVIDIA_API_KEY=...` before launching. Only the Rust backend reads it: it is never sent to the UI, written to logs or the database, and it is redacted from every error. `.env.example` holds a placeholder only.

Check the key and the live endpoint before trusting anything else:

```bash
cargo run -p ayo-core --example nvidia_smoke    # auth, streaming, images, tool calls
```

## Test it yourself

`bash scripts/check.sh` runs the four checks that need no display and no network: `cargo test -p ayo-core --locked`, `tsc --noEmit`, `vitest run`, and a production `vite build`. That is 281 tests: 258 in the Rust core, 23 in the UI.

What it does not cover: anything that needs a display, audio, GTK and WebKit, a real NVIDIA key or a real Google account. [TEST_REPORT.md](TEST_REPORT.md) lists those separately instead of folding them into the total.

## How it is laid out

```
crates/ayo-core/   Rust core: ai/ agent/ database/ fileops/ security/ plus translate, websearch, workflow, proactive, context, automation, gmail
src-tauri/         Tauri 2 shell: commands, tray, keyring, background loops (its own crate, its own lockfile)
src/               React + TypeScript UI, i18n for English and Arabic with RTL
scripts/           setup-ubuntu.sh, check.sh, pin_msrv.py
docs/              architecture, security, integrations, limitations, verification
```

Development notes: `Cargo.lock` was resolved on Rust 1.75 and pins a few crates for it (`scripts/pin_msrv.py`), which stays valid on newer Rust. The Tauri dev server uses `127.0.0.1:1420`.

## Docs

[Architecture](docs/ARCHITECTURE.md) | [Security](docs/SECURITY.md) | [Integrations](docs/INTEGRATIONS.md) | [Install](INSTALL.md) | [Verify on Ubuntu](docs/VERIFY_ON_UBUNTU.md) | [Known limitations](docs/KNOWN_LIMITATIONS.md) | [Implementation status](IMPLEMENTATION_STATUS.md) | [Test report](TEST_REPORT.md)

## License

MIT. See [LICENSE](LICENSE).
