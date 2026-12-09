import { describe, expect, it } from "vitest";
import { layout } from "./LorePage";
import { fromDraft } from "./UsualPage";

describe("Lore Web layout", () => {
  it("places every real node exactly once, inside the canvas, deterministically", () => {
    const nodes = ["a", "b", "c", "d", "e"].map((id) => ({ id }));
    const p = layout(nodes, 640, 420);
    expect(Object.keys(p).sort()).toEqual(["a", "b", "c", "d", "e"]);
    for (const { x, y } of Object.values(p)) { expect(x).toBeGreaterThan(0); expect(x).toBeLessThan(640); expect(y).toBeGreaterThan(0); expect(y).toBeLessThan(420); }
    expect(layout(nodes, 640, 420)).toEqual(p);
    expect(new Set(Object.values(p).map((v) => `${v.x.toFixed(1)},${v.y.toFixed(1)}`)).size).toBe(5);
  });
  it("handles zero and one node", () => {
    expect(layout([], 100, 100)).toEqual({});
    expect(layout([{ id: "x" }], 640, 420).x).toEqual({ x: 320, y: 210 });
  });
});

describe("workflow draft conversion", () => {
  const base = { id: null, name: "Study", description: "", confirm_each: true, enabled: true, sched: "none" as const, time: "08:30", weekday: 2, every: 45,
    steps: [{ tool: "open_app", args: '{"app":"editor"}', description: "open", continue_on_error: false }] };
  it("parses step arguments and builds schedules", () => {
    const w = fromDraft(base);
    expect(w.steps[0].args).toEqual({ app: "editor" });
    expect(w.schedule).toBeNull();
    expect(fromDraft({ ...base, sched: "daily" }).schedule).toEqual({ kind: "daily", time_min: 510, weekday: null, every_minutes: null });
    expect(fromDraft({ ...base, sched: "weekly" }).schedule).toEqual({ kind: "weekly", time_min: 510, weekday: 2, every_minutes: null });
    expect(fromDraft({ ...base, sched: "interval" }).schedule).toEqual({ kind: "interval", time_min: null, weekday: null, every_minutes: 45 });
  });
  it("reports which step has invalid JSON instead of saving garbage", () => {
    expect(() => fromDraft({ ...base, steps: [...base.steps, { tool: "list_dir", args: "{oops", description: "", continue_on_error: false }] })).toThrow("Step 2");
  });
});
