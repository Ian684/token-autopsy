import { describe, expect, it } from "vitest";
import { bucketize, compact, fmtMs, fmtTally, fmtTime, layoutIcicle, pct } from "./format";
import type { UsageTotals } from "./api";

describe("format", () => {
  it("never shows unknown as zero", () => {
    expect(fmtTally({ known: 1234, unknown_count: 0 }, "Unknown")).toBe("1,234");
    expect(fmtTally({ known: 0, unknown_count: 2 }, "Unknown")).toBe("Unknown (2)");
    expect(fmtTally({ known: 110, unknown_count: 1 }, "Unknown")).toBe("110 + 1 unknown");
  });
  it("formats durations, times, compact numbers and shares", () => {
    expect(fmtMs(4000)).toBe("4.0s");
    expect(fmtMs(594_000)).toBe("9m 54s");
    expect(fmtMs(3_723_000)).toBe("1h 02m");
    expect(fmtMs(null)).toBe("Unknown");
    expect(fmtTime("2026-11-01T10:00:00.000Z")).toBe("2026-11-01 10:00:00");
    expect(compact(1530)).toBe("1.5k");
    expect(compact(2_978_077_824)).toBe("3.0B");
    expect(pct(1, 4)).toBe("25.0%");
    expect(pct(1, 0)).toBe("—");
  });
});

describe("icicle layout", () => {
  type N = { value: number; children?: N[] };
  const tree: N = {
    value: 100,
    children: [
      { value: 60, children: [{ value: 60 }] },
      { value: 40, children: [{ value: 10 }, { value: 30 }] },
    ],
  };
  it("places children side by side and conserves width", () => {
    const placed = layoutIcicle(tree);
    expect(placed).toHaveLength(6);
    const depth1 = placed.filter((p) => p.depth === 1);
    expect(depth1.map((p) => [p.x, p.w])).toEqual([
      [0, 0.6],
      [0.6, 0.4],
    ]);
    const leaves = placed.filter((p) => p.depth === 2);
    expect(leaves.reduce((s, p) => s + p.w, 0)).toBeCloseTo(1);
    expect(leaves[2]?.x).toBeCloseTo(0.7);
  });
  it("zooming into a child makes it full width", () => {
    const child = tree.children![1]!;
    const placed = layoutIcicle(child);
    expect(placed[0]).toMatchObject({ depth: 0, x: 0, w: 1 });
    expect(placed[2]).toMatchObject({ x: 0.25, w: 0.75 });
  });
  it("hides frames narrower than the minimum", () => {
    expect(layoutIcicle(tree, 0.2)).toHaveLength(5);
  });
});

const u = (known: number, unk = 0): UsageTotals => {
  const t = { known, unknown_count: unk };
  return { requests: 1, input_uncached: t, input_cache_read: t, input_cache_write: t, output_total: t, reasoning_subset: t, input_total: t, total: t };
};

describe("bucketize", () => {
  const days = [
    { day: "2026-11-22", usage: u(1) }, // Sunday → week of Mon 11-16
    { day: "2026-11-23", usage: u(2) }, // Monday
    { day: "2026-11-29", usage: u(4, 1) }, // Sunday, same week as 11-23
    { day: "2026-12-01", usage: u(8) },
    { day: "unknown", usage: u(0, 3) },
  ];
  it("weeks are ISO Monday–Sunday and sums are exact", () => {
    const w = bucketize(days, "week");
    expect(w.map((r) => [r.day, r.since, r.until, r.usage.total.known, r.usage.total.unknown_count])).toEqual([
      ["2026-11-16", "2026-11-16", "2026-11-22", 1, 0],
      ["2026-11-23", "2026-11-23", "2026-11-29", 6, 1],
      ["2026-11-30", "2026-11-30", "2026-12-06", 8, 0],
      ["unknown", "", "", 0, 3],
    ]);
  });
  it("months span the whole calendar month", () => {
    const m = bucketize(days, "month");
    expect(m.map((r) => [r.day, r.since, r.until, r.usage.requests])).toEqual([
      ["2026-11", "2026-11-01", "2026-11-30", 3],
      ["2026-12", "2026-12-01", "2026-12-31", 1],
      ["unknown", "", "", 1],
    ]);
  });
});
