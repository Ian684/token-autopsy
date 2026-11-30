import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Built files are embedded into the token-autopsy binary (crates/server/build.rs).
// No external URLs, no inline scripts (the server's CSP forbids them).
// `vite build --mode static-demo` builds the read-only online demo (GitHub
// Pages): served from a sub-path, it reads snapshots instead of the API
// (.env.static-demo sets VITE_STATIC_DEMO=1).
export default defineConfig(({ mode }) => ({
  base: mode === "static-demo" ? "./" : "/",
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  server: {
    // `pnpm dev` proxies the API to a running `token-autopsy dashboard --port 7777`.
    proxy: { "/api": "http://127.0.0.1:7777" },
  },
}));
