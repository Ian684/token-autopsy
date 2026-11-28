import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { STATE_FILE } from "./global-setup";

const { base, token } = JSON.parse(readFileSync(STATE_FILE, "utf8")) as { base: string; token: string };

/** Opens a page with the token, in English, and collects console/CSP problems. */
async function open(page: Page, path = "/") {
  const problems: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error" || /Content Security Policy/i.test(m.text())) problems.push(m.text());
  });
  page.on("pageerror", (e) => problems.push(String(e)));
  page.on("response", (r) => {
    if (r.status() >= 400) problems.push(`${r.status()} ${new URL(r.url()).pathname}`);
  });
  await page.addInitScript(() => {
    try {
      localStorage.setItem("token-autopsy.lang", "en");
    } catch {
      /* ignore */
    }
  });
  await page.goto(`${base}${path}#token=${token}`);
  return problems;
}

test("token is taken from the fragment and removed; demo is clearly labelled", async ({ page }) => {
  const problems = await open(page);
  await expect(page.getByText("DEMO — synthetic data, not your usage").first()).toBeVisible();
  expect(page.url()).not.toContain("token=");
  await expect(page.getByText("58,985 + 2 unknown")).toBeVisible();
  // Unpriced cost must never read as $0.
  await expect(page.getByText("N/A", { exact: true })).toBeVisible();
  expect(problems).toEqual([]);
});

test("every page loads without errors", async ({ page }) => {
  const problems = await open(page);
  for (const [nav, heading] of [
    ["Sessions", "Sessions"],
    ["Token Profiler", "Token Profiler"],
    ["Waste Inspector", "Waste Inspector"],
    ["Settings & Data Health", "Settings & Data Health"],
    ["Progress Inspector", "Progress Inspector"],
    ["Prompt Doctor", "Prompt Doctor"],
    ["Live Monitor", "Live Monitor"],
    ["Behavior Graph", "Behavior Graph"],
    ["Reports & Wrapped", "Reports & Wrapped"],
    ["Overview", "Overview"],
  ]) {
    await page.getByRole("button", { name: nav, exact: true }).click();
    await expect(page.getByRole("heading", { level: 1, name: heading })).toBeVisible();
  }
  expect(problems).toEqual([]);
});

test("filters live in the URL and change the numbers", async ({ page }) => {
  await open(page, "/?agent=codex");
  await expect(page.getByText("3,960 + 1 unknown")).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(page.getByText("58,985 + 2 unknown")).toBeVisible();
  expect(page.url()).not.toContain("agent=");
  // Project filter (salted working-directory fingerprint, shown by short ID).
  const proj = page.getByLabel("Project");
  const value = await proj.locator("option").nth(1).getAttribute("value");
  await proj.selectOption(value!);
  await expect(page).toHaveURL(/project=[0-9a-f]+/);
  await expect(page.getByText("58,985 + 2 unknown")).toHaveCount(0);
  await page.getByRole("button", { name: "Clear filters" }).click();
  await page.getByLabel("Model").selectOption({ index: 1 });
  await expect(page).toHaveURL(/model=/);
  await expect(page.getByText("58,985 + 2 unknown")).toHaveCount(0);
});

test("profiler zooms and reconciles", async ({ page }) => {
  await open(page, "/profiler");
  await expect(page.getByRole("cell", { name: "✓ yes" })).toBeVisible();
  await page.locator(".icicle button", { hasText: "session: claude_code:mix_storm_then_loop" }).click();
  await expect(page.getByRole("navigation", { name: "Zoom path" })).toContainText("mix_storm_then_loop");
  await page.getByRole("navigation", { name: "Zoom path" }).getByRole("button").first().click();
  await expect(page.locator(".icicle button").first()).toContainText("all sessions");
  const cats = page.getByRole("region", { name: "Where tokens went (primary category)" });
  await expect(cats.getByRole("cell", { name: "Recovery" })).toBeVisible();
  await expect(cats.getByRole("img")).toHaveAttribute("aria-label", /Exploration \d+%/);
});

test("waste inspector: evidence, original lines and a local label", async ({ page }) => {
  await open(page, "/waste?min=high");
  await page.getByRole("row", { name: /R03 failure_loop/ }).click();
  await expect(page.getByText("same normalized error signature every time")).toBeVisible();
  await page.getByRole("button", { name: "Show original log lines" }).click();
  await expect(page.getByText("counted").first()).toBeVisible();
  await expect(page.getByText(/call Bash \{"command":"npm test"\}/).first()).toBeVisible();
  await page.getByRole("button", { name: "Waste (accept)" }).click();
  await expect(page.getByRole("row", { name: /R03 failure_loop/ })).toContainText("accept");
});

test("sessions: search, detail and replay", async ({ page }) => {
  await open(page, "/sessions");
  const search = page.getByRole("searchbox");
  await search.fill("storm");
  await search.press("Enter");
  await expect(page.locator("tbody tr")).toHaveCount(1);
  await page.locator("tbody tr").first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("mix_storm_then_loop");
  await expect(page.getByText("/ 28")).toBeVisible();
  await page.getByRole("button", { name: "Step forward" }).click();
  await page.getByRole("button", { name: "Step forward" }).click();
  await expect(page.getByText("3 / 28")).toBeVisible();
});

test("day drill-down sets the date filter", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("table", { name: "Sessions and waste findings per period" })).toBeVisible();
  await page.getByRole("button", { name: "Show as table" }).click();
  await page.locator("section.chart table").first().getByRole("row", { name: /^2026-11-03/ }).click();
  await expect(page).toHaveURL(/since=2026-11-03&until=2026-11-03/);
});

test("live monitor: stream connects, watching is off and unavailable on demo data", async ({ page }) => {
  const problems = await open(page, "/live");
  await expect(page.getByRole("region", { name: "Watch status" }).getByRole("status")).toHaveText("paused");
  await expect(page.getByText("Stream: connected")).toBeVisible();
  await expect(page.getByRole("button", { name: "Start watching" })).toBeDisabled();
  await expect(page.getByText("Demo data cannot be watched.", { exact: false })).toBeVisible();
  await expect(page.getByText("No new activity yet.")).toBeVisible();
  expect(problems).toEqual([]);
});

test("reports & wrapped: card decodes in the browser, CSV preview is redacted, downloads work", async ({ page }) => {
  const problems = await open(page, "/reports");
  await page.getByLabel("Period").selectOption("all");
  const img = page.getByRole("img", { name: /Share card/ });
  await expect(img).toBeVisible();
  await expect.poll(() => img.evaluate((e) => (e as HTMLImageElement).naturalWidth)).toBe(1200);
  expect(await img.evaluate((e) => (e as HTMLImageElement).naturalHeight)).toBe(630);
  await expect(page.getByRole("cell", { name: "All time" })).toBeVisible();
  await page.getByRole("button", { name: "Preview CSV" }).click();
  const pre = page.getByLabel("Preview CSV", { exact: true }).last();
  await expect(pre).toContainText("session,provider,requests");
  await expect(pre).toContainText("session-1,");
  await expect(pre).not.toContainText("syn-");
  const [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Download PNG" }).click()]);
  expect(dl.suggestedFilename()).toBe("token-autopsy-wrapped.png");
  expect(problems).toEqual([]);
});

test("settings: data actions are disabled on demo data", async ({ page }) => {
  const problems = await open(page, "/health");
  const sec = page.getByRole("region", { name: "Data management" });
  await expect(sec.getByText("Keeping everything (no limit).")).toBeVisible();
  await expect(sec.getByRole("button", { name: "Preview" }).first()).toBeDisabled();
  await expect(sec.getByText("Demo data cannot be changed.")).toBeVisible();
  await expect(sec.getByText("Telemetry: off", { exact: false })).toBeVisible();
  expect(problems).toEqual([]);
});

test("behavior graph: nodes, filters, details and jump to the timeline", async ({ page }) => {
  const problems = await open(page, "/graph?session=mix_storm_then_loop");
  const svg = page.getByRole("img", { name: /Behavior Graph: \d+ nodes/ });
  await expect(svg).toBeVisible();
  const nodes = page.locator("svg.graph .gnode");
  expect(await nodes.count()).toBeGreaterThan(0);
  await nodes.first().click();
  const detail = page.getByRole("region", { name: "Node details" });
  await expect(detail).toBeVisible();
  // Hiding tool calls removes their nodes.
  const before = await nodes.count();
  await page.getByRole("group", { name: "Nodes" }).getByLabel("Tool call").uncheck();
  expect(await nodes.count()).toBeLessThan(before);
  await page.getByRole("group", { name: "Nodes" }).getByLabel("Tool call").check();
  await nodes.first().click();
  await page.getByRole("button", { name: "Open in session timeline" }).click();
  await expect(page).toHaveURL(/\/sessions\/.+event=/);
  await expect(page.locator("tr.ev-row.current")).toBeVisible();
  expect(problems).toEqual([]);
});

test("data health: rescan is disabled for demo data", async ({ page }) => {
  await open(page, "/health");
  await expect(page.getByRole("button", { name: "Rescan authorized folders" })).toBeDisabled();
  await expect(page.getByText("none (no telemetry, no outbound requests)")).toBeVisible();
});

test("progress inspector: demo spec, observed failures, bounds", async ({ page }) => {
  const problems = await open(page, "/progress");
  await expect(page.getByLabel("Acceptance spec")).toHaveValue(/^demo-fix-tests@/);
  await expect(page.getByText("Pick a session to match the agent's own runs.")).toBeVisible();
  await page.getByLabel("Session (for the agent's own test runs)").selectOption("mix_storm_then_loop");
  const observed = page.locator("section", { hasText: "Observed in the session" });
  await expect(observed.getByText("0% – 50%").first()).toBeVisible();
  await expect(observed.getByText("✗ fail")).toHaveCount(6);
  await expect(page.getByText("not accepted").first()).toBeVisible();
  await expect(page.getByText("Time to first pass")).toBeVisible();
  await expect(page.locator("section", { hasText: "Trusted runner" }).getByText("No results in this stream.")).toBeVisible();
  await observed.getByRole("link", { name: "Open event" }).first().click();
  await expect(page).toHaveURL(/\/sessions\/mix_storm_then_loop\?.*event=/);
  await expect(page.locator("tr.ev-row.current")).toBeVisible();
  expect(problems).toEqual([]);
});

test("prompt doctor: audits pasted text without changing it", async ({ page }) => {
  const problems = await open(page, "/prompt");
  const doc = "# Rules\n- Always run the full test suite before you commit.\n- Always run the full test suite before you commit.\n";
  await page.getByRole("textbox", { name: "Prompt Doctor" }).fill(doc);
  await page.getByRole("button", { name: "Audit" }).click();
  await expect(page.getByText("exact_duplicate")).toBeVisible();
  await page.getByRole("button", { name: "Preview without exact duplicates" }).click();
  await expect(page.locator("pre")).toHaveText("# Rules\n- Always run the full test suite before you commit.\n");
  await expect(page.getByRole("textbox", { name: "Prompt Doctor" })).toHaveValue(doc);
  expect(problems).toEqual([]);
});

test("agent arena: replayed demo batch with every run and an honest verdict", async ({ page }) => {
  const problems = await open(page, "/arena");
  await expect(page.getByRole("heading", { name: "Agent Arena" })).toBeVisible();
  const card = page.getByRole("region", { name: "A vs B" });
  await expect(card.getByText("10/12 = 83%")).toBeVisible();
  await expect(card.getByText("11/12 = 92%")).toBeVisible();
  await expect(card.getByText("observed trend (not evidence)")).toBeVisible();
  await expect(card.getByText(/not evidence of a real saving/)).toBeVisible();
  await expect(card.getByText(/cannot show that the strategy makes a model use fewer tokens/)).toBeVisible();
  const all = page.getByRole("region", { name: "All runs" });
  await expect(all.locator("tbody tr")).toHaveCount(24);
  await expect(all.getByText("censored")).toHaveCount(1);
  expect(problems).toEqual([]);
});

test("agent arena: preview a registered manifest and run a free replay", async ({ page }) => {
  const problems = await open(page, "/arena");
  const panel = page.getByRole("region", { name: "Registered experiments" });
  await expect(panel.getByText("12 × 2 = 24 runs", { exact: false })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Import (0)" })).toBeHidden();
  const before = await page.getByLabel("Batch").locator("option").count();
  await panel.getByRole("button", { name: "Run free replay" }).click();
  await expect(panel.getByRole("status")).toContainText("Replay stored as");
  await expect(page.getByLabel("Batch").locator("option")).toHaveCount(before + 1);
  await expect(page.getByRole("region", { name: "A vs B" }).getByText("10/12 = 83%")).toBeVisible();
  expect(problems).toEqual([]);
});
test("optimization lab: candidates from pasted text, preview, measured Pareto", async ({ page }) => {
  const problems = await open(page, "/optimize");
  const doc = "# Rules\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n";
  await page.getByRole("textbox", { name: "Optimization Lab" }).fill(doc);
  await page.getByRole("button", { name: "Find candidates" }).click();
  const card = page.getByRole("region", { name: "Remove exact duplicate instruction lines" });
  await expect(card.getByText("not tested")).toBeVisible();
  await card.getByRole("checkbox").check();
  await page.getByRole("button", { name: "Preview patched text (1)" }).click();
  const pre = page.getByLabel("Preview patched text", { exact: true });
  await expect(pre).toContainText("Never commit secrets or credentials.");
  await expect(page.getByRole("region", { name: "Read each file once per task" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Optimization Lab" })).toHaveValue(doc);
  await expect(page.getByText("★").first()).toBeVisible();
  expect(problems).toEqual([]);
});
test("no horizontal page scroll at phone width", async ({ page }) => {  await page.setViewportSize({ width: 375, height: 812 });
  await open(page);
  for (const path of ["/", "/sessions", "/profiler", "/waste?min=high", "/health", "/progress", "/prompt", "/arena", "/optimize", "/live", "/reports", "/graph"]) {
    await page.goto(`${base}${path}`);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    const over = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(over, path).toBeLessThanOrEqual(0);
  }
});

test("without a token the page explains what to do and reads no data", async ({ browser }) => {
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  let apiCalls = 0;
  page.on("request", (r) => {
    if (r.url().includes("/api/")) apiCalls++;
  });
  await page.goto(`${base}/`);
  await expect(page.getByText(/token-autopsy dashboard/)).toBeVisible();
  expect(apiCalls).toBe(0);
  await ctx.close();
});
