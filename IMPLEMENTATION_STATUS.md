# Implementation status

Legend: **V** = implemented and verified by automated tests in the development sandbox (Ubuntu 24.04, no display, no audio, no
NVIDIA access). **W** = implemented/wired but **not verified**: needs your Ubuntu machine (Tauri shell, real desktop, real API).
**P** = partial. **N** = **not implemented**. Nothing marked V depends on a mock *in production*; mocks exist only in tests.

Verification split: the Rust core (`crates/ayo-core`) is fully testable and tested. The Tauri shell (`src-tauri`, 76 commands, tray,
keyring, background loops) has **never been compiled** here (no GTK/WebKit, Rust 1.75 < 1.77). The UI has been type-checked, unit-tested,
built, and rendered in headless Chromium with a stubbed IPC (visual check only).

## Core spec sections

| # | Feature | Status | Notes |
|---|---|---|---|
| 4 | NVIDIA provider, SSE streaming, cancel, retry/backoff, timeouts, error classes, rate limits, usage, tool calls, images, param fallback, provider abstraction | **V** vs mock HTTP server | **Live NVIDIA behaviour unverified** (`cargo run -p ayo-core --example nvidia_smoke`) |
| 4 | Context management (history trimming, memory injection) | **V** | |
| 5 | Voice: wake word, STT, TTS, push-to-talk, devices, barge-in | **N** | No audio code at all. Planned: faster-whisper, Piper, PipeWire |
| 6 | Screen capture (portal), monitor/region selection, screenshot → model, Hover-to-Ask | **N** | The model client already accepts images (**V**); no capture, no attach UI |
| 7 | Silent Ask (Alt+Shift+S, 4 modes, floating UI) | **N** | |
| 8 | Computer agent: fs tools, search, create/edit, organise, open apps, approved commands, multi-step, verification | **V** (core) / **W** (UI) | Typed tools, allow-lists, Trash delete, confirmation gate, audit log, prompt-injection tests. `open_app` **V** with a stub app. No browser/window/clipboard tools |
| 8 | Mouse & keyboard automation | **V** policy+session+emergency stop with a test double and a stub `ydotool`; **W** real injection | Needs `ydotool` + X11 (Wayland cannot verify focus) |
| 9 | Persistent memory (SQLite, FTS, dedupe, expiry, archive, import/export, incognito, sensitive confirmation) | **V** | No conversation summaries; no past-conversation search UI; no embeddings |
| 10 | Lore Web (entities, facts, relations, sources, search, edit/delete, memory links, graph from real data, AI extraction) | **V** core / **W** UI | Memory-link UI missing (backend **V**) |
| 11 | Proactive mode (quiet hours, cooldowns, explainable, local-only, task nudges, repeated-error offers) | **V** logic / **W** loops | Errors reach it only via a manual report command; no terminal/dialog observation |
| 12 | Personalities (4 styles, custom prompt, affects only tone) | **V** | Selector + custom prompt in Settings; no dedicated editor |
| 13 | Gaming Mode | **P** | Flag suppresses proactive suggestions (**V** logic). No HUD, no shortcut, no push-to-talk |
| 14 | Your Usual (workflows via the agent's validated tools, schedule, logs, confirmations, failure recovery, duplicate) | **V** core / **W** UI+scheduler | **Scheduler loop that runs due workflows is not wired**; manual runs are |
| 15 | Workspace: notes, tasks, reminders (natural-language time), outputs, search | **V** core / **W** UI | Reminder firing + desktop notification in shell **W**. Outputs list has no UI for adding files yet |
| 16 | Gmail read-only OAuth (PKCE, loopback, revoke, keyring tokens) | **V** vs mock Google endpoints / **W** real | Needs your Google Cloud client (docs/INTEGRATIONS.md). No sending, by design |
| 17 | File intelligence: read/parse docx/odt/txt/md/pdf(text), OCR, summaries | **P** | Parsing/OCR/extraction **V**; "ask questions about selected files" not wired into chat |
| 18 | Web search (SearXNG), SSRF-safe fetch, cited research | **V** vs mock servers / **W** real | Requires a SearXNG URL in Integrations |
| 19 | UI screens | **P** | Done: main chat, history, agent activity, memory, Lore Web, workspace, Your Usual, Files, Translate, Context, Integrations, Settings. **Missing:** floating assistant, Silent Ask, Gaming HUD |
| 20 | Settings persist | **V** (settings store) | Missing controls: voice, shortcuts, screen capture, startup toggle (script flag only) |
| 21 | Privacy/security | **V** | See docs/SECURITY.md |
| 22 | Linux integration: tray, notifications, autostart, `.deb`/AppImage, install/uninstall | **P** | `install.sh`/`uninstall.sh` **V** logic (sandboxed HOME). Tray, notifications, packaging config **W**. Global shortcuts **N** |

## Section 29: Context-Aware Adaptive Desktop Intelligence

| Item | Status | Notes |
|---|---|---|
| A. Activity recognition (PDF study, writing, programming, security research, browsing), manual override | **V** logic | Combines app identity + titles + approved accessibility hints; titles alone capped at low confidence. Live window detection **X11 only** (`xprop` parse **V**, loop **W**); **Wayland: manual selection only**. No AT-SPI |
| B. Contextual tool activation rules (auto/suggest/never), no interruption of fullscreen | **V** | Offers surface as toasts; the tools themselves are mostly **N** (see below) |
| B. The tools offered: translation panel **V/W**; explain-selection, summarise page, study notes, flashcards, grammar panel in editors, code explain/debug, research terminal, source analysis | **N** (except Translate page, text actions) | The names exist as identifiers only |
| C. Floating assistant (always-on-top, dockable, draggable, opacity, multi-monitor) | **N** | |
| D. Tray + indicator + quick actions | **W** | Tray with Show / Emergency stop / Quit; GNOME needs AppIndicator |
| E. Mouse/keyboard interaction, emergency stop | **V** core / **W** real | Emergency stop: tray item + button; **global shortcut N**. No AT-SPI element identification |
| F. Workflow learning (mine repeated sequences, sensitive content dropped, draft→approve→save→replay) | **V** core | **Not wired**: nothing feeds it observed sessions and there is no UI. Learned drafts start disabled and confirm every step |
| G. Smart screenshot (Alt+Shift+A) | **N** | |
| H. Hover-to-explain / pointer context | **N** | |
| I. Problem detection and help offers | **V** logic / **P** wiring | Offer text/actions/cooldown/mute **V**; no automatic error sources |
| J. Translation (ar↔en, detection, domains, history, code/URL protection, explain/rewrite/summarise/grammar, pluggable translator) | **V** vs mock model / **W** UI | **Not done:** PDF/browser/clipboard auto-translation (only manual paste), OCR-translate in one step, speak translated text (no TTS), offline model |
| K. Arabic/English UI, RTL, mixed text, switch without restart | **P** | **V** dictionary parity tests + RTL/bidi helpers + visual check. Fully translated: navigation, chat, all new pages. **Agent, Memory and Settings pages are still mostly English.** No Arabic notifications/onboarding. AI replies follow the user's language only via prompts, not a setting |
| L. File toolkit: PDF compress/merge/split/rotate/text/images/OCR; images resize/compress/convert/metadata/→PDF; DOCX/ODT/TXT/MD; ZIP/TAR; rename/organise/duplicates/analysis | **V** with real qpdf, Ghostscript, poppler, tesseract, LibreOffice | Originals preserved, no overwrite, cancel + progress, install hints. **Not done:** audio→text, "rename by content" (needs the model; explicit-rename path **V**), Markdown→PDF without LibreOffice |
| M. Adaptive UI | **P** | Toasts and manual activity; no layout changes (deliberately predictable) |
| N. Privacy controls | **P** | Global toggle, pause, exclusions, titles toggle, incognito (**V**). Per-feature screen/mic permissions **N** (features absent) |
| O. Acceptance tests 1-18 | see TEST_REPORT.md | |

## Where each module lives
`crates/ayo-core/src/`: `ai/ app.rs agent/ automation.rs context.rs database/ fileops/ gmail.rs proactive.rs security/ system.rs timeutil.rs translate.rs websearch.rs workflow.rs`;
`src-tauri/src/`: `commands.rs commands_ext.rs loops.rs lib.rs keyring_store.rs`; `src/`: React UI.
