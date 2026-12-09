import { useEffect, useState } from "react";
import { call } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { BidiText, Card, ErrorLine, PageShell, useAction } from "../components/ui";
import { textDir } from "../i18n";
import type { HistoryItem, TranslateOutput } from "../types/api";

type L = "auto" | "ar" | "en";
export function TranslatePage() {
  const { t, lang } = useApp();
  const [src, setSrc] = useState<L>("auto");
  const [dst, setDst] = useState<L>("auto");
  const [domain, setDomain] = useState("general");
  const [text, setText] = useState("");
  const [out, setOut] = useState<TranslateOutput | null>(null);
  const [extra, setExtra] = useState<{ label: string; text: string } | null>(null);
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [copied, setCopied] = useState(false);
  const a = useAction();
  const loadHistory = () => call<HistoryItem[]>("translation_history").then(setHistory).catch(() => {});
  useEffect(() => { void loadHistory(); }, []);

  const translate = () => a.run(async () => {
    setExtra(null);
    const r = await call<TranslateOutput>("translate_text", { text, src: src === "auto" ? null : src, dst: dst === "auto" ? null : dst, domain });
    setOut(r); void loadHistory();
  });
  const assist = (action: "explain" | "rewrite" | "summarize" | "grammar", label: string) => a.run(async () => {
    const target = out?.result && action !== "grammar" ? out.result : text;
    const replyLang = action === "rewrite" || action === "grammar" ? (textDir(target) === "rtl" ? "ar" : "en") : lang;
    setExtra({ label, text: await call<string>("text_assist", { action, text: target, replyLang, domain }) });
  });
  const swap = () => { if (out) { setText(out.result); setSrc(out.dst); setDst(out.src); setOut(null); } else { setSrc(dst === "auto" ? "auto" : dst); setDst(src === "auto" ? "auto" : src); } };
  const copy = async (s: string) => { await navigator.clipboard?.writeText(s); setCopied(true); setTimeout(() => setCopied(false), 1200); };
  const paste = async () => { try { setText(await navigator.clipboard.readText()); } catch { a.setError("Clipboard access was denied by the system."); } };
  const langs = (v: L, set: (x: L) => void, label: string) => (
    <label className="flex-1"><span className="label">{label}</span>
      <select className="input" value={v} onChange={(e) => set(e.target.value as L)}><option value="auto">{t("tr.auto")}</option><option value="ar">{t("tr.arabic")}</option><option value="en">{t("tr.english")}</option></select></label>
  );
  return (
    <PageShell title={t("tr.title")}>
      <Card className="space-y-3">
        <div className="flex gap-2 items-end">
          {langs(src, setSrc, t("tr.from"))}
          <button className="btn-ghost" onClick={swap} title={t("tr.swap")} aria-label={t("tr.swap")}>⇄</button>
          {langs(dst, setDst, t("tr.to"))}
          <label><span className="label">&nbsp;</span>
            <select className="input" value={domain} onChange={(e) => setDomain(e.target.value)} aria-label="Domain"><option value="general">{t("tr.domain.general")}</option><option value="medical">{t("tr.domain.medical")}</option><option value="technical">{t("tr.domain.technical")}</option></select></label>
        </div>
        <textarea className="input" rows={5} dir="auto" value={text} onChange={(e) => setText(e.target.value)} placeholder={t("tr.input")} aria-label={t("tr.input")} />
        <div className="flex flex-wrap gap-2">
          <button className="btn-primary" disabled={!text.trim() || a.busy} onClick={() => void translate()}>{t("tr.translate")}</button>
          <button className="btn-ghost" onClick={() => void paste()}>{t("tr.clipboard")}</button>
          <button className="btn-ghost" disabled={!text.trim() || a.busy} onClick={() => void assist("explain", t("tr.explain"))}>{t("tr.explain")}</button>
          <button className="btn-ghost" disabled={!text.trim() || a.busy} onClick={() => void assist("rewrite", t("tr.rewrite"))}>{t("tr.rewrite")}</button>
          <button className="btn-ghost" disabled={!text.trim() || a.busy} onClick={() => void assist("summarize", t("tr.summarize"))}>{t("tr.summarize")}</button>
          <button className="btn-ghost" disabled={!text.trim() || a.busy} onClick={() => void assist("grammar", t("tr.grammar"))}>{t("tr.grammar")}</button>
        </div>
        <ErrorLine error={a.error} />
      </Card>
      {out && (
        <Card>
          <div className="flex justify-between items-center mb-2"><h2 className="text-sm font-semibold">{t("tr.result")} <span className="text-xs text-slate-500">({out.src} → {out.dst}{out.detected ? ", auto" : ""})</span></h2>
            <button className="btn-ghost" onClick={() => void copy(out.result)}>{copied ? t("common.copied") : t("common.copy")}</button></div>
          <BidiText text={out.result} />
          {out.warnings.length > 0 && <div className="mt-3 text-xs text-amber-300" role="alert"><b>{t("tr.warnings")}:</b> {out.warnings.join(" ")}</div>}
        </Card>
      )}
      {extra && <Card><h2 className="text-sm font-semibold mb-2">{extra.label}</h2><BidiText text={extra.text} /></Card>}
      <Card>
        <div className="flex justify-between items-center mb-2"><h2 className="text-sm font-semibold">{t("tr.history")}</h2>
          {history.length > 0 && <button className="btn-ghost" onClick={() => void call("translation_clear").then(loadHistory)}>{t("tr.clear")}</button>}</div>
        <ul className="space-y-2 max-h-72 overflow-y-auto">
          {history.map((h) => (
            <li key={h.id} className="text-sm border-b border-ink-700 pb-2"><BidiText text={h.source} className="text-slate-400" /><BidiText text={h.result} />
              <div className="mt-1 flex gap-3 text-[11px] text-slate-600"><span>{h.src_lang} → {h.dst_lang} · {h.domain}</span><button className="hover:text-accent" onClick={() => void copy(h.result)}>{t("common.copy")}</button></div></li>
          ))}
          {history.length === 0 && <li className="text-xs text-slate-600">{t("ws.noItems")}</li>}
        </ul>
      </Card>
    </PageShell>
  );
}
