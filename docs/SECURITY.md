# Security model (Phase 1)

| Threat | Mitigation (enforced in code) | Test |
|---|---|---|
| API key leaks | Never in frontend, logs, errors, `Debug`, DB or settings; stored in Secret Service or read from env; `redact_secrets/redact_exact` on every error path | `api_key_never_leaks_*`, `redact::tests`, `api_key_management_and_status` |
| Model runs arbitrary commands | No shell tool. Typed tools only; `run_command` is an allowlist of read-only utilities with per-flag allowlists, no shell, cleared env, no stdin, timeout, output cap | `run_command_refuses_everything_not_explicitly_allowed`, `shell_metacharacters_in_filenames_are_harmless` |
| Path traversal / symlink escape | Absolute paths only, `..` rejected, canonicalise then component-wise allow-list, deny-list for `~/.ssh` etc., no write through symlinks, re-validation just before use | `path_policy::tests`, `path_swapped_for_symlink_after_approval_is_caught` |
| Destructive actions | Delete = move to Trash and always needs approval; overwrite needs approval; approvals are single-use, expire (deny), tied to a request id and only resolvable from the UI | `delete_always_needs_confirmation_*`, `channel_gate_*`, `declined_delete_*` |
| Prompt injection | Tool/file output is wrapped as data, closing-tag breakout neutralised; policy is enforced in code so a compromised model still cannot leave the allowed folders even if the user approves everything | `prompt_injection_cannot_escape_policy_*` |
| Privilege escalation | `sudo`/`pkexec`/shells are not allowlisted; there is no elevated mode in Phase 1 | `run_command_refuses_*` |
| Sensitive memories | Detected heuristically; require confirmation; never auto-injected into prompts | `sensitive_memories_*`, `prompt_context_includes_core_*` |
| Incognito | No conversation/memory writes, no usage counters; resets on restart; existing data untouched | `incognito_*` |
| Audit | Append-only JSONL, redacted, mode 0600, kept even in incognito (it is a security record) | `audit_entries_are_redacted_*` |
| FTS/SQL injection | Parameterised SQL; FTS queries are tokenised and quoted | `search_is_safe_against_fts_syntax_injection` |
| WebView | Strict CSP, no Tauri plugins (no shell/fs/http) enabled, UI renders text through React (no raw HTML) | manual review |

## Known gaps
* TOCTOU between validation and use is narrowed (re-validation, `create_new`, atomic rename) but not eliminated without
  `openat2(RESOLVE_BENEATH)`; planned.
* No OS-level sandbox for child processes yet (no seccomp/namespaces); mitigated by the read-only allowlist.
* Sensitive-data detection is heuristic.
* Memory database is not encrypted at rest (relies on file permissions 0700). Only credentials are in the keyring.
* Elevated-command confirmation flow is intentionally absent (not implemented ≠ unsafe).
