import { useEffect, useReducer, useRef, useState } from "react";
import { call, errorText, listen, newId } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { agentReducer, initialAgent, type TimelineItem } from "../stores/agentReducer";
import { ConfirmDialog } from "../components/ConfirmDialog";
import type { AgentEnvelope, AgentOutcome } from "../types/api";

const ICON: Record<string, string> = { running: "◔", ok: "✓", error: "✕" };
const COLOR: Record<string, string> = { running: "text-amber-300", ok: "text-emerald-400", error: "text-red-400" };

function Item({ i }: { i: TimelineItem }) {
  if (i.kind === "tool")
    return (
      <li className="flex gap-3 py-2">
        <span className={`mt-0.5 w-5 text-center ${COLOR[i.status ?? "running"]} ${i.status === "running" ? "animate-pulse" : ""}`}>{ICON[i.status ?? "running"]}</span>
        <div className="min-w-0"><div className="text-[11px] uppercase tracking-wide text-slate-500">{i.tool}</div><div className="text-sm whitespace-pre-wrap break-words">{i.text}</div></div>
      </li>
    );
  const style = i.kind === "error" ? "border-red-400/40 text-red-200" : i.kind === "final" ? "border-accent/40" : "border-ink-600 text-slate-300";
  const label = { plan: "Plan", message: "Agent", final: "Result", error: "Error" }[i.kind];
  return <li className={`my-2 rounded-lg border bg-ink-900/60 px-3 py-2 ${style}`}><div className="text-[11px] uppercase tracking-wide text-slate-500">{label}</div><p className="text-sm whitespace-pre-wrap break-words">{i.text}</p></li>;
}

export function AgentPage() {
  const { status, go } = useApp();
  const [s, dispatch] = useReducer(agentReducer, initialAgent);
  const [task, setTask] = useState("");
  const runId = useRef<string | null>(null);

  useEffect(() => {
    let off = () => {};
    void listen<AgentEnvelope>("agent-event", (p) => { if (p.run_id === runId.current) dispatch({ type: "event", event: p.event }); }).then((u) => { off = u; });
    return () => off();
  }, []);

  const run = async () => {
    const t = task.trim();
    if (!t || s.running) return;
    const id = newId();
    runId.current = id;
    dispatch({ type: "start" });
    try { await call<AgentOutcome>("agent_run", { runId: id, task: t }); }
    catch (e) { const m = errorText(e); if (!/cancel/i.test(m)) dispatch({ type: "ended_with_error", message: m }); }
  };
  const decide = async (approve: boolean) => {
    const req = s.pending;
    if (!req) return;
    dispatch({ type: "clear_pending" });
    try { await call<boolean>("agent_confirm", { id: req.id, approve }); } catch (e) { dispatch({ type: "ended_with_error", message: errorText(e) }); }
  };
  const cancel = () => { if (runId.current) void call("agent_cancel", { runId: runId.current }).catch(() => {}); };

  return (
    <div className="h-full flex flex-col">
      {s.pending && <ConfirmDialog request={s.pending} onDecide={(a) => void decide(a)} />}
      <div className="px-6 pt-5">
        <h1 className="text-lg font-semibold text-slate-100">Computer agent</h1>
        <p className="text-sm text-slate-500 mt-1">Works only inside your allowed folders, and asks before deleting or overwriting anything. Every action is logged locally.</p>
        {status && !status.has_api_key && <button className="btn-primary mt-3" onClick={() => go("settings")}>Add your NVIDIA API key first</button>}
      </div>
      <div className="px-6 py-4">
        <div className="card p-2 flex gap-2 items-end">
          <textarea className="flex-1 bg-transparent resize-none outline-none px-2 py-1.5 placeholder:text-slate-600" rows={2} value={task} aria-label="Task for the agent" disabled={s.running}
            placeholder="e.g. Create a folder named Projects in my Documents, then list what's in Downloads"
            onChange={(e) => setTask(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void run(); } }} />
          {s.running ? <button className="btn-danger" onClick={cancel}>Stop</button> : <button className="btn-primary" disabled={!task.trim()} onClick={() => void run()}>Run</button>}
        </div>
        <p className="mt-1 text-[11px] text-slate-600">Ctrl+Enter to run. Stop cancels immediately and denies any pending approval.</p>
      </div>
      <ol className="flex-1 overflow-y-auto px-6 pb-6 divide-y divide-ink-800/0" aria-live="polite">
        {s.items.map((i) => <Item key={i.key} i={i} />)}
        {s.running && s.items.length === 0 && <li className="text-sm text-slate-500">Planning…</li>}
        {s.outcome === "cancelled" && <li className="text-sm text-slate-500">Cancelled.</li>}
      </ol>
    </div>
  );
}
