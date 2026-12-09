# Architecture (Phase 1)

```
┌───────────────────────── Tauri 2 window (WebKitGTK) ─────────────────────────┐
│ React + TS + Tailwind   pages: Chat · Agent · Memory · Settings              │
│ stores/ (pure reducers, unit-tested)   lib/tauri.ts (typed bridge, no mocks) │
└──────────────▲───────────────────────────────────────────────────────────────┘
               │ invoke() / events: "chat-event", "agent-event"
┌──────────────┴──────── src-tauri (thin shell, NOT built in CI sandbox) ──────┐
│ commands.rs  forwarders + cancellation registries + redacted error strings   │
│ keyring_store.rs  Secret Service SecretStore     lib.rs  tray, lifecycle     │
└──────────────▲───────────────────────────────────────────────────────────────┘
               │ plain Rust calls
┌──────────────┴──────────── crates/ayo-core (GUI-free, fully tested) ─────────┐
│ app.rs        AppService: settings, key mgmt, chat orchestration, build_agent│
│ ai/           provider trait · OpenAI-compatible + NVIDIA preset · SSE       │
│               parser · retry/backoff · image prep · cancellation             │
│ database/     SQLite + FTS5 · migrations · memory · conversations ·          │
│               Persistence policy (incognito, sensitive-memory confirmation)  │
│ agent/        path policy · typed tools · command allowlist · confirmation   │
│               gate · audit log · runner (plan→act→observe)                   │
│ security/     secret stores · redaction        system.rs  desktop detection  │
└──────────────────────────────────────────────────────────────────────────────┘
```

**Why a separate core crate?** The spec's tree puts `ai/ memory/ agent/ security/ database/` under `src-tauri/src`.
They live in `crates/ayo-core` with the same module names so they build and test without GTK/WebKit (and on CI
without a display). `src-tauri` depends on it by path. Responsibilities are unchanged.

**Why no shadcn/ui?** The shadcn CLI pulls components from a remote registry; Phase 1 uses a handful of small
Tailwind components instead (`.card`, `.btn-*`, `.input`). They can be swapped for shadcn later without touching logic.

## Key flows
* **Chat**: UI → `chat_send` → `AppService::chat` → history trimmed to budget + memory context →
  `OpenAiCompatProvider::stream_chat` (SSE) → `chat-event`s → persisted unless incognito.
* **Agent**: UI → `agent_run` → `build_agent` → `AgentRunner`. Each model tool call: `prepare` (validate, resolve
  paths, assign risk) → `ChannelGate` asks the UI if risk = confirm → `execute` (re-validates) → result returned to the
  model wrapped as untrusted data → audit line written.
* **Cancellation**: a `CancellationToken` per request/run reaches the HTTP stream, pending confirmations and
  child processes.

## Tauri command contract
`app_status get_settings save_settings save_api_key clear_api_key test_connection chat_send chat_cancel
list_conversations get_conversation delete_conversation memory_list memory_search memory_save memory_update
memory_delete set_incognito wipe_data export_memories import_memories agent_run agent_cancel agent_confirm`
(UI and backend names are cross-checked by a script during development; see TEST_RESULTS.md).

## Data locations
`~/.local/share/ayo/ayo.db` (SQLite, WAL) · `~/.local/share/ayo/audit.jsonl` (0600) · `~/.local/share/Trash`
(FreeDesktop trash for agent deletions) · API key in the Secret Service keyring (or `NVIDIA_API_KEY`).
