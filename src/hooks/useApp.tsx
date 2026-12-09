import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { call, errorText, isDesktop } from "../lib/tauri";
import { dirOf, resolveLang, translate, type Key, type Lang } from "../i18n";
import type { Health, Settings, Status } from "../types/api";

export type Connection = { state: "nokey" | "unknown" | "testing" | "ok" | "error"; detail: string };

interface Ctx {
  status: Status | null;
  settings: Settings | null;
  connection: Connection;
  loadError: string | null;
  refresh: () => Promise<void>;
  saveSettings: (s: Settings) => Promise<Settings>;
  testConnection: () => Promise<void>;
  setIncognito: (on: boolean) => Promise<void>;
  go: (page: Page) => void;
  page: Page;
  lang: Lang;
  t: (key: Key, vars?: Record<string, string | number>) => string;
}
export type Page = "chat" | "agent" | "memory" | "lore" | "workspace" | "translate" | "usual" | "files" | "context" | "integrations" | "settings";

const AppCtx = createContext<Ctx | null>(null);
export const useApp = (): Ctx => {
  const c = useContext(AppCtx);
  if (!c) throw new Error("useApp outside provider");
  return c;
};

function applyAppearance(s: Settings) {
  const hex = s.accent.replace("#", "");
  const rgb = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(" ");
  document.documentElement.style.setProperty("--accent", rgb);
  document.documentElement.style.setProperty("--font-size", `${s.font_size}px`);
}

export function AppProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [connection, setConnection] = useState<Connection>({ state: "unknown", detail: "not checked" });
  const [loadError, setLoadError] = useState<string | null>(null);
  const [page, go] = useState<Page>("chat");

  const refresh = useCallback(async () => {
    try {
      const [st, se] = await Promise.all([call<Status>("app_status"), call<Settings>("get_settings")]);
      setStatus(st);
      setSettings(se);
      applyAppearance(se);
      setLoadError(null);
      if (!st.has_api_key) setConnection({ state: "nokey", detail: "No API key configured" });
      else setConnection((c) => (c.state === "nokey" ? { state: "unknown", detail: "not checked" } : c));
    } catch (e) {
      setLoadError(errorText(e));
    }
  }, []);

  const testConnection = useCallback(async () => {
    setConnection({ state: "testing", detail: "checking…" });
    try {
      const h = await call<Health>("test_connection");
      const model = h.model_listed === false ? " (model not listed by the server)" : "";
      setConnection({ state: "ok", detail: `${h.latency_ms} ms${model}` });
    } catch (e) {
      setConnection({ state: "error", detail: errorText(e) });
    }
  }, []);

  useEffect(() => { void refresh(); }, [refresh]);
  // One quiet check at startup when a key is already configured.
  useEffect(() => { if (status?.has_api_key && connection.state === "unknown") void testConnection(); }, [status?.has_api_key]); // eslint-disable-line react-hooks/exhaustive-deps

  const saveSettings = useCallback(async (s: Settings) => {
    const saved = await call<Settings>("save_settings", { settings: s });
    setSettings(saved);
    applyAppearance(saved);
    setStatus((st) => (st ? { ...st, model: saved.model } : st));
    return saved;
  }, []);

  const setIncognito = useCallback(async (on: boolean) => {
    await call("set_incognito", { on });
    setStatus((st) => (st ? { ...st, incognito: on } : st));
  }, []);

  const lang = resolveLang(settings?.language, typeof navigator !== "undefined" ? navigator.language : undefined);
  useEffect(() => { document.documentElement.lang = lang; document.documentElement.dir = dirOf(lang); }, [lang]);
  const t = useCallback((key: Key, vars?: Record<string, string | number>) => translate(lang, key, vars), [lang]);

  const value = useMemo(() => ({ status, settings, connection, loadError, refresh, saveSettings, testConnection, setIncognito, go, page, lang, t }),
    [status, settings, connection, loadError, refresh, saveSettings, testConnection, setIncognito, page, lang, t]);
  return <AppCtx.Provider value={value}>{children}</AppCtx.Provider>;
}

export const desktopAvailable = isDesktop;
