import { useEffect, useState } from "react";
import { call, listen, newId } from "../lib/tauri";
import { useApp } from "../hooks/useApp";
import { Card, ErrorLine, PageShell, useAction } from "../components/ui";
import type { ToolStatus } from "../types/api";

type Field = { key: string; label: string; type?: "number" | "text" | "select" | "bool"; options?: string[]; def?: string | number | boolean };
interface OpDef { op: string; label: string; many: boolean; fields: Field[]; preview?: string; group: string }
const OPS: OpDef[] = [
  { op: "images_resize", label: "Resize images", many: true, group: "Images", fields: [{ key: "max_width", label: "Max width (px)", type: "number", def: 1280 }, { key: "max_height", label: "Max height (px)", type: "number" }, { key: "format", label: "Format", type: "select", options: ["", "png", "jpg", "bmp", "gif"] }, { key: "quality", label: "JPEG quality", type: "number", def: 85 }] },
  { op: "images_compress", label: "Compress images", many: true, group: "Images", fields: [{ key: "quality", label: "Quality (1–100)", type: "number", def: 70 }] },
  { op: "images_convert", label: "Convert images", many: true, group: "Images", fields: [{ key: "format", label: "To", type: "select", options: ["png", "jpg", "bmp", "gif"], def: "png" }] },
  { op: "images_strip_metadata", label: "Remove image metadata", many: true, group: "Images", fields: [] },
  { op: "image_info", label: "Inspect image metadata", many: false, group: "Images", fields: [] },
  { op: "images_to_pdf", label: "Images → PDF", many: true, group: "Images", fields: [] },
  { op: "pdf_merge", label: "Merge PDFs", many: true, group: "PDF", fields: [] },
  { op: "pdf_split", label: "Split PDF", many: false, group: "PDF", fields: [{ key: "every_n_pages", label: "Pages per file", type: "number", def: 1 }] },
  { op: "pdf_rotate", label: "Rotate PDF", many: false, group: "PDF", fields: [{ key: "degrees", label: "Degrees", type: "select", options: ["90", "180", "270"], def: "90" }, { key: "pages", label: "Pages (e.g. 1-3,5; empty = all)", type: "text" }] },
  { op: "pdf_compress", label: "Compress PDF", many: false, group: "PDF", fields: [{ key: "quality", label: "Quality", type: "select", options: ["screen", "ebook", "printer"], def: "ebook" }] },
  { op: "pdf_extract_text", label: "Extract PDF text", many: false, group: "PDF", fields: [] },
  { op: "pdf_extract_images", label: "Extract PDF images", many: false, group: "PDF", fields: [] },
  { op: "ocr_image", label: "OCR an image", many: false, group: "PDF", fields: [{ key: "langs", label: "Languages", type: "select", options: ["eng", "ara", "ara+eng"], def: "eng" }] },
  { op: "ocr_pdf", label: "OCR a scanned PDF", many: false, group: "PDF", fields: [{ key: "langs", label: "Languages", type: "select", options: ["eng", "ara", "ara+eng"], def: "eng" }, { key: "max_pages", label: "Max pages", type: "number", def: 5 }] },
  { op: "document_text", label: "Extract document text", many: false, group: "Documents", fields: [] },
  { op: "document_export", label: "Save document as .md/.txt", many: false, group: "Documents", fields: [{ key: "markdown", label: "Markdown", type: "bool", def: true }] },
  { op: "document_to_pdf", label: "DOCX/ODT → PDF", many: false, group: "Documents", fields: [] },
  { op: "archive_create", label: "Create archive", many: true, group: "Archives", fields: [{ key: "kind", label: "Type", type: "select", options: ["zip", "tar.gz", "tar"], def: "zip" }] },
  { op: "archive_list", label: "List archive", many: false, group: "Archives", fields: [] },
  { op: "archive_extract", label: "Extract archive", many: false, group: "Archives", fields: [] },
  { op: "find_duplicates", label: "Find duplicate files", many: true, group: "Organize", fields: [] },
  { op: "analyze_dir", label: "Analyze folder size", many: false, group: "Organize", fields: [{ key: "top_n", label: "Largest N", type: "number", def: 10 }] },
  { op: "cleanup_suggestions", label: "Cleanup suggestions", many: false, group: "Organize", fields: [] },
  { op: "organize_preview", label: "Organize folder by type", many: false, group: "Organize", fields: [], preview: "organize_apply" },
  { op: "rename_preview", label: "Batch rename", many: true, group: "Organize", fields: [{ key: "rule", label: "Rule", type: "select", options: ["slugify", "lowercase", "prefix", "suffix", "replace", "numbered"], def: "slugify" }, { key: "a", label: "Text / pattern ({n}) / find", type: "text" }, { key: "b", label: "Replace with", type: "text" }], preview: "rename_apply" },
];
const ruleOf = (v: Record<string, unknown>) => { const k = String(v.rule ?? "slugify"), a = String(v.a ?? ""), b = String(v.b ?? ""); return k === "prefix" || k === "suffix" ? { kind: k, text: a } : k === "replace" ? { kind: k, from: a, to: b } : k === "numbered" ? { kind: k, pattern: a || "file-{n}", start: 1, width: 3 } : { kind: k }; };

export function FilesPage() {
  const { t } = useApp();
  const [tools, setTools] = useState<ToolStatus[]>([]);
  const [op, setOp] = useState(OPS[0]);
  const [paths, setPaths] = useState("");
  const [vals, setVals] = useState<Record<string, unknown>>({});
  const [result, setResult] = useState<Record<string, unknown> | null>(null);
  const [progress, setProgress] = useState<[number, number] | null>(null);
  const [opId, setOpId] = useState<string | null>(null);
  const a = useAction();
  useEffect(() => { void call<ToolStatus[]>("file_tools").then(setTools).catch(() => {}); }, []);
  useEffect(() => { let off = () => {}; void listen<{ op_id: string; done: number; total: number }>("file-progress", (p) => { if (p.op_id === opId) setProgress([p.done, p.total]); }).then((u) => { off = u; }); return () => off(); }, [opId]);
  const list = paths.split("\n").map((s) => s.trim()).filter(Boolean);
  const build = (name: string) => {
    const v: Record<string, unknown> = {};
    for (const f of op.fields) { const x = vals[f.key] ?? f.def; if (x !== undefined && x !== "") v[f.key] = f.type === "number" || f.key === "degrees" ? Number(x) : x; }
    const body: Record<string, unknown> = { op: name, ...v };
    if (op.many) body.paths = list; else body[name.startsWith("organize") || name === "analyze_dir" || name === "cleanup_suggestions" ? "dir" : "path"] = list[0];
    if (op.op === "find_duplicates") body.paths = list;
    if (op.op === "rename_preview") { body.rule = ruleOf(v); delete body.a; delete body.b; }
    return body;
  };
  const exec = (name: string) => a.run(async () => { const id = newId(); setOpId(id); setProgress(null); setResult(null); try { setResult(await call<Record<string, unknown>>("file_op", { opId: id, op: build(name) })); } finally { setOpId(null); } });
  const groups = [...new Set(OPS.map((o) => o.group))];
  return (
    <PageShell title={t("files.title")} hint={t("files.originals")}>
      <Card><h2 className="text-sm font-semibold mb-2">{t("files.tools")}</h2>
        <ul className="grid sm:grid-cols-2 gap-x-6 gap-y-1 text-xs">{tools.map((x) => <li key={x.name} className="flex gap-2"><span className={x.installed ? "text-emerald-400" : "text-amber-400"}>{x.installed ? "●" : "○"}</span><span className="font-mono">{x.name}</span><span className="text-slate-500 truncate">{x.installed ? x.used_for : `sudo apt install ${x.apt_package}`}</span></li>)}</ul></Card>
      <Card className="space-y-3">
        <div className="flex gap-2 flex-wrap">
          <select className="input !w-auto" value={op.op} aria-label="Operation" onChange={(e) => { setOp(OPS.find((o) => o.op === e.target.value)!); setVals({}); setResult(null); }}>
            {groups.map((g) => <optgroup key={g} label={g}>{OPS.filter((o) => o.group === g).map((o) => <option key={o.op} value={o.op}>{o.label}</option>)}</optgroup>)}</select>
          {op.fields.map((f) => f.type === "select" ? <select key={f.key} className="input !w-auto" aria-label={f.label} title={f.label} value={String(vals[f.key] ?? f.def ?? "")} onChange={(e) => setVals({ ...vals, [f.key]: e.target.value })}>{f.options!.map((o) => <option key={o} value={o}>{o || "(same)"}</option>)}</select>
            : f.type === "bool" ? <label key={f.key} className="text-sm flex gap-2 items-center"><input type="checkbox" checked={Boolean(vals[f.key] ?? f.def)} onChange={(e) => setVals({ ...vals, [f.key]: e.target.checked })} />{f.label}</label>
            : <input key={f.key} className="input !w-44" aria-label={f.label} placeholder={f.label} type={f.type === "number" ? "number" : "text"} value={String(vals[f.key] ?? f.def ?? "")} onChange={(e) => setVals({ ...vals, [f.key]: e.target.value })} />)}
        </div>
        <textarea className="input font-mono text-xs" dir="ltr" rows={4} spellCheck={false} placeholder={t("files.paths")} aria-label={t("files.paths")} value={paths} onChange={(e) => setPaths(e.target.value)} />
        <div className="flex items-center gap-2">
          <button className="btn-primary" disabled={a.busy || list.length === 0} onClick={() => void exec(op.op)}>{op.preview ? t("files.preview") : t("files.run")}</button>
          {op.preview && result && (result.items || result.moves) ? <button className="btn-danger" disabled={a.busy} onClick={() => void exec(op.preview!)}>{t("files.apply")}</button> : null}
          {opId && <button className="btn-ghost" onClick={() => void call("file_cancel", { opId })}>{t("chat.stop")}</button>}
          {progress && <span className="text-xs text-slate-400">{progress[0]} / {progress[1]}</span>}
        </div>
        <ErrorLine error={a.error} />
        {result && <pre className="text-xs bg-ink-950 rounded-lg p-3 overflow-auto max-h-96 whitespace-pre-wrap" dir="ltr">{typeof result.text === "string" ? result.text : JSON.stringify(result, null, 2)}</pre>}
      </Card>
    </PageShell>
  );
}
