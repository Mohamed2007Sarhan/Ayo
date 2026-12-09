import { useEffect, useState, type ReactNode } from "react";
import { call, errorText } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import type { Settings } from "../types/api";

function Section({ title, children, hint }: { title: string; children: ReactNode; hint?: string }) {
  return (
    <section className="card p-5">
      <h2 className="text-sm font-semibold text-slate-100">{title}</h2>
      {hint && <p className="text-xs text-slate-500 mt-0.5">{hint}</p>}
      <div className="mt-4 space-y-4">{children}</div>
    </section>
  );
}
function Toggle({ label, checked, onChange, hint }: { label: string; checked: boolean; onChange: (v: boolean) => void; hint?: string }) {
  return (
    <label className="flex items-start gap-3 cursor-pointer">
      <input type="checkbox" className="mt-1 accent-[rgb(var(--accent))]" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span><span className="text-sm">{label}</span>{hint && <span className="block text-xs text-slate-500">{hint}</span>}</span>
    </label>
  );
}
function Num({ label, value, onChange, min, max, step }: { label: string; value: number; onChange: (v: number) => void; min: number; max: number; step: number }) {
  return (
    <div>
      <label className="label">{label}</label>
      <input className="input" type="number" min={min} max={max} step={step} value={value} onChange={(e) => onChange(e.target.value === "" ? NaN : Number(e.target.value))} />
    </div>
  );
}

export function SettingsPage() {
  const { settings, status, saveSettings, refresh, connection, testConnection, setIncognito, t } = useApp();
  const [draft, setDraft] = useState<Settings | null>(null);
  const [key, setKey] = useState("");
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [wipe, setWipe] = useState("");
  const [folders, setFolders] = useState("");

  useEffect(() => { if (settings) { setDraft(settings); setFolders(settings.extra_allowed_folders.join("\n")); } }, [settings]);
  if (!draft || !status) return <div className="p-6 text-sm text-slate-500">Loading settings…</div>;
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft({ ...draft, [k]: v });
  const flash = (ok: boolean, text: string) => setMsg({ ok, text });
  const run = async (fn: () => Promise<unknown>, okText: string) => { try { await fn(); flash(true, okText); } catch (e) { flash(false, errorText(e)); } };

  const save = () => run(async () => {
    const extra = folders.split("\n").map((f) => f.trim()).filter(Boolean);
    await saveSettings({ ...draft, extra_allowed_folders: extra });
  }, "Settings saved.");

  const saveKey = () => run(async () => { await call("save_api_key", { key }); setKey(""); await refresh(); await testConnection(); }, "API key saved to the system keyring.");
  const clearKey = () => run(async () => { await call("clear_api_key"); await refresh(); }, "API key removed.");
  const doWipe = () => run(async () => { await call("wipe_data"); setWipe(""); }, "All conversations and memories were deleted.");
  const exportMem = () => run(async () => {
    const json = await call<string>("export_memories");
    const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
    const a = document.createElement("a"); a.href = url; a.download = "ayo-memories.json"; a.click(); URL.revokeObjectURL(url);
  }, "Memories exported.");
  const importMem = (file: File | undefined) => file && run(async () => {
    const r = await call<{ added: number; skipped_duplicates: number }>("import_memories", { json: await file.text() });
    flash(true, `Imported ${r.added} memories (${r.skipped_duplicates} duplicates skipped).`);
  }, "");

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-2xl mx-auto px-6 py-6 space-y-5">
        <div className="flex items-center justify-between sticky top-0 z-10 -mx-6 px-6 py-3 bg-ink-950/90 backdrop-blur border-b border-ink-800">
          <h1 className="text-lg font-semibold text-slate-100">Settings</h1>
          <div className="flex items-center gap-3">
            {msg && <span role="status" className={`text-xs ${msg.ok ? "text-emerald-400" : "text-red-300"}`}>{msg.text}</span>}
            <button className="btn-primary" onClick={() => void save()}>Save changes</button>
          </div>
        </div>

        <Section title="AI" hint="Cloud inference through the NVIDIA API. Your key is stored in the system keyring (or read from the NVIDIA_API_KEY environment variable) and never leaves the Rust backend.">
          <div>
            <label className="label" htmlFor="key">NVIDIA API key {status.has_api_key && <span className="ml-2 text-emerald-400">● configured</span>}</label>
            <div className="flex gap-2">
              <input id="key" className="input font-mono" type="password" autoComplete="off" spellCheck={false} placeholder={status.has_api_key ? "•••••••• (enter a new key to replace)" : "nvapi-…"} value={key} onChange={(e) => setKey(e.target.value)} />
              <button className="btn-primary" disabled={!key.trim()} onClick={() => void saveKey()}>Save key</button>
              {status.has_api_key && <button className="btn-ghost" onClick={() => void clearKey()}>Remove</button>}
            </div>
          </div>
          <div className="flex items-center gap-3">
            <button className="btn-ghost" disabled={!status.has_api_key || connection.state === "testing"} onClick={() => void testConnection()}>Test connection</button>
            <span className={`text-xs ${connection.state === "ok" ? "text-emerald-400" : connection.state === "error" ? "text-red-300" : "text-slate-500"}`}>{connection.state === "ok" ? `Connected · ${connection.detail}` : connection.detail}</span>
          </div>
          <div><label className="label">Model</label><input className="input font-mono" value={draft.model} onChange={(e) => set("model", e.target.value)} /></div>
          <div className="grid grid-cols-3 gap-3">
            <Num label="Temperature (0–2)" value={draft.temperature} onChange={(v) => set("temperature", v)} min={0} max={2} step={0.05} />
            <Num label="Top P (0–1)" value={draft.top_p} onChange={(v) => set("top_p", v)} min={0.01} max={1} step={0.01} />
            <Num label="Max output tokens" value={draft.max_tokens} onChange={(v) => set("max_tokens", v)} min={1} max={32768} step={256} />
          </div>
          <Toggle label="Thinking mode" checked={draft.enable_thinking} onChange={(v) => set("enable_thinking", v)} hint="Lets the model reason before answering. Slower, usually better on hard questions." />
          <Toggle label="Stream responses" checked={draft.stream} onChange={(v) => set("stream", v)} hint="Show the answer as it is written." />
        </Section>

        <Section title="Personality" hint="Changes tone only. It never changes what the assistant or the agent is allowed to do.">
          <select className="input" value={draft.personality} onChange={(e) => set("personality", e.target.value as Settings["personality"])} aria-label="Personality">
            <option value="chill_smart">Chill Smart: calm, concise, professional</option>
            <option value="excited_inventor">Excited Inventor: curious and idea-driven</option>
            <option value="lazy_sleepy">Lazy Sleepy: relaxed and low-energy</option>
            <option value="custom">Custom</option>
          </select>
          {draft.personality === "custom" && <textarea className="input" rows={4} maxLength={4000} placeholder="Describe how the assistant should talk…" value={draft.custom_prompt} onChange={(e) => set("custom_prompt", e.target.value)} />}
        </Section>

        <Section title="Privacy" hint="Everything is stored locally in ~/.local/share/ayo. Nothing is sent anywhere except your messages to the AI provider you configured.">
          <Toggle label="Incognito mode" checked={status.incognito} onChange={(v) => void run(() => setIncognito(v), v ? "Incognito on." : "Incognito off.")} hint="Doesn't save new conversations or memories. Existing data is kept. Resets when the app restarts." />
          <Toggle label="Use memory in chats" checked={draft.use_memory} onChange={(v) => set("use_memory", v)} hint="Shares your core memories and relevant notes with the model. Sensitive memories are never shared automatically." />
          <div className="flex flex-wrap gap-2">
            <button className="btn-ghost" onClick={() => void exportMem()}>Export memories</button>
            <label className="btn-ghost cursor-pointer">Import memories<input type="file" accept="application/json" className="hidden" onChange={(e) => { void importMem(e.target.files?.[0]); e.target.value = ""; }} /></label>
          </div>
          <div className="rounded-lg border border-red-400/30 p-3">
            <p className="text-sm text-red-300">Delete all conversations and memories</p>
            <p className="text-xs text-slate-500 mt-0.5">This cannot be undone. Type DELETE to confirm.</p>
            <div className="flex gap-2 mt-2"><input className="input" value={wipe} onChange={(e) => setWipe(e.target.value)} aria-label="Type DELETE to confirm" /><button className="btn-danger" disabled={wipe !== "DELETE"} onClick={() => void doWipe()}>Delete everything</button></div>
          </div>
        </Section>

        <Section title="Agent" hint="The agent can only touch Desktop, Documents, Downloads, Pictures, Videos, Music and Projects in your home folder, plus anything you add here. SSH keys, browser profiles and AYO's own data are always off-limits.">
          <Toggle label="Ask before every change" checked={draft.confirm_all_writes} onChange={(v) => set("confirm_all_writes", v)} hint="Off: only deleting and overwriting need approval. On: creating, copying and moving do too." />
          <div><label className="label">Additional allowed folders (absolute paths, one per line)</label><textarea className="input font-mono" rows={3} value={folders} onChange={(e) => setFolders(e.target.value)} placeholder="/home/you/Code" /></div>
        </Section>

        <Section title="Appearance">
          <div><label className="label" htmlFor="lang">{t("set.language")}</label><select id="lang" className="input" value={draft.language} onChange={(e) => set("language", e.target.value as Settings["language"])}><option value="system">{t("set.language.system")}</option><option value="en">English</option><option value="ar">العربية</option></select></div>
          <div className="grid grid-cols-2 gap-3">
            <div><label className="label">Accent colour</label><input type="color" className="h-9 w-full bg-ink-900 border border-ink-600 rounded-lg" value={draft.accent} onChange={(e) => set("accent", e.target.value)} /></div>
            <Num label="Font size (12–22 px)" value={draft.font_size} onChange={(v) => set("font_size", v)} min={12} max={22} step={1} />
          </div>
        </Section>

        <Section title="System">
          <dl className="text-sm grid grid-cols-[9rem_1fr] gap-y-1">
            <dt className="text-slate-500">Desktop</dt><dd>{status.desktop.desktop_env}</dd>
            <dt className="text-slate-500">Session</dt><dd>{status.desktop.session_type}</dd>
          </dl>
          {status.desktop.notes.length > 0 && <ul className="text-xs text-amber-300/90 list-disc pl-5 space-y-1">{status.desktop.notes.map((n) => <li key={n}>{n}</li>)}</ul>}
        </Section>
      </div>
    </div>
  );
}
