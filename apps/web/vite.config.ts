import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Built files are embedded into the agentdoctor binary (crates/server/build.rs).
// No external URLs, no inline scripts (the server's CSP forbids them).
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  server: {
    // `pnpm dev` proxies the API to a running `agentdoctor dashboard --port 7777`.
    proxy: { "/api": "http://127.0.0.1:7777" },
  },
});
