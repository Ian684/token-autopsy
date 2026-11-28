import { spawn } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const STATE_FILE = join(here, ".server.json");

function binary(): string {
  if (process.env.TOKEN_AUTOPSY_BIN) return process.env.TOKEN_AUTOPSY_BIN;
  const exe = process.platform === "win32" ? "token-autopsy.exe" : "token-autopsy";
  for (const profile of ["release", "debug"]) {
    const p = join(here, "..", "..", "..", "target", profile, exe);
    if (existsSync(p)) return p;
  }
  throw new Error("token-autopsy binary not found; run `cargo build --release -p token-autopsy` first");
}

/** Starts the demo dashboard on a free port and records its URL + token. */
export default async function globalSetup() {
  const child = spawn(binary(), ["dashboard", "--demo", "--port", "0"], { stdio: ["ignore", "pipe", "pipe"] });
  const url = await new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("dashboard did not start in 20s")), 20_000);
    let buf = "";
    child.stdout.on("data", (d: Buffer) => {
      buf += d.toString();
      const m = /(http:\/\/127\.0\.0\.1:\d+\/#token=[0-9a-f]+)/.exec(buf);
      if (m?.[1]) {
        clearTimeout(timer);
        resolve(m[1]);
      }
    });
    child.on("exit", (code) => reject(new Error(`dashboard exited early (${code})`)));
  });
  const [base, token] = url.split("/#token=");
  writeFileSync(STATE_FILE, JSON.stringify({ base, token }));
  return async () => {
    child.kill();
  };
}
