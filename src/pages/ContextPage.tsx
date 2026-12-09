import { useCallback, useEffect, useState } from "react";
import { call } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { Card, ErrorLine, fmtTime, PageShell, tzOffsetSecs, useAction } from "../components/ui";
import type { ActivityId, ContextSettings, ContextState, ProactiveSettings } from "../types/api";

const ACTS: ActivityId[] = ["pdf_study", "writing", "programming", "security_research", "browsing", "general"];
const hm = (m: number | null) => (m == null ? "" : `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`);
const toMin = (s: string) => (s ? Number(s.split(":")[0]) * 60 + Number(s.split(":")[1]) : null);

export function ContextPage() {
  const { t, go } = useApp();
  const [cs, setCs] = useState<ContextSettings | null>(null);
  const [st, setSt] = useState<ContextState | null>(null);
  const [ps, setPs] = useState<ProactiveSettings | null>(null);
  const [excluded, setExcluded] = useState("");
  const [gaming, setGaming] = useState(false);
  const [apps, setApps] = useState("libreoffice, code");
  const [confirmEach, setConfirmEach] = useState(true);
  const [session, setSession] = useState<string | null>(null);
  const [kind, setKind] = useState("key"); const [val, setVal] = useState("ctrl+c");
  const [msg, setMsg] = useState<string | null>(null);
  const a = useAction();
  const refresh = useCallback(async () => { setSt(await call<ContextState>("context_state")); }, []);
  useEffect(() => { void call<ContextSettings>("context_get").then((s) => { setCs(s); setExcluded(s.excluded_apps.join("\n")); }); void call<ProactiveSettings>("proactive_get").then(setPs); void refresh().catch(() => {}); const i = setInterval(() => void refresh().catch(() => {}), 4000); return () => clearInterval(i); }, [refresh]);
  if (!cs || !ps) return <PageShell title={t("ctx.title")}><p className="text-sm text-slate-500">…</p></PageShell>;
  const saveCtx = (next: ContextSettings) => a.run(async () => { setCs(await call<ContextSettings>("context_set", { settings: next })); await refresh(); });
  const savePro = (next: ProactiveSettings) => a.run(async () => setPs(await call<ProactiveSettings>("proactive_set", { settings: next })));
  const action = () => {
    const v = kind === "key" ? { type: "key", combo: val } : kind === "type" ? { type: "type_text", text: val } : kind === "click" ? { type: "click", button: "left", double: false } : kind === "scroll" ? { type: "scroll", dx: 0, dy: Number(val) || 3 } : { type: "move_mouse", x: Number(val.split(",")[0]), y: Number(val.split(",")[1]) };
    return a.run(async () => { await call("automation_perform", { sessionId: session, action: v }); setMsg("Done."); });
  };
  return (
    <PageShell title={t("ctx.title")} hint="Opt-in. When off, AYO never looks at which window you are using.">
      <Card className="space-y-3">
        <label className="flex gap-3 items-start"><input type="checkbox" className="mt-1" checked={cs.enabled} onChange={(e) => void saveCtx({ ...cs, enabled: e.target.checked })} /><span className="text-sm">{t("ctx.enable")}</span></label>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={cs.paused} onChange={(e) => void (async () => { await call("context_pause", { paused: e.target.checked }); await saveCtx({ ...cs, paused: e.target.checked }); })()} /><span className="text-sm">{t("ctx.pause")}</span></label>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={cs.use_window_titles} onChange={(e) => void saveCtx({ ...cs, use_window_titles: e.target.checked })} /><span className="text-sm">{t("ctx.titles")}</span></label>
        <div className="grid sm:grid-cols-2 gap-3">
          <div><span className="label">{t("ctx.current")}</span><p className="text-sm">{st?.current ? t(`act.${st.current}` as "act.general") : "—"}{st?.manual ? " (manual)" : ""}</p><p className="text-xs text-slate-500 mt-1">{st?.live_detection ? st.note : t("ctx.wayland")}</p></div>
          <div><label className="label" htmlFor="man">{t("ctx.manual")}</label>
            <select id="man" className="input" value={st?.manual ?? ""} onChange={(e) => void a.run(async () => { await call("context_set_manual", { activity: e.target.value || null }); await refresh(); })}><option value="">{t("ctx.auto")}</option>{ACTS.map((x) => <option key={x} value={x}>{t(`act.${x}` as "act.general")}</option>)}</select></div>
        </div>
        <div className="grid sm:grid-cols-2 gap-2">{ACTS.filter((x) => x !== "general").map((x) => <label key={x} className="text-sm flex items-center gap-2"><span className="flex-1">{t(`act.${x}` as "act.general")}</span>
          <select className="input !w-auto" value={cs.rules[x]} onChange={(e) => void saveCtx({ ...cs, rules: { ...cs.rules, [x]: e.target.value as "suggest" } })}><option value="auto_open">Open automatically</option><option value="suggest">Suggest first</option><option value="never">Never</option></select></label>)}</div>
        <div><label className="label" htmlFor="excl">{t("ctx.excluded")}</label><textarea id="excl" className="input font-mono text-xs" rows={3} dir="ltr" value={excluded} onChange={(e) => setExcluded(e.target.value)} onBlur={() => void saveCtx({ ...cs, excluded_apps: excluded.split("\n").map((s) => s.trim()).filter(Boolean) })} /></div>
        {st && st.history.length > 0 && <details className="text-xs text-slate-500"><summary className="cursor-pointer">Recent activity ({st.history.length})</summary><ul className="mt-1 space-y-0.5">{st.history.slice(-10).reverse().map((h, i) => <li key={i}>{fmtTime(h.at)} — {t(`act.${h.activity}` as "act.general")}</li>)}</ul></details>}
        <ErrorLine error={a.error} />
      </Card>
      <Card className="space-y-3">
        <h2 className="text-sm font-semibold">{t("ctx.proactive")}</h2>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={ps.enabled} onChange={(e) => void savePro({ ...ps, enabled: e.target.checked, tz_offset_secs: tzOffsetSecs() })} /><span className="text-sm">Offer help (task reminders, repeated errors). Local only; no AI request unless you accept.</span></label>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={ps.notify_tasks} onChange={(e) => void savePro({ ...ps, notify_tasks: e.target.checked })} /><span className="text-sm">Overdue / due-soon task nudges</span></label>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={ps.notify_problems} onChange={(e) => void savePro({ ...ps, notify_problems: e.target.checked })} /><span className="text-sm">“Do you need help?” after repeated errors</span></label>
        <div className="flex gap-2 items-center text-sm"><span>{t("ctx.quiet")}:</span><input type="time" className="input !w-auto" value={hm(ps.quiet_start_min)} onChange={(e) => void savePro({ ...ps, quiet_start_min: toMin(e.target.value), tz_offset_secs: tzOffsetSecs() })} /><span>→</span><input type="time" className="input !w-auto" value={hm(ps.quiet_end_min)} onChange={(e) => void savePro({ ...ps, quiet_end_min: toMin(e.target.value), tz_offset_secs: tzOffsetSecs() })} /></div>
        <label className="flex gap-3 items-center"><input type="checkbox" checked={gaming} onChange={(e) => { setGaming(e.target.checked); void call("set_gaming_mode", { on: e.target.checked }); }} /><span className="text-sm">{t("ctx.gaming")}</span></label>
      </Card>
      <Card className="space-y-3">
        <div className="flex justify-between items-center"><h2 className="text-sm font-semibold">Mouse &amp; keyboard automation</h2><button className="btn-danger" onClick={() => void a.run(async () => { const n = await call<number>("emergency_stop"); setSession(null); setMsg(`Stopped ${n} session(s). Input is blocked until you re-enable it.`); })}>⛔ {t("ctx.stop")}</button></div>
        <p className="text-xs text-slate-500">Input goes only to the applications you list, asks before each action, never types secrets, and needs ydotool plus an X11 session (Wayland does not let AYO verify the focused app).</p>
        <div className="flex gap-2"><input className="input" dir="ltr" value={apps} onChange={(e) => setApps(e.target.value)} aria-label="Applications that may receive input" />
          <label className="text-sm flex gap-2 items-center whitespace-nowrap"><input type="checkbox" checked={confirmEach} onChange={(e) => setConfirmEach(e.target.checked)} />Ask each time</label>
          {!session ? <button className="btn-primary" onClick={() => void a.run(async () => { await call("automation_reset"); setSession(await call<string>("automation_start", { apps: apps.split(",").map((s) => s.trim()).filter(Boolean), confirmEach })); })}>Start session</button>
            : <button className="btn-ghost" onClick={() => setSession(null)}>End session</button>}</div>
        {session && <div className="flex gap-2"><select className="input !w-auto" value={kind} onChange={(e) => setKind(e.target.value)}><option value="key">Key combo</option><option value="type">Type text</option><option value="click">Click</option><option value="scroll">Scroll</option><option value="move">Move pointer (x,y)</option></select>
          <input className="input" dir="ltr" value={val} onChange={(e) => setVal(e.target.value)} disabled={kind === "click"} aria-label="Value" /><button className="btn-primary" onClick={() => void action()}>{t("common.run")}</button></div>}
        {msg && <p className="text-xs text-emerald-400" role="status">{msg}</p>}
        <button className="text-xs text-slate-500 underline" onClick={() => go("settings")}>Settings</button>
      </Card>
    </PageShell>
  );
}
