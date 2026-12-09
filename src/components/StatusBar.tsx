import { useApp } from "../hooks/useApp";

const dot: Record<string, string> = { ok: "bg-emerald-400", error: "bg-red-400", testing: "bg-amber-400 animate-pulse", nokey: "bg-slate-500", unknown: "bg-slate-500" };

export function StatusBar() {
  const { status, connection, testConnection, go } = useApp();
  return (
    <footer className="flex items-center gap-4 px-4 h-8 text-xs text-slate-400 bg-ink-900 border-t border-ink-700 select-none">
      <button className="flex items-center gap-1.5 hover:text-slate-200" title={connection.detail} onClick={() => (status?.has_api_key ? void testConnection() : go("settings"))}>
        <span className={`w-2 h-2 rounded-full ${dot[connection.state]}`} />
        {connection.state === "ok" ? "Connected" : connection.state === "nokey" ? "No API key" : connection.state === "testing" ? "Checking…" : connection.state === "error" ? "Offline / error" : "Not checked"}
        {connection.state === "ok" && <bdi className="text-slate-500 ltr-iso">· {connection.detail}</bdi>}
      </button>
      <bdi className="truncate ltr-iso" title="Model">{status?.model ?? "—"}</bdi>
      <span className="ms-auto flex items-center gap-4">
        <span title="Memory is stored locally in SQLite">Memory: local</span>
        {status?.incognito && <span className="chip border-violet-400/50 text-violet-300 bg-violet-500/10">Incognito</span>}
        {status && <span title={status.desktop.notes.join("\n")}>{status.desktop.desktop_env} · {status.desktop.session_type}</span>}
      </span>
    </footer>
  );
}
