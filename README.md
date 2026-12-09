# AYO for Linux

A free, private, local-first AI desktop assistant for Linux. **Tauri 2 + Rust + React/TypeScript**, inference through
**NVIDIA Nemotron** (`nvidia/nemotron-3.5-super-vl-120b-a12b`). No subscriptions, credits, payments or telemetry.

> **Status: Phase 1 of 8.** Read the status table below before relying on anything.

## Quick start (Ubuntu 24.04 / 26.04, GNOME)

```bash
./scripts/setup-ubuntu.sh          # system libs (asks before sudo); needs Rust >= 1.77 and Node >= 20
npm ci
./scripts/check.sh                 # automated tests (no display or network needed)
export NVIDIA_API_KEY=YOUR_NEW_NVIDIA_API_KEY   # or save it in Settings -> AI
cargo run -p ayo-core --example nvidia_smoke    # LIVE API check: auth, streaming, images, tool calls
npm run tauri dev                  # run the desktop app
npm run tauri build                # .deb and .AppImage under src-tauri/target/release/bundle/
```

### Configuring the NVIDIA key
Create a key at <https://build.nvidia.com>. Then either
1. **Settings -> AI -> Save key**: stored in the system keyring (GNOME Keyring / Secret Service), never in a file; or
2. `export NVIDIA_API_KEY=...` before launching (used when no keyring entry exists, or no Secret Service runs).

The key is read only by the Rust backend. It is never sent to the UI, written to logs or the database, and is redacted
from every error. `.env.example` contains a placeholder only.

## Status
See **[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md)** (feature-by-feature, honest) and **[TEST_REPORT.md](TEST_REPORT.md)** (281 automated tests; what was and was not tested).

In short: the Rust core (AI client, memory, Lore Web, workspace, agent, workflows, file toolkit, translation, context engine, proactive engine,
input-automation policy, web research, Gmail) is implemented and tested. The Tauri shell and live NVIDIA behaviour are **written but unverified**.
**Not implemented:** voice (wake word/STT/TTS), screen capture, Silent Ask, Hover-to-Ask, floating assistant, global shortcuts, AT-SPI, packaging builds.

## Docs
[Architecture](docs/ARCHITECTURE.md) | [Security](docs/SECURITY.md) | [Verify on Ubuntu](docs/VERIFY_ON_UBUNTU.md) |
[Install](INSTALL.md) | [Integrations](docs/INTEGRATIONS.md) | [Known limitations and troubleshooting](docs/KNOWN_LIMITATIONS.md)

## Development notes
* `Cargo.lock` was resolved on Rust 1.75 and pins a few crates for that (`scripts/pin_msrv.py`); valid on newer Rust.
* `src-tauri` is its own crate (not a workspace member); it gets a lockfile on your first build.
* The Tauri dev server uses `127.0.0.1:1420`.
