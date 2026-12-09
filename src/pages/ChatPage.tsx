import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { call, errorText, listen, newId } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { chatReducer, initialChat, transientHistory, type UiMessage } from "../stores/chatReducer";
import { TextBlock } from "../components/TextBlock";
import type { ChatEnvelope, ChatInput, ChatResult, ConversationSummary, StoredMessage } from "../types/api";

function Bubble({ m }: { m: UiMessage }) {
  const user = m.role === "user";
  return (
    <div className={`flex ${user ? "justify-end" : "justify-start"}`}>
      <div className={`max-w-[85%] rounded-2xl px-4 py-3 ${user ? "bg-accent/15 border border-accent/30" : "card"}`}>
        {!user && m.reasoning && (
          <details className="mb-2 text-xs text-slate-400" open={m.status === "streaming" && m.text === ""}>
            <summary className="cursor-pointer select-none hover:text-slate-200">Thinking{m.status === "streaming" && m.text === "" ? "…" : ""}</summary>
            <p className="mt-1 whitespace-pre-wrap border-l-2 border-ink-500 pl-3 text-slate-500">{m.reasoning}</p>
          </details>
        )}
        {m.text ? <TextBlock text={m.text} /> : m.status === "streaming" ? <span className="inline-block w-2 h-4 bg-accent/80 animate-pulse rounded-sm" aria-label="Waiting for response" /> : null}
        {m.status === "error" && <p className="mt-2 text-xs text-red-300" role="alert">⚠ {m.error}</p>}
        {m.status === "cancelled" && <p className="mt-2 text-xs text-slate-500">Stopped.</p>}
        {m.usage && <p className="mt-2 text-[11px] text-slate-600">{m.usage.total_tokens} tokens ({m.usage.prompt_tokens} in / {m.usage.completion_tokens} out)</p>}
      </div>
    </div>
  );
}

export function ChatPage() {
  const { status, settings, go, t } = useApp();
  const [chat, dispatch] = useReducer(chatReducer, initialChat);
  const [convs, setConvs] = useState<ConversationSummary[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [listError, setListError] = useState<string | null>(null);
  const requestId = useRef<string | null>(null);
  const cancelled = useRef(false);
  const bottom = useRef<HTMLDivElement>(null);
  const incognito = !!status?.incognito;

  const refreshList = useCallback(async () => {
    try { setConvs(await call<ConversationSummary[]>("list_conversations")); setListError(null); } catch (e) { setListError(errorText(e)); }
  }, []);
  useEffect(() => { void refreshList(); }, [refreshList]);

  useEffect(() => {
    let off = () => {};
    void listen<ChatEnvelope>("chat-event", (p) => { if (p.request_id === requestId.current) dispatch({ type: "event", event: p.event }); }).then((u) => { off = u; });
    return () => off();
  }, []);
  useEffect(() => { bottom.current?.scrollIntoView({ behavior: "smooth", block: "end" }); }, [chat.messages]);

  const open = async (id: string) => {
    try {
      const msgs = await call<StoredMessage[]>("get_conversation", { id });
      dispatch({ type: "load", messages: msgs });
      setActiveId(id);
    } catch (e) { setListError(errorText(e)); }
  };
  const fresh = () => { dispatch({ type: "reset" }); setActiveId(null); };
  const remove = async (id: string) => {
    try { await call("delete_conversation", { id }); if (id === activeId) fresh(); await refreshList(); } catch (e) { setListError(errorText(e)); }
  };

  const send = async () => {
    const t = text.trim();
    if (!t || chat.streaming) return;
    setText("");
    const rid = newId();
    requestId.current = rid;
    cancelled.current = false;
    const input: ChatInput = { conversation_id: incognito ? null : activeId, text: t, transient_history: incognito ? transientHistory(chat.messages) : [] };
    dispatch({ type: "user_sent", id: newId(), text: t, assistantId: newId() });
    try {
      const r = await call<ChatResult>("chat_send", { requestId: rid, input });
      if (r.conversation_id) setActiveId(r.conversation_id);
      if (!incognito) await refreshList();
    } catch (e) {
      if (cancelled.current) dispatch({ type: "cancelled" });
      else dispatch({ type: "failed", message: errorText(e) });
      if (!incognito) await refreshList();
    }
  };
  const stop = () => { cancelled.current = true; if (requestId.current) void call("chat_cancel", { requestId: requestId.current }).catch(() => {}); };

  const noKey = status && !status.has_api_key;
  return (
    <div className="h-full flex">
      {!incognito && (
        <aside className="w-60 shrink-0 border-r border-ink-700 bg-ink-900/60 flex flex-col">
          <div className="p-3"><button className="btn-ghost w-full" onClick={fresh}>＋ {t("chat.new")}</button></div>
          <div className="flex-1 overflow-y-auto px-2 pb-2 space-y-0.5">
            {listError && <p className="px-2 text-xs text-red-300">{listError}</p>}
            {convs.map((c) => (
              <div key={c.id} className={`group flex items-center rounded-lg ${c.id === activeId ? "bg-ink-700" : "hover:bg-ink-800"}`}>
                <button className="flex-1 min-w-0 text-start px-2.5 py-2 text-[13px] truncate" onClick={() => void open(c.id)} title={c.title}>{c.title}</button>
                <button className="px-2 text-slate-600 hover:text-red-400 opacity-0 group-hover:opacity-100 focus:opacity-100" aria-label={`Delete ${c.title}`} onClick={() => void remove(c.id)}>✕</button>
              </div>
            ))}
            {convs.length === 0 && !listError && <p className="px-3 py-2 text-xs text-slate-600">No conversations yet.</p>}
          </div>
        </aside>
      )}
      <section className="flex-1 min-w-0 flex flex-col">
        <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
          {chat.messages.length === 0 && (
            <div className="h-full grid place-items-center text-center">
              <div className="max-w-md">
                <div className="mx-auto mb-4 w-12 h-12 rounded-2xl bg-accent/15 border border-accent/30 grid place-items-center text-accent text-xl">A</div>
                <h1 className="text-lg font-semibold text-slate-100">{t("chat.empty.title")}</h1>
                <p className="mt-1 text-sm text-slate-500">Powered by {settings?.model ?? "NVIDIA Nemotron"}. Conversations and memories stay on this computer.</p>
                {noKey && <button className="btn-primary mt-4" onClick={() => go("settings")}>Add your NVIDIA API key</button>}
              </div>
            </div>
          )}
          {chat.messages.map((m) => <Bubble key={m.id} m={m} />)}
          <div ref={bottom} />
        </div>
        <div className="p-4 border-t border-ink-700 bg-ink-900/60">
          <div className="card flex items-end gap-2 p-2">
            <textarea dir="auto" className="flex-1 bg-transparent resize-none outline-none px-2 py-1.5 max-h-40 placeholder:text-slate-600" rows={2} value={text} aria-label="Message"
              placeholder={noKey ? "Add your API key in Settings to start…" : t("chat.placeholder")}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); } }} />
            {chat.streaming ? <button className="btn-danger" onClick={stop}>{t("chat.stop")}</button> : <button className="btn-primary" disabled={!text.trim()} onClick={() => void send()}>{t("chat.send")}</button>}
          </div>
        </div>
      </section>
    </div>
  );
}
