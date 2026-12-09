# Test report

Environment: Ubuntu 24.04 container, Rust 1.75, Node 22, **no display, no audio device, no network access to NVIDIA/Google**.
Real tools present and exercised: qpdf, Ghostscript, poppler (pdftotext/pdfimages/pdfinfo/pdftoppm), tesseract (English), LibreOffice, ImageMagick.
Command: `./scripts/check.sh` (Rust `--locked`, `tsc`, vitest, `vite build`).

| Suite | Tests | What it covers |
|---|---|---|
| ayo-core unit | 78 | SSE parser, retry, redaction, secrets, image prep, path policy, tools, desktop detection, time parsing, context engine, proactive engine, translation helpers, X11 probe parsing |
| `tests/provider_mock.rs` | 21 | Streaming, split chunks, retries, param fallback, cancel, timeouts, errors, key-leak checks (scripted mock HTTP server) |
| `tests/database.rs` | 24 | Migrations (v1→v3), CRUD, FTS, expiry, graph, import/export, incognito policy |
| `tests/workspace.rs` | 12 | Notes/tasks/reminders (recurrence, missed occurrences), outputs, Lore Web, extraction, v2→v3 upgrade |
| `tests/agent.rs` | 28 | Fs tools, path policy, Trash, command allow-list, gate, runner, prompt injection, cancel |
| `tests/app_service.rs` | 17 | Settings, key management, chat, incognito, memory injection, e2e agent over SSE, Lore extraction |
| `tests/translation.rs` | 10 | Detection, request shape (low temp, no thinking), code/URL protection, history, incognito |
| `tests/fileops.rs` | 24 | Images, PDF (real qpdf/gs/poppler), OCR (real tesseract), archives (zip-slip, symlinks), DOCX/ODT, LibreOffice PDF, rename/organise/duplicates, policy confinement, dispatcher |
| `tests/workflow.rs` | 16 | CRUD, scheduling (timezones, weekdays), real execution, failure recovery, gate, policy, `open_app`, pattern mining |
| `tests/automation.rs` | 12 | App allow-list, confirmation, dangerous combos, secrets never typed, limits, **emergency stop**, rate limit, ydotool argv with a stub binary |
| `tests/web_gmail.rs` | 16 | HTML→text, SSRF guard, redirects, cited research, PKCE RFC vector, loopback state check, scope refusal, refresh, revoke |
| **Rust total** | **258** | all pass |
| Frontend vitest | 23 | chat/agent reducers, i18n parity + bidi helpers, Lore layout, workflow draft conversion |
| `tsc --noEmit` | - | clean |
| `vite build` | - | ok (≈235 kB JS) |
| **Grand total** | **281** | all pass |

Also done: UI rendered in headless Chromium in English and Arabic (stubbed IPC, visual check only); Tauri command names cross-checked between UI and
backend (76 commands); Tauri Rust parsed with `rustfmt` (**not compiled**); `install.sh`/`uninstall.sh` run against a throwaway `HOME`.

## Acceptance tests from section 29-O

| # | Requirement | Result |
|---|---|---|
| 1 | PDF opens → Study Mode | **Logic verified** (`pdf_reader_triggers_study_mode_with_high_confidence`). Live trigger needs X11 + your machine |
| 2 | Document editor → Writing Mode | **Logic verified** |
| 3 | IDE → Programming Mode | **Logic verified** |
| 4 | Context changes without restart | **Logic verified** (`context_changes_are_detected_live…`); loop unverified |
| 5 | Floating assistant stays compact | **Not implemented** |
| 6 | Translation panel works in Arabic and English | Backend **verified** against a mock model; UI rendered in both languages; **live model not tested** |
| 7 | RTL/LTR render correctly | **Partially verified** (dictionary parity, bidi helper tests, visual check). No automated visual-regression test |
| 8 | Screenshot shortcut supplies screenshot context | **Not implemented** |
| 9 | Explain UI elements via accessibility APIs | **Not implemented** |
| 10 | Input automation obeys permissions | **Verified** (test double + stub ydotool); real injection unverified |
| 11 | Emergency stop cancels automation | **Verified** in core (mid-action and mid-confirmation); tray/button wiring unverified; no global shortcut |
| 12 | Learned workflows saved/replayed with authorisation | Mining → draft → save → replay **verified in core**; **not wired** to a real observation source or UI |
| 13 | Repeated errors → non-intrusive help offer | **Logic verified**; no automatic error source |
| 14 | PDF and image compression produce real files | **Verified**: PDFs shrink with real Ghostscript; images with the built-in encoders; both write new files |
| 15 | Transformations preserve originals | **Verified** (hash checks) |
| 16 | Pause stops inspection immediately | **Verified** |
| 17 | Excluded apps never inspected | **Verified** |
| 18 | Incognito prevents persistent context and learning | **Verified** for context history, memories, conversations, translations, Lore extraction. (There is no learning feed to test) |

## Live-service tests
**None were run.** There was no network path to NVIDIA or Google. `nvidia_smoke` is provided for you; every "against the API" result above is
against a local scripted server and is labelled as such.

## Bugs the tests caught (all fixed)
Command-output pipe deadlock; secret-store failure hiding the env-var fallback; orphan conversation after a failed first request; blank workspace search
returning every task; orphan Lore entity from an invalid relation; organise lowercasing file extensions; HTML title leaking into extracted text and blank-line runs.
