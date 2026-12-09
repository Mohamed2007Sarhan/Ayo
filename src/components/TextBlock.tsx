import { useMemo } from "react";

/** Renders text with ``` fenced code blocks. All content goes through React's escaping (no raw HTML). */
export function TextBlock({ text }: { text: string }) {
  const parts = useMemo(() => text.split(/```/g), [text]);
  return (
    <div className="space-y-2 leading-relaxed">
      {parts.map((p, i) => {
        if (i % 2 === 0) return p.trim() === "" ? null : <p key={i} dir="auto" className="whitespace-pre-wrap break-words">{p.replace(/^\n+|\n+$/g, "")}</p>;
        const nl = p.indexOf("\n");
        const lang = nl > -1 && !p.slice(0, nl).includes(" ") ? p.slice(0, nl).trim() : "";
        const code = lang || nl === 0 ? p.slice(nl + 1) : p;
        return (
          <div key={i} className="rounded-lg bg-ink-950 border border-ink-600 overflow-hidden">
            <div className="flex justify-between items-center px-3 py-1 text-[11px] text-slate-500 bg-ink-900 border-b border-ink-600">
              <span>{lang || "code"}</span>
              <button className="hover:text-accent" onClick={() => void navigator.clipboard?.writeText(code)}>Copy</button>
            </div>
            <pre dir="ltr" className="p-3 overflow-x-auto text-[12.5px] font-mono text-start"><code>{code}</code></pre>
          </div>
        );
      })}
    </div>
  );
}
