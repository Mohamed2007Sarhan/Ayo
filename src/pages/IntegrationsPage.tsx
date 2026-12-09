import { useEffect, useState } from "react";
import { call } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { BidiText, Card, ErrorLine, PageShell, useAction } from "../components/ui";
import type { Email, Research } from "../types/api";

export function IntegrationsPage() {
  const { t, settings, saveSettings } = useApp();
  const [q, setQ] = useState(""); const [res, setRes] = useState<Research | null>(null);
  const [url, setUrl] = useState(settings?.search_server_url ?? "");
  const [gm, setGm] = useState<{ configured: boolean; connected: boolean } | null>(null);
  const [cid, setCid] = useState(""); const [sec, setSec] = useState("");
  const [mq, setMq] = useState("is:unread"); const [mails, setMails] = useState<Email[]>([]);
  const [sum, setSum] = useState<Record<string, string>>({});
  const web = useAction(); const mail = useAction(); const cfg = useAction();
  const status = () => call<{ configured: boolean; connected: boolean }>("gmail_status").then(setGm).catch(() => {});
  useEffect(() => { void status(); }, []);
  useEffect(() => setUrl(settings?.search_server_url ?? ""), [settings?.search_server_url]);
  return (
    <PageShell title={t("int.title")}>
      <Card className="space-y-3">
        <h2 className="text-sm font-semibold">{t("int.web")}</h2>
        <div className="flex gap-2"><input className="input" dir="ltr" placeholder="http://localhost:8080" aria-label={t("int.web.server")} title={t("int.web.server")} value={url} onChange={(e) => setUrl(e.target.value)} />
          <button className="btn-ghost" onClick={() => void cfg.run(async () => { if (settings) await saveSettings({ ...settings, search_server_url: url.trim() }); })}>{t("common.save")}</button></div>
        <ErrorLine error={cfg.error} />
        <div className="flex gap-2"><input className="input" dir="auto" placeholder={t("int.web.ph")} aria-label={t("int.web.ph")} value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && q.trim()) void web.run(async () => setRes(await call<Research>("web_research", { question: q }))); }} />
          <button className="btn-primary" disabled={!q.trim() || web.busy} onClick={() => void web.run(async () => setRes(await call<Research>("web_research", { question: q })))}>{web.busy ? "…" : t("common.search")}</button></div>
        <ErrorLine error={web.error} />
        {res && <div className="space-y-2"><BidiText text={res.answer} />
          {res.invalid_citations.length > 0 && <p className="text-xs text-amber-300" role="alert">{t("int.badCite")} [{res.invalid_citations.join(", ")}]</p>}
          <h3 className="text-xs uppercase text-slate-500">{t("int.sources")}</h3>
          <ol className="text-xs space-y-1" dir="ltr">{res.sources.map((s) => <li key={s.n}>[{s.n}] {s.title} — <span className="text-accent break-all">{s.url}</span></li>)}</ol>
          {res.failed.length > 0 && <p className="text-[11px] text-slate-600">{res.failed.length} page(s) could not be read.</p>}</div>}
      </Card>
      <Card className="space-y-3">
        <h2 className="text-sm font-semibold">{t("int.gmail")}</h2>
        <p className="text-xs text-slate-500">Read-only access (gmail.readonly). AYO cannot send, delete or archive mail. Tokens are kept in the system keyring. Setup: docs/INTEGRATIONS.md. An email is sent to the AI provider only when you press Summarize on it.</p>
        {!gm?.connected ? (
          <div className="space-y-2"><input className="input" dir="ltr" placeholder={t("int.gmail.clientId")} aria-label={t("int.gmail.clientId")} value={cid} onChange={(e) => setCid(e.target.value)} />
            <input className="input" dir="ltr" type="password" autoComplete="off" placeholder="Client secret (Desktop-app clients)" value={sec} onChange={(e) => setSec(e.target.value)} />
            <button className="btn-primary" disabled={!cid.trim() || mail.busy} onClick={() => void mail.run(async () => { await call("gmail_connect", { clientId: cid, clientSecret: sec || null }); setSec(""); await status(); })}>{mail.busy ? "Waiting for the browser…" : t("int.gmail.connect")}</button></div>
        ) : (
          <div className="space-y-2">
            <div className="flex gap-2"><input className="input" dir="ltr" placeholder={t("int.gmail.search")} aria-label={t("int.gmail.search")} value={mq} onChange={(e) => setMq(e.target.value)} />
              <button className="btn-primary" disabled={mail.busy} onClick={() => void mail.run(async () => setMails(await call<Email[]>("gmail_search", { query: mq, max: 10 })))}>{t("common.search")}</button>
              <button className="btn-ghost" onClick={() => void mail.run(async () => { await call("gmail_disconnect"); setMails([]); await status(); })}>{t("int.gmail.disconnect")}</button></div>
            <ul className="space-y-2">{mails.map((m) => <li key={m.id} className="rounded-lg border border-ink-600 p-3 text-sm space-y-1"><p className="font-medium" dir="auto">{m.subject || "(no subject)"}</p><p className="text-xs text-slate-500" dir="auto">{m.from}</p><BidiText text={m.snippet} className="text-slate-400 text-xs" />
              <div className="flex gap-2"><button className="btn-ghost" onClick={() => void mail.run(async () => setSum({ ...sum, [m.id]: await call<string>("gmail_summarize", { id: m.id, task: "summary" }) }))}>Summarize</button>
                <button className="btn-ghost" onClick={() => void mail.run(async () => setSum({ ...sum, [m.id]: await call<string>("gmail_summarize", { id: m.id, task: "tasks" }) }))}>Extract tasks</button></div>
              {sum[m.id] && <BidiText text={sum[m.id]} />}</li>)}</ul>
          </div>)}
        <ErrorLine error={mail.error} />
      </Card>
    </PageShell>
  );
}
