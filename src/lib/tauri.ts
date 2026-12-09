import type { UnlistenFn } from "@tauri-apps/api/event";

/** True when running inside the Tauri desktop shell (not a plain browser tab). */
export function isDesktop(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const NOT_DESKTOP_MESSAGE =
  "This page is running outside the AYO desktop shell, so there is no backend to talk to. Launch the app with `npm run tauri dev`.";

/** Invoke a backend command. Never fakes a result: outside the desktop shell it rejects. */
export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isDesktop()) throw new Error(NOT_DESKTOP_MESSAGE);
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(errorText(e));
  }
}

export async function listen<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (!isDesktop()) return () => {};
  const { listen: l } = await import("@tauri-apps/api/event");
  return l<T>(event, (e) => handler(e.payload));
}

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  try { return JSON.stringify(e); } catch { return "unknown error"; }
}

export function newId(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto ? crypto.randomUUID() : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
}
