import { useCallback, useEffect, useState } from "react";
import { call } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { Card, ErrorLine, fmtTime, PageShell, tzOffsetSecs, useAction } from "../components/ui";
import type { Note, Reminder, Task } from "../types/api";

type Tab = "notes" | "tasks" | "reminders";
const PRI = ["Low", "Normal", "High", "Urgent"];

function Notes() {
  const { t } = useApp();
  const [notes, setNotes] = useState<Note[]>([]);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<Note | null>(null);
  const [draft, setDraft] = useState({ title: "", body: "", folder: "", pinned: false });
  const a = useAction();
  const load = useCallback(() => call<Note[]>("notes_list", { query: q }).then(setNotes).catch(() => {}), [q]);
  useEffect(() => { void load(); }, [load]);
  const open = (n: Note | null) => { setSel(n); setDraft(n ? { title: n.title, body: n.body, folder: n.folder, pinned: n.pinned } : { title: "", body: "", folder: "", pinned: false }); };
  const save = () => a.run(async () => { const n = await call<Note>("note_save", { id: sel?.id ?? null, ...draft }); setSel(n); await load(); });
  return (
    <div className="grid grid-cols-[16rem_1fr] gap-4">
      <Card className="space-y-2 max-h-[60vh] overflow-y-auto">
        <input className="input" placeholder={t("common.search")} aria-label={t("common.search")} value={q} onChange={(e) => setQ(e.target.value)} />
        <button className="btn-ghost w-full" onClick={() => open(null)}>＋ {t("ws.newNote")}</button>
        {notes.map((n) => <button key={n.id} onClick={() => open(n)} className={`w-full text-start px-2 py-1.5 rounded-lg text-sm truncate ${sel?.id === n.id ? "bg-ink-700" : "hover:bg-ink-700/60"}`}>{n.pinned ? "📌 " : ""}{n.title}</button>)}
        {notes.length === 0 && <p className="text-xs text-slate-600">{t("ws.noItems")}</p>}
      </Card>
      <Card className="space-y-2">
        <input className="input" dir="auto" placeholder={t("ws.title.ph")} aria-label={t("ws.title.ph")} value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
        <textarea className="input min-h-[16rem]" dir="auto" placeholder={t("ws.body.ph")} aria-label={t("ws.body.ph")} value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
        <div className="flex items-center gap-3">
          <label className="text-sm flex items-center gap-2"><input type="checkbox" checked={draft.pinned} onChange={(e) => setDraft({ ...draft, pinned: e.target.checked })} />{t("ws.pin")}</label>
          <button className="btn-primary" disabled={!draft.title.trim() || a.busy} onClick={() => void save()}>{t("common.save")}</button>
          {sel && <button className="btn-danger" onClick={() => void a.run(async () => { await call("note_delete", { id: sel.id }); open(null); await load(); })}>{t("common.delete")}</button>}
        </div>
        <ErrorLine error={a.error} />
      </Card>
    </div>
  );
}

function Tasks() {
  const { t } = useApp();
  const [tasks, setTasks] = useState<Task[]>([]);
  const [title, setTitle] = useState(""); const [pri, setPri] = useState(1); const [due, setDue] = useState("");
  const [done, setDone] = useState(false);
  const a = useAction();
  const load = useCallback(() => call<Task[]>("tasks_list", { includeDone: done, search: null }).then(setTasks).catch(() => {}), [done]);
  useEffect(() => { void load(); }, [load]);
  const add = () => a.run(async () => { await call("task_save", { id: null, task: { title, notes: "", priority: pri, due_at: due ? Math.floor(new Date(due).getTime() / 1000) : null, project: null } }); setTitle(""); setDue(""); await load(); });
  return (
    <div className="space-y-3">
      <Card className="flex flex-wrap gap-2 items-end">
        <input className="input flex-1 min-w-[12rem]" dir="auto" placeholder={t("ws.task.ph")} aria-label={t("ws.task.ph")} value={title} onChange={(e) => setTitle(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && title.trim()) void add(); }} />
        <select className="input !w-auto" value={pri} aria-label={t("ws.priority")} onChange={(e) => setPri(Number(e.target.value))}>{PRI.map((p, i) => <option key={p} value={i}>{p}</option>)}</select>
        <input className="input !w-auto" type="datetime-local" aria-label={t("ws.due")} value={due} onChange={(e) => setDue(e.target.value)} />
        <button className="btn-primary" disabled={!title.trim() || a.busy} onClick={() => void add()}>{t("common.add")}</button>
        <ErrorLine error={a.error} />
      </Card>
      <label className="text-sm flex items-center gap-2"><input type="checkbox" checked={done} onChange={(e) => setDone(e.target.checked)} />{t("ws.showDone")}</label>
      <ul className="space-y-2">
        {tasks.map((k) => (
          <li key={k.id} className="card px-4 py-2.5 flex items-center gap-3">
            <input type="checkbox" aria-label={k.title} checked={!!k.done_at} onChange={(e) => void call("task_done", { id: k.id, done: e.target.checked }).then(load)} />
            <div className="flex-1 min-w-0"><p dir="auto" className={`text-sm ${k.done_at ? "line-through text-slate-600" : ""}`}>{k.title}</p>
              <p className="text-[11px] text-slate-500">{PRI[k.priority]}{k.due_at ? ` · ${t("ws.due")} ${fmtTime(k.due_at)}` : ""}</p></div>
            <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => void call("task_delete", { id: k.id }).then(load)}>✕</button>
          </li>
        ))}
        {tasks.length === 0 && <li className="text-xs text-slate-600">{t("ws.noItems")}</li>}
      </ul>
    </div>
  );
}

function Reminders() {
  const { t } = useApp();
  const [items, setItems] = useState<Reminder[]>([]);
  const [title, setTitle] = useState(""); const [when, setWhen] = useState("");
  const a = useAction();
  const load = () => call<Reminder[]>("reminders_list").then(setItems).catch(() => {});
  useEffect(() => { void load(); }, []);
  const add = () => a.run(async () => { await call("reminder_create", { title, body: "", whenText: when, dueAt: null, recur: null, tzOffsetSecs: tzOffsetSecs() }); setTitle(""); setWhen(""); await load(); });
  return (
    <div className="space-y-3">
      <Card className="space-y-2">
        <input className="input" dir="auto" placeholder={t("ws.reminder.ph")} aria-label={t("ws.reminder.ph")} value={title} onChange={(e) => setTitle(e.target.value)} />
        <div className="flex gap-2"><input className="input" dir="ltr" placeholder={t("ws.when.ph")} aria-label={t("ws.when.ph")} value={when} onChange={(e) => setWhen(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && title.trim() && when.trim()) void add(); }} />
          <button className="btn-primary" disabled={!title.trim() || !when.trim() || a.busy} onClick={() => void add()}>{t("common.add")}</button></div>
        <ErrorLine error={a.error} />
      </Card>
      <ul className="space-y-2">
        {items.map((r) => <li key={r.id} className="card px-4 py-2.5 flex items-center gap-3"><div className="flex-1"><p dir="auto" className="text-sm">{r.title}</p><p className="text-[11px] text-slate-500">{fmtTime(r.due_at)}{r.recur !== "none" ? ` · ${r.recur}` : ""}</p></div>
          <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => void call("reminder_delete", { id: r.id }).then(load)}>✕</button></li>)}
        {items.length === 0 && <li className="text-xs text-slate-600">{t("ws.noItems")}</li>}
      </ul>
    </div>
  );
}

export function WorkspacePage() {
  const { t } = useApp();
  const [tab, setTab] = useState<Tab>("notes");
  return (
    <PageShell title={t("ws.title")}>
      <div role="tablist" className="flex gap-1">
        {(["notes", "tasks", "reminders"] as Tab[]).map((k) => <button key={k} role="tab" aria-selected={tab === k} onClick={() => setTab(k)} className={`btn ${tab === k ? "bg-accent/15 text-accent" : "bg-ink-800 text-slate-400 hover:text-slate-200"}`}>{t(`ws.${k}` as "ws.notes")}</button>)}
      </div>
      {tab === "notes" && <Notes />}{tab === "tasks" && <Tasks />}{tab === "reminders" && <Reminders />}
    </PageShell>
  );
}
