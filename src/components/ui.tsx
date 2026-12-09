import { useState, type ReactNode } from "react";
import { errorText } from "../lib/tauri";
import { ltrSegments, textDir } from "../i18n";

export function PageShell({ title, hint, actions, children }: { title: string; hint?: string; actions?: ReactNode; children: ReactNode }) {
  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-4xl mx-auto px-6 py-6 space-y-5">
        <div className="flex items-start justify-between gap-4">
          <div><h1 className="text-lg font-semibold text-slate-100">{title}</h1>{hint && <p className="text-sm text-slate-500 mt-1">{hint}</p>}</div>
          {actions}
        </div>
        {children}
      </div>
    </div>
  );
}
export const Card = ({ children, className = "" }: { children: ReactNode; className?: string }) => <section className={`card p-4 ${className}`}>{children}</section>;

/** Run an async action and show its error inline. */
export function useAction() {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const run = async <T,>(fn: () => Promise<T>): Promise<T | undefined> => {
    setBusy(true); setError(null);
    try { return await fn(); } catch (e) { setError(errorText(e)); return undefined; } finally { setBusy(false); }
  };
  return { error, busy, run, setError };
}
export const ErrorLine = ({ error }: { error: string | null }) => (error ? <p role="alert" className="text-xs text-red-300 whitespace-pre-wrap break-words">⚠ {error}</p> : null);

/** Text that picks its own direction and keeps paths/URLs/code left-to-right inside Arabic. */
export function BidiText({ text, className = "" }: { text: string; className?: string }) {
  return (
    <p dir={textDir(text)} className={`whitespace-pre-wrap break-words ${className}`}>
      {ltrSegments(text).map((s, i) => (s.ltr ? <bdi key={i} className="ltr-iso font-mono text-[0.92em]">{s.text}</bdi> : <span key={i}>{s.text}</span>))}
    </p>
  );
}
export const fmtTime = (secs: number | null | undefined) => (secs ? new Date(secs * 1000).toLocaleString() : "");
export const tzOffsetSecs = () => -new Date().getTimezoneOffset() * 60;
