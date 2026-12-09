import { AppProvider, useApp, type Page } from "../hooks/useApp";
import { StatusBar } from "../components/StatusBar";
import { ChatPage } from "../pages/ChatPage";
import { AgentPage } from "../pages/AgentPage";
import { MemoryPage } from "../pages/MemoryPage";
import { SettingsPage } from "../pages/SettingsPage";
import { TranslatePage } from "../pages/TranslatePage";
import { WorkspacePage } from "../pages/WorkspacePage";
import { LorePage } from "../pages/LorePage";
import { UsualPage } from "../pages/UsualPage";
import { FilesPage } from "../pages/FilesPage";
import { ContextPage } from "../pages/ContextPage";
import { IntegrationsPage } from "../pages/IntegrationsPage";
import { GlobalOverlays } from "../components/GlobalOverlays";
import { isDesktop, NOT_DESKTOP_MESSAGE } from "../lib/tauri";

const NAV: { id: Page; icon: string }[] = [
  { id: "chat", icon: "M4 5h16v11H8l-4 4V5z" },
  { id: "agent", icon: "M12 2l2.4 6.6L21 11l-6.6 2.4L12 20l-2.4-6.6L3 11l6.6-2.4L12 2z" },
  { id: "translate", icon: "M4 5h8M8 3v2m-3 9c2-1 4-4 5-9M6 9c1 2 3 4 6 5m3 5l4-9 4 9m-6.5-2.5h5" },
  { id: "workspace", icon: "M5 4h14v16H5zM9 9h6M9 13h6" },
  { id: "memory", icon: "M12 3c4.4 0 8 1.8 8 4v10c0 2.2-3.6 4-8 4s-8-1.8-8-4V7c0-2.2 3.6-4 8-4zm-8 4c0 2.2 3.6 4 8 4s8-1.8 8-4" },
  { id: "lore", icon: "M6 6a2 2 0 100 .01M18 8a2 2 0 100 .01M12 18a2 2 0 100 .01M7.5 7l9 1m-9.5.5l4 8m6-7l-4 7" },
  { id: "usual", icon: "M5 12l4 4 10-10" },
  { id: "files", icon: "M4 6h6l2 2h8v10H4z" },
  { id: "context", icon: "M12 5c5 0 9 7 9 7s-4 7-9 7-9-7-9-7 4-7 9-7zm0 4a3 3 0 100 6 3 3 0 000-6z" },
  { id: "integrations", icon: "M9 7V3m6 4V3M7 11h10v3a5 5 0 01-10 0v-3zm5 8v2" },
  { id: "settings", icon: "M12 8a4 4 0 100 8 4 4 0 000-8zm8 4l-2 .6-.5 1.2 1 1.8-1.4 1.4-1.8-1-1.2.5L13.4 20h-2.8l-.6-2-1.2-.5-1.8 1L5.6 17l1-1.8-.5-1.2L4 12.4V9.6l2-.6.5-1.2-1-1.8L6.9 4.6l1.8 1 1.2-.5L10.6 3h2.8l.6 2 1.2.5 1.8-1 1.4 1.4-1 1.8.5 1.2 2 .6z" },
];

function Shell() {
  const { page, go, status, loadError, t } = useApp();
  return (
    <div className="h-full flex flex-col bg-ink-950">
      <div className="flex-1 flex min-h-0">
        <nav className="w-[72px] shrink-0 bg-ink-900 border-e border-ink-700 flex flex-col items-center py-3 gap-0.5 overflow-y-auto" aria-label="Main">
          <div className="w-9 h-9 mb-3 rounded-xl grid place-items-center font-bold text-ink-950 bg-accent">A</div>
          {NAV.map((n) => (
            <button key={n.id} onClick={() => go(n.id)} aria-current={page === n.id ? "page" : undefined} title={t(`nav.${n.id}` as "nav.chat")}
              className={`w-14 py-2 rounded-lg flex flex-col items-center gap-1 text-[10px] transition-colors ${page === n.id ? "bg-accent/15 text-accent" : "text-slate-500 hover:text-slate-200 hover:bg-ink-700"}`}>
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round"><path d={n.icon} /></svg>
              <span className="leading-tight text-center">{t(`nav.${n.id}` as "nav.chat")}</span>
            </button>
          ))}
        </nav>
        <main className="flex-1 min-w-0 flex flex-col">
          {status?.incognito && <div className="px-4 py-1.5 text-xs bg-violet-500/10 text-violet-300 border-b border-violet-400/20">Incognito is on: new conversations and memories are not saved, and proactive features are off.</div>}
          {!isDesktop() && <div className="px-4 py-2 text-xs bg-amber-500/10 text-amber-300 border-b border-amber-400/20">{NOT_DESKTOP_MESSAGE}</div>}
          {loadError && isDesktop() && <div className="px-4 py-2 text-xs bg-red-500/10 text-red-300 border-b border-red-400/20">Could not load app state: {loadError}</div>}
          <div className="flex-1 min-h-0">
            {page === "chat" && <ChatPage />}
            {page === "agent" && <AgentPage />}
            {page === "memory" && <MemoryPage />}
            {page === "settings" && <SettingsPage />}
            {page === "translate" && <TranslatePage />}
            {page === "workspace" && <WorkspacePage />}
            {page === "lore" && <LorePage />}
            {page === "usual" && <UsualPage />}
            {page === "files" && <FilesPage />}
            {page === "context" && <ContextPage />}
            {page === "integrations" && <IntegrationsPage />}
          </div>
        </main>
      </div>
      <StatusBar />
      <GlobalOverlays />
    </div>
  );
}

export function App() {
  return <AppProvider><Shell /></AppProvider>;
}
