// Mirrors the Rust types in crates/ayo-core. Keep in sync with src-tauri/src/commands.rs.
export interface Settings {
  model: string; temperature: number; top_p: number; max_tokens: number;
  enable_thinking: boolean; stream: boolean;
  personality: "chill_smart" | "excited_inventor" | "lazy_sleepy" | "custom";
  custom_prompt: string; use_memory: boolean; history_budget_chars: number;
  confirm_all_writes: boolean; extra_allowed_folders: string[]; accent: string; font_size: number;
  language: "system" | "en" | "ar"; search_server_url: string;
}
export interface DesktopInfo { session_type: string; desktop_env: string; wayland: boolean; notes: string[] }
export interface Status { has_api_key: boolean; model: string; incognito: boolean; desktop: DesktopInfo }
export interface Health { latency_ms: number; model_listed: boolean | null }
export interface Usage { prompt_tokens: number; completion_tokens: number; total_tokens: number }

export type ChatEvent =
  | { type: "text"; text: string }
  | { type: "reasoning"; text: string }
  | ({ type: "usage" } & Usage)
  | { type: "done"; finish_reason: string | null };
export interface ChatEnvelope { request_id: string; event: ChatEvent }
export interface ChatInput { conversation_id: string | null; text: string; transient_history: { role: string; content: string }[] }
export interface ChatResult { conversation_id: string | null; text: string; usage: Usage | null }

export interface ConversationSummary { id: string; title: string; created_at: number; updated_at: number; message_count: number }
export interface StoredMessage { id: number; role: string; content: string; reasoning: string | null; created_at: number }

export type Category = "core" | "recent" | "active" | "archive";
export interface Memory {
  id: string; category: Category; content: string; tags: string[]; created_at: number; updated_at: number;
  last_accessed_at: number | null; access_count: number; expires_at: number | null; sensitive: boolean; source: string | null;
}
export interface ConfirmationRequest { id: string; tool: string; summary: string; paths: string[] }
export type AgentEvent =
  | { type: "plan"; text: string }
  | { type: "message"; text: string }
  | { type: "tool_started"; call_id: string; tool: string; summary: string }
  | { type: "confirmation_requested"; request: ConfirmationRequest }
  | { type: "tool_finished"; call_id: string; tool: string; ok: boolean; preview: string }
  | { type: "finished"; text: string }
  | { type: "failed"; error: string }
  | { type: "cancelled" };
export interface AgentEnvelope { run_id: string; event: AgentEvent }
export interface AgentOutcome { final_text: string; tool_calls_made: number; steps: number }

export interface TranslateOutput { result: string; src: "ar" | "en"; dst: "ar" | "en"; detected: boolean; warnings: string[] }
export interface HistoryItem { id: number; src_lang: string; dst_lang: string; source: string; result: string; domain: string; created_at: number }
export interface Note { id: string; title: string; body: string; folder: string; pinned: boolean; project: string | null; created_at: number; updated_at: number }
export interface Task { id: string; title: string; notes: string; priority: number; due_at: number | null; done_at: number | null; project: string | null }
export interface Reminder { id: string; title: string; body: string; due_at: number; recur: string; enabled: boolean }
export interface LoreNode { id: string; name: string; kind: string; fact_count: number }
export interface LoreRelation { id: string; src: string; dst: string; relation: string; source: string | null }
export interface LoreFact { id: string; entity_id: string; text: string; source: string | null; memory_id: string | null }
export interface LoreEntity { id: string; name: string; kind: string; description: string }
export interface LoreDetail { entity: LoreEntity; facts: LoreFact[]; relations: LoreRelation[] }
export interface WorkflowStep { tool: string; args: Record<string, unknown>; description: string; continue_on_error: boolean }
export interface Schedule { kind: "daily" | "weekly" | "interval"; time_min: number | null; weekday: number | null; every_minutes: number | null }
export interface Workflow { id: string; name: string; description: string; steps: WorkflowStep[]; confirm_each: boolean; schedule: Schedule | null; enabled: boolean; learned: boolean }
export interface RunRecord { id: number; started_at: number; finished_at: number | null; status: string; log: string }
export interface StepLog { index: number; tool: string; summary: string; status: string; detail: string }
export interface ToolStatus { name: string; installed: boolean; apt_package: string; used_for: string }
export type ActivityId = "pdf_study" | "writing" | "programming" | "security_research" | "browsing" | "general";
export interface ContextSettings { enabled: boolean; paused: boolean; excluded_apps: string[]; use_window_titles: boolean; use_accessibility: boolean; rules: Record<ActivityId, "auto_open" | "suggest" | "never">; min_confidence: number; suggestion_cooldown_secs: number }
export interface ContextState { enabled: boolean; paused: boolean; current: ActivityId | null; manual: ActivityId | null; live_detection: boolean; note: string; history: { at: number; activity: ActivityId; confidence: number }[] }
export interface ProactiveSettings { enabled: boolean; quiet_start_min: number | null; quiet_end_min: number | null; tz_offset_secs: number; notify_tasks: boolean; notify_problems: boolean }
export interface Suggestion { id: string; kind: string; title: string; reason: string; actions: string[] }
export interface Research { answer: string; sources: { n: number; url: string; title: string }[]; failed: [string, string][]; invalid_citations: number[] }
export interface Email { id: string; from: string; subject: string; date: string; snippet: string; body: string }
