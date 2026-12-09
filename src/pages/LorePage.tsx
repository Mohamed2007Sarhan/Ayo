import { useCallback, useEffect, useMemo, useState } from "react";
import { call } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { BidiText, Card, ErrorLine, PageShell, useAction } from "../components/ui";
import type { LoreDetail, LoreNode, LoreRelation } from "../types/api";

const COLORS: Record<string, string> = { person: "#f472b6", place: "#34d399", project: "#fbbf24", tool: "#60a5fa", organisation: "#c084fc", concept: "#22d3ee" };

/** Deterministic circular layout of the REAL stored nodes (no decoration, no demo data). */
export function layout(nodes: { id: string }[], w: number, h: number): Record<string, { x: number; y: number }> {
  const out: Record<string, { x: number; y: number }> = {};
  const r = Math.min(w, h) / 2 - 60;
  nodes.forEach((n, i) => { const a = (2 * Math.PI * i) / Math.max(nodes.length, 1) - Math.PI / 2; out[n.id] = nodes.length === 1 ? { x: w / 2, y: h / 2 } : { x: w / 2 + r * Math.cos(a), y: h / 2 + r * Math.sin(a) }; });
  return out;
}

export function LorePage() {
  const { t } = useApp();
  const [graph, setGraph] = useState<{ nodes: LoreNode[]; edges: LoreRelation[] }>({ nodes: [], edges: [] });
  const [sel, setSel] = useState<LoreDetail | null>(null);
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<string[] | null>(null);
  const [nm, setNm] = useState(""); const [kind, setKind] = useState("concept");
  const [fact, setFact] = useState(""); const [relTo, setRelTo] = useState(""); const [rel, setRel] = useState("");
  const [text, setText] = useState("");
  const a = useAction();
  const W = 640, H = 420;
  const load = useCallback(() => call<typeof graph>("lore_graph").then(setGraph).catch(() => {}), []);
  useEffect(() => { void load(); }, [load]);
  const pos = useMemo(() => layout(graph.nodes, W, H), [graph.nodes]);
  const open = (id: string) => a.run(async () => setSel(await call<LoreDetail | null>("lore_entity", { id })));
  const reopen = async (id: string) => { await load(); await open(id); };
  const search = (v: string) => { setQ(v); if (!v.trim()) setHits(null); else void call<{ id: string }[]>("lore_search", { query: v }).then((r) => setHits(r.map((x) => x.id))).catch(() => {}); };
  const name = (id: string) => graph.nodes.find((n) => n.id === id)?.name ?? "?";
  return (
    <PageShell title={t("lore.title")} hint={t("lore.hint")}>
      <div className="grid md:grid-cols-[1fr_20rem] gap-4">
        <Card className="space-y-2">
          <input className="input" placeholder={t("common.search")} aria-label={t("common.search")} value={q} onChange={(e) => search(e.target.value)} />
          {graph.nodes.length === 0 ? <p className="text-sm text-slate-500 py-16 text-center">{t("lore.empty")}</p> : (
            <svg viewBox={`0 0 ${W} ${H}`} className="w-full h-auto rounded-lg bg-ink-950" role="img" aria-label={t("lore.title")} style={{ direction: "ltr" }}>
              {graph.edges.map((e) => pos[e.src] && pos[e.dst] && (
                <g key={e.id}><line x1={pos[e.src].x} y1={pos[e.src].y} x2={pos[e.dst].x} y2={pos[e.dst].y} stroke="#2f3745" strokeWidth="1.5" />
                  <text x={(pos[e.src].x + pos[e.dst].x) / 2} y={(pos[e.src].y + pos[e.dst].y) / 2} fontSize="9" fill="#64748b" textAnchor="middle">{e.relation}</text></g>))}
              {graph.nodes.map((n) => { const p = pos[n.id]; const dim = hits && !hits.includes(n.id); const active = sel?.entity.id === n.id;
                return (<g key={n.id} transform={`translate(${p.x},${p.y})`} opacity={dim ? 0.25 : 1} style={{ cursor: "pointer" }} tabIndex={0} role="button" aria-label={n.name}
                  onClick={() => void open(n.id)} onKeyDown={(e) => { if (e.key === "Enter") void open(n.id); }}>
                  <circle r={10 + Math.min(n.fact_count, 8)} fill={COLORS[n.kind] ?? "#22d3ee"} fillOpacity="0.25" stroke={COLORS[n.kind] ?? "#22d3ee"} strokeWidth={active ? 3 : 1.5} />
                  <text y={26 + Math.min(n.fact_count, 8)} fontSize="11" fill="#cbd5e1" textAnchor="middle">{n.name.length > 18 ? n.name.slice(0, 17) + "…" : n.name}</text></g>); })}
            </svg>)}
          <div className="flex gap-2 pt-1"><input className="input" dir="auto" placeholder={t("lore.name")} aria-label={t("lore.name")} value={nm} onChange={(e) => setNm(e.target.value)} />
            <input className="input !w-32" placeholder={t("lore.kind")} aria-label={t("lore.kind")} value={kind} onChange={(e) => setKind(e.target.value)} />
            <button className="btn-primary" disabled={!nm.trim() || a.busy} onClick={() => void a.run(async () => { await call("lore_upsert", { id: null, name: nm, kind, description: "" }); setNm(""); await load(); })}>{t("lore.addEntity")}</button></div>
          <textarea className="input" rows={3} dir="auto" placeholder={t("lore.extract.ph")} aria-label={t("lore.extract")} value={text} onChange={(e) => setText(e.target.value)} />
          <button className="btn-ghost" disabled={!text.trim() || a.busy} onClick={() => void a.run(async () => { await call("lore_extract", { text, source: "pasted text" }); setText(""); await load(); })}>{t("lore.extract")}</button>
          <ErrorLine error={a.error} />
        </Card>
        <Card className="space-y-3 text-sm">
          {!sel ? <p className="text-slate-600">{t("ws.noItems")}</p> : (
            <>
              <div className="flex justify-between"><h2 className="font-semibold" dir="auto">{sel.entity.name} <span className="text-xs text-slate-500">· {sel.entity.kind}</span></h2>
                <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => void a.run(async () => { await call("lore_delete", { kind: "entity", id: sel.entity.id }); setSel(null); await load(); })}>✕</button></div>
              {sel.entity.description && <BidiText text={sel.entity.description} className="text-slate-400" />}
              <h3 className="text-xs uppercase text-slate-500">{t("lore.facts")}</h3>
              <ul className="space-y-1.5">{sel.facts.map((f) => <li key={f.id} className="flex gap-2"><div className="flex-1"><BidiText text={f.text} /><span className="text-[11px] text-slate-600">{t("lore.source")}: {f.source ?? "—"}{f.memory_id ? " · memory" : ""}</span></div>
                <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => void call("lore_delete", { kind: "fact", id: f.id }).then(() => reopen(sel.entity.id))}>✕</button></li>)}</ul>
              <div className="flex gap-2"><input className="input" dir="auto" value={fact} onChange={(e) => setFact(e.target.value)} aria-label={t("lore.facts")} />
                <button className="btn-ghost" disabled={!fact.trim()} onClick={() => void a.run(async () => { await call("lore_add_fact", { entityId: sel.entity.id, text: fact, source: null, memoryId: null }); setFact(""); await reopen(sel.entity.id); })}>{t("common.add")}</button></div>
              <h3 className="text-xs uppercase text-slate-500">{t("lore.relations")}</h3>
              <ul className="space-y-1">{sel.relations.map((r) => <li key={r.id} className="flex gap-2 text-xs"><span className="flex-1" dir="auto">{name(r.src)} — {r.relation} → {name(r.dst)}</span>
                <button className="text-slate-600 hover:text-red-400" aria-label={t("common.delete")} onClick={() => void call("lore_delete", { kind: "relation", id: r.id }).then(() => reopen(sel.entity.id))}>✕</button></li>)}</ul>
              <div className="flex gap-2"><select className="input" value={relTo} onChange={(e) => setRelTo(e.target.value)} aria-label={t("lore.name")}><option value="">—</option>{graph.nodes.filter((n) => n.id !== sel.entity.id).map((n) => <option key={n.id} value={n.id}>{n.name}</option>)}</select>
                <input className="input" dir="auto" placeholder={t("lore.relations")} value={rel} onChange={(e) => setRel(e.target.value)} />
                <button className="btn-ghost" disabled={!relTo || !rel.trim()} onClick={() => void a.run(async () => { await call("lore_add_relation", { src: sel.entity.id, dst: relTo, relation: rel }); setRel(""); await reopen(sel.entity.id); })}>{t("common.add")}</button></div>
            </>)}
        </Card>
      </div>
    </PageShell>
  );
}
