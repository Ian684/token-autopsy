import type { Tally } from "./api";

/** Integer with thousands separators. */
export function fmtInt(n: number, locale = "en-US"): string {
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(n);
}

/** Known value plus an explicit unknown count; never shows unknown as 0. */
export function fmtTally(t: Tally, unknownWord: string, locale = "en-US"): string {
  if (t.unknown_count === 0) return fmtInt(t.known, locale);
  if (t.known === 0) return `${unknownWord} (${t.unknown_count})`;
  return `${fmtInt(t.known, locale)} + ${t.unknown_count} ${unknownWord.toLowerCase()}`;
}

/** Compact number for chart axes: 1.2k, 3.4M, 5.6B. */
export function compact(n: number): string {
  const abs = Math.abs(n);
  if (abs >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (abs >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (abs >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(Math.round(n));
}

export function fmtMs(ms: number | null | undefined, unknownWord = "Unknown"): string {
  if (ms === null || ms === undefined) return unknownWord;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0 ? `${h}h ${String(m).padStart(2, "0")}m` : `${m}m ${String(sec).padStart(2, "0")}s`;
}

/** "2026-11-01T10:00:00.000Z" → "2026-11-01 10:00:00" (UTC, as stored). */
export function fmtTime(t: string | null | undefined): string {
  if (!t) return "—";
  return t.replace("T", " ").replace(/\.\d+Z$|Z$/, "").slice(0, 19);
}

export function pct(part: number, whole: number): string {
  return whole > 0 ? `${((part / whole) * 100).toFixed(1)}%` : "—";
}

/** Frames of an icicle chart, laid out relative to a zoom root. */
export type Placed<T> = { node: T; depth: number; x: number; w: number };

export function layoutIcicle<T extends { value: number; children?: T[] }>(root: T, minWidth = 0): Placed<T>[] {
  const out: Placed<T>[] = [];
  const total = root.value;
  const walk = (n: T, depth: number, x: number) => {
    const w = total > 0 ? n.value / total : depth === 0 ? 1 : 0;
    if (w < minWidth && depth > 0) return;
    out.push({ node: n, depth, x, w });
    let cx = x;
    for (const c of n.children ?? []) {
      walk(c, depth + 1, cx);
      cx += total > 0 ? c.value / total : 0;
    }
  };
  walk(root, 0, 0);
  return out;
}
