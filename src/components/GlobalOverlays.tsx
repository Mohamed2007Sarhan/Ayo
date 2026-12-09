import { useEffect, useState } from "react";
import { call, listen } from "../lib/tauri";
import { useApp, type Page } from "../hooks/useApp";
import { ConfirmDialog } from "./ConfirmDialog";
import type { ConfirmationRequest, Reminder, Suggestion } from "../types/api";

interface Toast { id: number; kind: "reminder" | "suggest" | "context"; title: string; body: string; open?: Page; mute?: string }
let seq = 0;

/** Approval dialog for workflow / automation requests, and toasts for reminders, suggestions and context offers. */
export function GlobalOverlays() {
  const { t, go } = useApp();
  const [req, setReq] = useState<ConfirmationRequest | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const push = (x: Omit<Toast, "id">) => setToasts((l) => [...l.slice(-3), { ...x, id: ++seq }]);
  useEffect(() => {
    const offs: (() => void)[] = [];
    void listen<ConfirmationRequest>("confirmation-request", setReq).then((u) => offs.push(u));
    void listen<Reminder>("reminder-due", (r) => push({ kind: "reminder", title: t("toast.reminder"), body: r.title })).then((u) => offs.push(u));
    void listen<Suggestion>("suggestion", (s) => push({ kind: "suggest", title: s.title, body: s.reason, mute: s.actions.includes("mute_activity") ? s.id : undefined })).then((u) => offs.push(u));
    void listen<{ action?: { activity: string; reason: string; mode: string } }>("context-event", (o) => {
      if (o.action) push({ kind: "context", title: t(`act.${o.action.activity}` as "act.general"), body: o.action.reason, open: o.action.activity === "pdf_study" || o.action.activity === "writing" || o.action.activity === "browsing" ? "translate" : o.action.activity === "general" ? undefined : "chat" });
    }).then((u) => offs.push(u));
    return () => offs.forEach((o) => o());
  }, [t]);
  return (
    <>
      {req && <ConfirmDialog request={req} onDecide={(approve) => { const id = req.id; setReq(null); void call("agent_confirm", { id, approve }).catch(() => {}); }} />}
      <div className="fixed bottom-10 end-4 z-40 space-y-2 w-80" aria-live="polite">
        {toasts.map((x) => (
          <div key={x.id} className="card p-3 text-sm border-accent/30">
            <p className="font-medium" dir="auto">{x.title}</p><p className="text-xs text-slate-400 mt-0.5" dir="auto">{x.body}</p>
            <div className="mt-2 flex gap-2">
              {x.open && <button className="btn-primary !py-1" onClick={() => { go(x.open!); setToasts((l) => l.filter((z) => z.id !== x.id)); }}>{t("toast.open")}</button>}
              <button className="btn-ghost !py-1" onClick={() => setToasts((l) => l.filter((z) => z.id !== x.id))}>{t("toast.dismiss")}</button>
            </div>
          </div>))}
      </div>
    </>
  );
}
