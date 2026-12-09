import { useCallback, useEffect, useState } from "react";
import { call, errorText } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import type { Category, Memory } from "../types/api";

const CATS: { id: Category; label: string; hint: string }[] = [
  { id: "core", label: "Core", hint: "Long-term preferences" },
  { id: "recent", label: "Recent", hint: "Recently discussed" },
  { id: "active", label: "Active now", hint: "Current projects" },
  { id: "archive", label: "Archive", hint: "Older" },
];

export function MemoryPage() {
  const { status } = useApp();
  const [items, setItems] = useState<Memory[]>([]);
  const [query, setQuery] = useState("");
  const [content, setContent] = useState("");
  const [cat, setCat] = useState<Category>("core");
  const [error, setError] = useState<string | null>(null);
  const [needsConfirm, setNeedsConfirm] = useState(false);

  const load = useCallback(async () => {
    try {
      setItems(query.trim() ? await call<Memory[]>("memory_search", { query }) : await call<Memory[]>("memory_list", { category: null }));
      setError(null);
    } catch (e) { setError(errorText(e)); }
  }, [query]);
  useEffect(() => { void load(); }, [load]);

  const add = async (confirmed: boolean) => {
    try {
      await call("memory_save", { content, category: cat, tags: [], confirmed });
      setContent(""); setNeedsConfirm(false); setError(null); await load();
    } catch (e) {
      const m = errorText(e);
      if (/sensitive/i.test(m) && !confirmed) setNeedsConfirm(true); else { setError(m); setNeedsConfirm(false); }
    }
  };
  const act = async (fn: () => Promise<unknown>) => { try { await fn(); await load(); } catch (e) { setError(errorText(e)); } };

  return (
    <div className="h-full overflow-y-auto px-6 py-5">
      <h1 className="text-lg font-semibold text-slate-100">Memory</h1>
      <p className="text-sm text-slate-500 mt-1">Stored only in a local database. Core memories are shared with the model in every chat unless you turn memory off in Settings.</p>

      <div className="card p-4 mt-4">
        <label className="label" htmlFor="mem">Remember something</label>
        <textarea id="mem" className="input" rows={2} value={content} onChange={(e) => { setContent(e.target.value); setNeedsConfirm(false); }} placeholder="e.g. I prefer metric units and concise answers" disabled={status?.incognito} />
        <div className="mt-2 flex flex-wrap gap-2 items-center">
          <select className="input !w-auto" value={cat} onChange={(e) => setCat(e.target.value as Category)} aria-label="Category">
            {CATS.map((c) => <option key={c.id} value={c.id}>{c.label}</option>)}
          </select>
          <button className="btn-primary" disabled={!content.trim() || status?.incognito} onClick={() => void add(false)}>Save memory</button>
          {status?.incognito && <span className="text-xs text-violet-300">Incognito: new memories are disabled.</span>}
        </div>
        {needsConfirm && (
          <div className="mt-3 rounded-lg border border-amber-400/40 bg-amber-500/10 p-3 text-sm" role="alert">
            This looks sensitive (credentials, financial or health information). Sensitive memories are never added to chats automatically. Store it anyway?
            <div className="mt-2 flex gap-2"><button className="btn-danger" onClick={() => void add(true)}>Store anyway</button><button className="btn-ghost" onClick={() => setNeedsConfirm(false)}>Cancel</button></div>
          </div>
        )}
        {error && <p className="mt-2 text-xs text-red-300" role="alert">{error}</p>}
      </div>

      <input className="input mt-5" placeholder="Search memories…" aria-label="Search memories" value={query} onChange={(e) => setQuery(e.target.value)} />
      {CATS.map((c) => {
        const group = items.filter((m) => m.category === c.id);
        if (group.length === 0) return null;
        return (
          <section key={c.id} className="mt-5">
            <h2 className="text-xs uppercase tracking-wide text-slate-500 mb-2">{c.label} <span className="normal-case text-slate-600">· {c.hint}</span></h2>
            <ul className="space-y-2">
              {group.map((m) => (
                <li key={m.id} className="card px-4 py-3 flex gap-3 items-start">
                  <div className="flex-1 min-w-0">
                    <p className="text-sm whitespace-pre-wrap break-words">{m.content}</p>
                    <p className="mt-1 text-[11px] text-slate-600">{new Date(m.updated_at * 1000).toLocaleDateString()}{m.sensitive && <span className="ml-2 text-amber-400">sensitive · not auto-shared</span>}</p>
                  </div>
                  <select className="input !w-auto !py-1 text-xs" value={m.category} aria-label="Move to category" onChange={(e) => void act(() => call("memory_update", { id: m.id, category: e.target.value }))}>
                    {CATS.map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
                  </select>
                  <button className="text-slate-600 hover:text-red-400 px-1" aria-label="Delete memory" onClick={() => void act(() => call("memory_delete", { id: m.id }))}>✕</button>
                </li>
              ))}
            </ul>
          </section>
        );
      })}
      {items.length === 0 && !error && <p className="mt-6 text-sm text-slate-600">{query ? "No matching memories." : "No memories yet."}</p>}
    </div>
  );
}
