import { describe, expect, it } from "vitest";
import { chatReducer, initialChat, transientHistory } from "./chatReducer";
import { agentReducer, initialAgent } from "./agentReducer";

const sent = chatReducer(initialChat, { type: "user_sent", id: "u1", text: "hi", assistantId: "a1" });

describe("chatReducer", () => {
  it("adds the user message and an empty streaming assistant message", () => {
    expect(sent.streaming).toBe(true);
    expect(sent.messages.map((m) => [m.role, m.status])).toEqual([["user", "done"], ["assistant", "streaming"]]);
  });
  it("accumulates text and reasoning separately and finishes on done", () => {
    let s = sent;
    s = chatReducer(s, { type: "event", event: { type: "reasoning", text: "thinking " } });
    s = chatReducer(s, { type: "event", event: { type: "text", text: "Hel" } });
    s = chatReducer(s, { type: "event", event: { type: "text", text: "lo" } });
    s = chatReducer(s, { type: "event", event: { type: "usage", prompt_tokens: 3, completion_tokens: 2, total_tokens: 5 } });
    s = chatReducer(s, { type: "event", event: { type: "done", finish_reason: "stop" } });
    const m = s.messages[1];
    expect([m.text, m.reasoning, m.status, m.usage?.total_tokens, s.streaming]).toEqual(["Hello", "thinking ", "done", 5, false]);
  });
  it("keeps partial text on failure and cancel", () => {
    const partial = chatReducer(sent, { type: "event", event: { type: "text", text: "par" } });
    const failed = chatReducer(partial, { type: "failed", message: "boom" });
    expect(failed.messages[1]).toMatchObject({ text: "par", status: "error", error: "boom" });
    expect(failed.streaming).toBe(false);
    expect(chatReducer(partial, { type: "cancelled" }).messages[1]).toMatchObject({ text: "par", status: "cancelled" });
  });
  it("never mutates the previous state", () => {
    const before = JSON.stringify(sent);
    chatReducer(sent, { type: "event", event: { type: "text", text: "x" } });
    expect(JSON.stringify(sent)).toBe(before);
  });
  it("ignores stream events when there is no assistant message", () => {
    expect(chatReducer(initialChat, { type: "event", event: { type: "text", text: "x" } })).toEqual(initialChat);
  });
  it("loads stored messages, dropping system/tool roles", () => {
    const s = chatReducer(initialChat, { type: "load", messages: [
      { id: 1, role: "system", content: "s", reasoning: null, created_at: 0 },
      { id: 2, role: "user", content: "q", reasoning: null, created_at: 0 },
      { id: 3, role: "assistant", content: "a", reasoning: "r", created_at: 0 }] });
    expect(s.messages.map((m) => m.role)).toEqual(["user", "assistant"]);
    expect(s.messages[1].reasoning).toBe("r");
  });
  it("builds transient history from completed messages only", () => {
    const s = chatReducer(sent, { type: "event", event: { type: "text", text: "partial" } });
    expect(transientHistory(s.messages)).toEqual([{ role: "user", content: "hi" }]);
  });
});

describe("agentReducer", () => {
  it("tracks tool lifecycle and the final report", () => {
    let s = agentReducer(initialAgent, { type: "start" });
    s = agentReducer(s, { type: "event", event: { type: "plan", text: "1. list" } });
    s = agentReducer(s, { type: "event", event: { type: "tool_started", call_id: "c1", tool: "list_dir", summary: "List /x" } });
    expect(s.items[1]).toMatchObject({ status: "running" });
    s = agentReducer(s, { type: "event", event: { type: "tool_finished", call_id: "c1", tool: "list_dir", ok: true, preview: "…" } });
    s = agentReducer(s, { type: "event", event: { type: "finished", text: "done" } });
    expect(s.items.map((i) => i.kind)).toEqual(["plan", "tool", "final"]);
    expect(s.items[1].status).toBe("ok");
    expect([s.running, s.outcome]).toEqual([false, "finished"]);
  });
  it("shows and clears confirmation requests", () => {
    const req = { id: "r", tool: "delete_path", summary: "Move to Trash: /x", paths: ["/x"] };
    let s = agentReducer(agentReducer(initialAgent, { type: "start" }), { type: "event", event: { type: "confirmation_requested", request: req } });
    expect(s.pending).toEqual(req);
    s = agentReducer(s, { type: "clear_pending" });
    expect(s.pending).toBeNull();
  });
  it("marks running tools as failed when cancelled and clears pending", () => {
    let s = agentReducer(initialAgent, { type: "start" });
    s = agentReducer(s, { type: "event", event: { type: "tool_started", call_id: "c", tool: "run_command", summary: "x" } });
    s = agentReducer(s, { type: "event", event: { type: "cancelled" } });
    expect([s.running, s.outcome, s.items[0].status, s.pending]).toEqual([false, "cancelled", "error", null]);
  });
  it("records refused tool calls as errors with the reason", () => {
    let s = agentReducer(initialAgent, { type: "start" });
    s = agentReducer(s, { type: "event", event: { type: "tool_started", call_id: "c", tool: "delete_path", summary: "Delete" } });
    s = agentReducer(s, { type: "event", event: { type: "tool_finished", call_id: "c", tool: "delete_path", ok: false, preview: "not approved" } });
    expect(s.items[0]).toMatchObject({ status: "error" });
    expect(s.items[0].text).toContain("not approved");
  });
});
