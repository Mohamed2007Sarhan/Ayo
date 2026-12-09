import type { AgentEvent, ConfirmationRequest } from "../types/api";

export interface TimelineItem {
  key: string;
  kind: "plan" | "message" | "tool" | "final" | "error";
  text: string;
  tool?: string;
  status?: "running" | "ok" | "error";
}
export interface AgentState {
  running: boolean;
  items: TimelineItem[];
  pending: ConfirmationRequest | null;
  outcome: "finished" | "failed" | "cancelled" | null;
}
export const initialAgent: AgentState = { running: false, items: [], pending: null, outcome: null };

export type AgentAction = { type: "start" } | { type: "event"; event: AgentEvent } | { type: "clear_pending" } | { type: "ended_with_error"; message: string };

export function agentReducer(s: AgentState, a: AgentAction): AgentState {
  switch (a.type) {
    case "start":
      return { running: true, items: [], pending: null, outcome: null };
    case "clear_pending":
      return { ...s, pending: null };
    case "ended_with_error":
      return { ...s, running: false, pending: null, outcome: "failed", items: [...s.items, { key: `e${s.items.length}`, kind: "error", text: a.message }] };
    case "event": {
      const e = a.event;
      const key = `i${s.items.length}`;
      switch (e.type) {
        case "plan": return { ...s, items: [...s.items, { key, kind: "plan", text: e.text }] };
        case "message": return { ...s, items: [...s.items, { key, kind: "message", text: e.text }] };
        case "tool_started": return { ...s, items: [...s.items, { key: e.call_id, kind: "tool", tool: e.tool, text: e.summary, status: "running" }] };
        case "confirmation_requested": return { ...s, pending: e.request };
        case "tool_finished":
          return { ...s, pending: null, items: s.items.map((i) => (i.key === e.call_id ? { ...i, status: e.ok ? "ok" : "error", text: e.ok ? i.text : `${i.text}\n${e.preview}` } : i)) };
        case "finished": return { ...s, running: false, pending: null, outcome: "finished", items: [...s.items, { key, kind: "final", text: e.text }] };
        case "failed": return { ...s, running: false, pending: null, outcome: "failed", items: [...s.items, { key, kind: "error", text: e.error }] };
        case "cancelled": return { ...s, running: false, pending: null, outcome: "cancelled", items: s.items.map((i) => (i.status === "running" ? { ...i, status: "error" } : i)) };
      }
    }
  }
}
