import { describe, expect, it } from "vitest";
import { dirOf, ltrSegments, resolveLang, textDir, translate } from "./index";
import { ar, en } from "./strings";

describe("i18n", () => {
  it("has exactly the same keys in English and Arabic, and no empty strings", () => {
    expect(Object.keys(ar).sort()).toEqual(Object.keys(en).sort());
    for (const [k, v] of Object.entries(ar)) expect(v.trim(), k).not.toBe("");
  });
  it("keeps format placeholders consistent between languages", () => {
    for (const k of Object.keys(en) as (keyof typeof en)[]) expect((ar[k].match(/\{\w+\}/g) ?? []).sort(), k).toEqual((en[k].match(/\{\w+\}/g) ?? []).sort());
  });
  it("Arabic translations really contain Arabic script (not left in English) except deliberate examples", () => {
    const allowedEnglish = new Set(["ws.when.ph"]);
    for (const [k, v] of Object.entries(ar)) if (!allowedEnglish.has(k)) expect(/[\u0600-\u06FF]/.test(v), `${k}: ${v}`).toBe(true);
  });
  it("resolves the language from the setting or the system locale", () => {
    expect(resolveLang("ar", "en-US")).toBe("ar");
    expect(resolveLang("en", "ar-EG")).toBe("en");
    expect(resolveLang("system", "ar-EG")).toBe("ar");
    expect(resolveLang("system", "de-DE")).toBe("en");
    expect(resolveLang(undefined, undefined)).toBe("en");
  });
  it("sets RTL for Arabic and LTR for English", () => { expect(dirOf("ar")).toBe("rtl"); expect(dirOf("en")).toBe("ltr"); });
  it("translates and interpolates", () => {
    expect(translate("en", "nav.chat")).toBe("Chat");
    expect(translate("ar", "nav.chat")).toBe("المحادثة");
  });
  it("detects text direction from the first strong letter, for mixed text too", () => {
    expect(textDir("مرحبا world")).toBe("rtl");
    expect(textDir("hello مرحبا")).toBe("ltr");
    expect(textDir("123 !!! مرحبا")).toBe("rtl");
    expect(textDir("")).toBe("ltr");
  });
  it("isolates paths, URLs, code and e-mail so they are never reordered inside Arabic text", () => {
    const parts = ltrSegments("افتح `cargo build` في ~/Projects/ayo وزر https://docs.rs/tauri أو me@site.org");
    expect(parts.filter((p) => p.ltr).map((p) => p.text)).toEqual(["`cargo build`", "~/Projects/ayo", "https://docs.rs/tauri", "me@site.org"]);
    expect(parts.map((p) => p.text).join("")).toBe("افتح `cargo build` في ~/Projects/ayo وزر https://docs.rs/tauri أو me@site.org");
    expect(ltrSegments("plain").every((p) => !p.ltr)).toBe(true);
  });
});
