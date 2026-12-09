import { useEffect, useRef } from "react";
import type { ConfirmationRequest } from "../types/api";

export function ConfirmDialog({ request, onDecide }: { request: ConfirmationRequest; onDecide: (approve: boolean) => void }) {
  const deny = useRef<HTMLButtonElement>(null);
  useEffect(() => { deny.current?.focus(); }, [request.id]); // default focus on the safe choice
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.key === "Escape") onDecide(false); };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [onDecide]);
  return (
    <div className="fixed inset-0 z-50 grid place-items-center bg-black/60 backdrop-blur-sm" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title">
      <div className="card w-[min(520px,92vw)] p-5 border-amber-400/40">
        <h2 id="confirm-title" className="text-base font-semibold text-amber-300">The agent wants your approval</h2>
        <p className="mt-2 text-sm whitespace-pre-wrap break-words">{request.summary}</p>
        {request.paths.length > 0 && (
          <ul className="mt-3 text-xs font-mono text-slate-400 bg-ink-950 rounded-lg p-2 max-h-32 overflow-auto">
            {request.paths.map((p) => <li key={p} className="break-all">{p}</li>)}
          </ul>
        )}
        <p className="mt-3 text-xs text-slate-500">Nothing happens unless you approve. Files go to the Trash and can be restored.</p>
        <div className="mt-4 flex justify-end gap-2">
          <button ref={deny} className="btn-ghost" onClick={() => onDecide(false)}>Deny</button>
          <button className="btn-danger" onClick={() => onDecide(true)}>Approve</button>
        </div>
      </div>
    </div>
  );
}
