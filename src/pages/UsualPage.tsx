import { useCallback, useEffect, useState } from "react";
import { call, listen, newId } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { Card, ErrorLine, fmtTime, PageShell, tzOffsetSecs, useAction } from "../components/ui";
import type { RunRecord, Schedule, StepLog, Workflow, WorkflowStep } from "../types/api";

const TOOLS = ["list_dir", "read_file", "search_files", "create_dir", "write_file", "move_path", "copy_path", "delete_path", "run_command", "open_app"];
const EXAMPLE: Record<string, string> = {
  list_dir: '{"path": "~/Documents"}', read_file: '{"path": "~/Documents/notes.md"}', search_files: '{"root": "~/Downloads", "pattern": "*.pdf"}', create_dir: '{"path": "~/Documents/Study"}',
  write_file: '{"path": "~/Documents/todo.md", "content": "# Today"}', move_path: '{"from": "~/Downloads/a.pdf", "to": "~/Documents/a.pdf"}', copy_path: '{"from": "~/Documents/a", "to": "~/Documents/a-backup"}',
  delete_path: '{"path": "~/Downloads/old.zip"}', run_command: '{"program": "ls", "args": ["-l", "~/Documents"]}', open_app: '{"app": "editor", "path": "~/Documents"}',
};
interface Draft { id: string | null; name: string; description: string; confirm_each: boolean; enabled: boolean; steps: { tool: string; args: string; description: string; continue_on_error: boolean }[]; sched: "none" | "daily" | "weekly" | "interval"; time: string; weekday: number; every: number }
const blank = (): Draft => ({ id: null, name: "", description: "", confirm_each: true, enabled: true, steps: [{ tool: "open_app", args: EXAMPLE.open_app, description: "", continue_on_error: false }], sched: "none", time: "08:00", weekday: 0, every: 60 });

function toDraft(w: Workflow): Draft {
  const s = w.schedule;
  return { id: w.id, name: w.name, description: w.description, confirm_each: w.confirm_each, enabled: w.enabled,
    steps: w.steps.map((x) => ({ tool: x.tool, args: JSON.stringify(x.args), description: x.description, continue_on_error: x.continue_on_error })),
    sched: s ? s.kind : "none", time: s?.time_min != null ? `${String(Math.floor(s.time_min / 60)).padStart(2, "0")}:${String(s.time_min % 60).padStart(2, "0")}` : "08:00", weekday: s?.weekday ?? 0, every: s?.every_minutes ?? 60 };
}
export function fromDraft(d: Draft): { name: string; description: string; confirm_each: boolean; enabled: boolean; steps: WorkflowStep[]; schedule: Schedule | null } {
  const [h, m] = d.time.split(":").map(Number);
  const time_min = h * 60 + m;
  const schedule: Schedule | null = d.sched === "none" ? null : d.sched === "interval" ? { kind: "interval", time_min: null, weekday: null, every_minutes: d.every } : { kind: d.sched, time_min, weekday: d.sched === "weekly" ? d.weekday : null, every_minutes: null };
  return { name: d.name, description: d.description, confirm_each: d.confirm_each, enabled: d.enabled, schedule,
    steps: d.steps.map((s, i) => { let args: Record<string, unknown>; try { args = JSON.parse(s.args); } catch { throw new Error(`Step ${i + 1}: the arguments are not valid JSON`); } return { tool: s.tool, args, description: s.description, continue_on_error: s.continue_on_error }; }) };
}

export function UsualPage() {
  const { t } = useApp();
  const [list, setList] = useState<Workflow[]>([]);
  const [d, setD] = useState<Draft | null>(null);
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [live, setLive] = useState<StepLog[]>([]);
  const [runId, setRunId] = useState<string | null>(null);
  const a = useAction();
  const load = useCallback(() => call<Workflow[]>("workflows_list").then(setList).catch(() => {}), []);
  useEffect(() => { void load(); }, [load]);
  useEffect(() => { let off = () => {}; void listen<{ run_id: string; step: StepLog }>("workflow-step", (p) => setLive((l) => (p.run_id === runId ? [...l, p.step] : l))).then((u) => { off = u; }); return () => off(); }, [runId]);
  useEffect(() => { if (d?.id) void call<RunRecord[]>("workflow_runs", { id: d.id }).then(setRuns).catch(() => {}); else setRuns([]); }, [d?.id, runId]);

  const save = () => a.run(async () => { if (!d) return; const w = await call<Workflow>("workflow_save", { id: d.id, workflow: fromDraft(d) }); await load(); setD(toDraft(w)); });
  const run = (id: string) => a.run(async () => { const rid = newId(); setRunId(rid); setLive([]); await call("workflow_run", { runId: rid, id }); setRunId(null); const r = await call<RunRecord[]>("workflow_runs", { id }); setRuns(r); });
  const setStep = (i: number, p: Partial<Draft["steps"][0]>) => d && setD({ ...d, steps: d.steps.map((s, j) => (j === i ? { ...s, ...p } : s)) });
  return (
    <PageShell title={t("usual.title")} actions={<button className="btn-primary" onClick={() => setD(blank())}>＋ {t("usual.new")}</button>}>
      <div className="grid md:grid-cols-[15rem_1fr] gap-4">
        <Card className="space-y-1 max-h-[70vh] overflow-y-auto">
          {list.map((w) => <button key={w.id} onClick={() => setD(toDraft(w))} className={`w-full text-start px-2 py-1.5 rounded-lg text-sm ${d?.id === w.id ? "bg-ink-700" : "hover:bg-ink-700/60"}`}><span dir="auto">{w.name}</span>{w.learned && <span className="ms-2 chip border-accent/40 text-accent">{t("usual.learned")}</span>}{!w.enabled && <span className="ms-2 text-[11px] text-slate-600">off</span>}</button>)}
          {list.length === 0 && <p className="text-xs text-slate-600">{t("ws.noItems")}</p>}
        </Card>
        {d && (
          <Card className="space-y-3">
            <input className="input" dir="auto" placeholder={t("usual.name")} aria-label={t("usual.name")} value={d.name} onChange={(e) => setD({ ...d, name: e.target.value })} />
            <h3 className="text-xs uppercase text-slate-500">{t("usual.steps")}</h3>
            {d.steps.map((s, i) => (
              <div key={i} className="rounded-lg border border-ink-600 p-2 space-y-1.5">
                <div className="flex gap-2"><select className="input !w-44" value={s.tool} aria-label="Tool" onChange={(e) => setStep(i, { tool: e.target.value, args: EXAMPLE[e.target.value] })}>{TOOLS.map((x) => <option key={x}>{x}</option>)}</select>
                  <input className="input" dir="auto" placeholder="Description" value={s.description} onChange={(e) => setStep(i, { description: e.target.value })} />
                  <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => setD({ ...d, steps: d.steps.filter((_, j) => j !== i) })}>✕</button></div>
                <textarea className="input font-mono text-xs" dir="ltr" rows={2} spellCheck={false} aria-label="Arguments (JSON)" value={s.args} onChange={(e) => setStep(i, { args: e.target.value })} />
                <label className="text-xs flex gap-2 items-center text-slate-400"><input type="checkbox" checked={s.continue_on_error} onChange={(e) => setStep(i, { continue_on_error: e.target.checked })} />Continue if this step fails</label>
              </div>))}
            <button className="btn-ghost" onClick={() => setD({ ...d, steps: [...d.steps, { tool: "list_dir", args: EXAMPLE.list_dir, description: "", continue_on_error: false }] })}>＋ {t("usual.addStep")}</button>
            <label className="text-sm flex gap-2 items-center"><input type="checkbox" checked={d.confirm_each} onChange={(e) => setD({ ...d, confirm_each: e.target.checked })} />{t("usual.confirmEach")}</label>
            <div className="flex flex-wrap gap-2 items-center"><span className="text-sm">{t("usual.schedule")}:</span>
              <select className="input !w-auto" value={d.sched} onChange={(e) => setD({ ...d, sched: e.target.value as Draft["sched"] })} aria-label={t("usual.schedule")}><option value="none">{t("usual.none")}</option><option value="daily">{t("usual.daily")}</option><option value="weekly">{t("usual.weekly")}</option><option value="interval">{t("usual.interval")}</option></select>
              {(d.sched === "daily" || d.sched === "weekly") && <input type="time" className="input !w-auto" value={d.time} onChange={(e) => setD({ ...d, time: e.target.value })} />}
              {d.sched === "weekly" && <select className="input !w-auto" value={d.weekday} onChange={(e) => setD({ ...d, weekday: Number(e.target.value) })}>{["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((n, i) => <option key={n} value={i}>{n}</option>)}</select>}
              {d.sched === "interval" && <input type="number" min={5} className="input !w-24" value={d.every} onChange={(e) => setD({ ...d, every: Number(e.target.value) })} />}
              <label className="text-sm flex gap-2 items-center ms-auto"><input type="checkbox" checked={d.enabled} onChange={(e) => setD({ ...d, enabled: e.target.checked })} />Enabled</label></div>
            <div className="flex gap-2">
              <button className="btn-primary" disabled={a.busy || !d.name.trim()} onClick={() => void save()}>{t("common.save")}</button>
              {d.id && <><button className="btn-ghost" disabled={!!runId} onClick={() => void run(d.id!)}>▶ {t("common.run")}</button>
                {runId && <button className="btn-danger" onClick={() => void call("workflow_cancel", { runId })}>{t("chat.stop")}</button>}
                <button className="btn-ghost" onClick={() => void a.run(async () => { const c = await call<Workflow>("workflow_duplicate", { id: d.id }); await load(); setD(toDraft(c)); })}>{t("usual.duplicate")}</button>
                <button className="btn-danger ms-auto" onClick={() => void a.run(async () => { await call("workflow_delete", { id: d.id }); setD(null); await load(); })}>{t("common.delete")}</button></>}
            </div>
            <ErrorLine error={a.error} />
            {live.length > 0 && <ul className="text-xs font-mono space-y-0.5" dir="ltr" aria-live="polite">{live.map((s) => <li key={s.index} className={s.status === "ok" ? "text-emerald-400" : s.status === "failed" || s.status === "declined" ? "text-red-300" : "text-slate-400"}>{s.index + 1}. [{s.status}] {s.summary} {s.detail}</li>)}</ul>}
            {runs.length > 0 && <div><h3 className="text-xs uppercase text-slate-500 mb-1">{t("usual.runs")}</h3><ul className="space-y-1 text-xs">{runs.map((r) => <li key={r.id} className="text-slate-400"><details><summary className="cursor-pointer">{fmtTime(r.started_at)} — {r.status}</summary><pre className="whitespace-pre-wrap text-[11px] text-slate-500 mt-1" dir="ltr">{r.log}</pre></details></li>)}</ul></div>}
          </Card>
        )}
      </div>
      <p className="hidden">{tzOffsetSecs()}</p>
    </PageShell>
  );
}
