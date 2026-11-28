// Records screenshots of the real binary's Web Studio on DEMO data (synthetic,
// reads none of your files). Usage, from apps/web (Playwright installed there):
//   node ../../scripts/demo-gif/record.mjs OUT_DIR
// then: python scripts/demo-gif/stitch.py OUT_DIR docs/images/demo.gif
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { createRequire } from "node:module";

// Resolve Playwright from the current directory (apps/web), not this file.
const { chromium } = createRequire(resolve("package.json"))("@playwright/test");

const out = resolve(process.argv[2] ?? "demo-frames");
mkdirSync(out, { recursive: true });
const exe = process.platform === "win32" ? "token-autopsy.exe" : "token-autopsy";
const bin = process.env.TOKEN_AUTOPSY_BIN ?? resolve("../../target/release", exe);

const child = spawn(bin, ["dashboard", "--demo", "--port", "0"], { stdio: ["ignore", "pipe", "inherit"] });
const url = await new Promise((ok, fail) => {
  let buf = "";
  child.stdout.on("data", (d) => {
    buf += d.toString();
    const m = /(http:\/\/127\.0\.0\.1:\d+)\/#token=([0-9a-f]+)/.exec(buf);
    if (m) ok({ base: m[1], token: m[2] });
  });
  child.on("exit", (c) => fail(new Error(`dashboard exited (${c})`)));
});

const channel = process.platform === "win32" && !process.env.CI ? "msedge" : undefined;
const browser = await chromium.launch({ channel, args: ["--lang=en-US"] });
const page = await browser.newPage({ viewport: { width: 1440, height: 810 }, locale: "en-US" });
await page.addInitScript(() => localStorage.setItem("token-autopsy.lang", "en"));
let n = 0;
const shot = async (caption) => {
  await page.waitForTimeout(700);
  const f = join(out, `${String(++n).padStart(2, "0")}.png`);
  await page.screenshot({ path: f });
  console.log(f, caption);
};

try {
  await page.goto(`${url.base}/#token=${url.token}`);
  await page.getByRole("heading", { level: 1 }).waitFor();
  await shot("overview");
  await page.getByRole("button", { name: "Token Profiler", exact: true }).click();
  await page.locator(".icicle button").first().waitFor();
  await shot("profiler");
  await page.locator(".icicle button", { hasText: "mix_storm_then_loop" }).first().click();
  await shot("profiler zoomed into a session");
  await page.getByRole("button", { name: "Waste Inspector", exact: true }).click();
  await page.getByRole("heading", { level: 1 }).waitFor();
  await shot("waste findings with evidence");
  await page.goto(`${url.base}/graph?session=mix_storm_then_loop`);
  await page.locator("svg.graph .gnode").first().click();
  await shot("behavior graph");
  await page.getByRole("button", { name: "Agent Arena", exact: true }).click();
  await page.getByRole("heading", { level: 1 }).waitFor();
  await shot("agent arena");
  await page.getByRole("button", { name: "Reports & Wrapped", exact: true }).click();
  await page.getByLabel("Period").selectOption("all");
  await page.getByRole("img", { name: /Share card/ }).waitFor();
  await shot("wrapped share card");
} finally {
  await browser.close();
  child.kill();
}
