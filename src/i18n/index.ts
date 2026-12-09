import { ar, en, type Key } from "./strings";

export type Lang = "en" | "ar";
export type LangSetting = "system" | Lang;

export function resolveLang(setting: LangSetting | string | undefined, systemLocale: string | undefined): Lang {
  if (setting === "ar" || setting === "en") return setting;
  return (systemLocale ?? "en").toLowerCase().startsWith("ar") ? "ar" : "en";
}
export const dirOf = (l: Lang): "rtl" | "ltr" => (l === "ar" ? "rtl" : "ltr");

export function translate(lang: Lang, key: Key, vars?: Record<string, string | number>): string {
  let s = (lang === "ar" ? ar[key] : en[key]) ?? en[key] ?? key;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v));
  return s;
}

const ARABIC = /[\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\uFB50-\uFDFF\uFE70-\uFEFF]/;
const LATIN = /[A-Za-z]/;
/** Direction of free text from its first strong letter ("auto" behaviour, but usable for explicit styling). */
export function textDir(text: string): "rtl" | "ltr" {
  for (const ch of text) { if (ARABIC.test(ch)) return "rtl"; if (LATIN.test(ch)) return "ltr"; }
  return "ltr";
}
/** Wrap segments that must stay left-to-right (paths, URLs, code, identifiers) so Arabic text around them does not reorder them. */
export function ltrSegments(text: string): { text: string; ltr: boolean }[] {
  const re = /(`[^`\n]+`|https?:\/\/[^\s)\]>]+|(?:~|\.{0,2})\/[\w.\-]+(?:\/[\w.\-]+)+|[\w.+-]+@[\w-]+\.[\w.-]+)/g;
  const out: { text: string; ltr: boolean }[] = [];
  let last = 0;
  for (const m of text.matchAll(re)) {
    if (m.index! > last) out.push({ text: text.slice(last, m.index), ltr: false });
    out.push({ text: m[0], ltr: true });
    last = m.index! + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last), ltr: false });
  return out;
}
export { type Key };
