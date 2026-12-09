import type { ChatEvent, StoredMessage, Usage } from "../types/api";

export interface UiMessage {
  id: string;
  role: "user" | "assistant";
  text: string;
  reasoning: string;
  status: "done" | "streaming" | "error" | "cancelled";
  error?: string;
  usage?: Usage;
}
export interface ChatState { messages: UiMessage[]; streaming: boolean }
export const initialChat: ChatState = { messages: [], streaming: false };

export type ChatAction =
  | { type: "load"; messages: StoredMessage[] }
  | { type: "reset" }
  | { type: "user_sent"; id: string; text: string; assistantId: string }
  | { type: "event"; event: ChatEvent }
  | { type: "failed"; message: string }
  | { type: "cancelled" };

function updateLast(s: ChatState, f: (m: UiMessage) => UiMessage): ChatState {
  const i = s.messages.length - 1;
  if (i < 0 || s.messages[i].role !== "assistant") return s;
  const messages = s.messages.slice();
  messages[i] = f(messages[i]);
  return { ...s, messages };
}

export function chatReducer(s: ChatState, a: ChatAction): ChatState {
  switch (a.type) {
    case "load":
      return {
        streaming: false,
        messages: a.messages
          .filter((m) => m.role === "user" || m.role === "assistant")
          .map((m) => ({ id: `db-${m.id}`, role: m.role as "user" | "assistant", text: m.content, reasoning: m.reasoning ?? "", status: "done" as const })),
      };
    case "reset":
      return initialChat;
    case "user_sent":
      return {
        streaming: true,
        messages: [...s.messages,
          { id: a.id, role: "user", text: a.text, reasoning: "", status: "done" },
          { id: a.assistantId, role: "assistant", text: "", reasoning: "", status: "streaming" }],
      };
    case "event": {
      const e = a.event;
      if (e.type === "text") return updateLast(s, (m) => ({ ...m, text: m.text + e.text }));
      if (e.type === "reasoning") return updateLast(s, (m) => ({ ...m, reasoning: m.reasoning + e.text }));
      if (e.type === "usage") return updateLast(s, (m) => ({ ...m, usage: { prompt_tokens: e.prompt_tokens, completion_tokens: e.completion_tokens, total_tokens: e.total_tokens } }));
      return { ...updateLast(s, (m) => ({ ...m, status: "done" })), streaming: false };
    }
    case "failed":
      return { ...updateLast(s, (m) => ({ ...m, status: "error", error: a.message })), streaming: false };
    case "cancelled":
      return { ...updateLast(s, (m) => ({ ...m, status: "cancelled" })), streaming: false };
  }
}

/** History to send for incognito sessions (nothing is persisted, so the UI carries it). */
export function transientHistory(messages: UiMessage[]): { role: string; content: string }[] {
  return messages.filter((m) => m.status === "done" && m.text.trim() !== "").map((m) => ({ role: m.role, content: m.text }));
}
