import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

const backend = "http://127.0.0.1:5174";
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  server: {
    host: "localhost",
    port: 5173,
    strictPort: true,
    proxy: {
      "/api": { target: backend, changeOrigin: true },
      "/ws": {
        target: backend,
        changeOrigin: true,
        ws: true,
        configure(proxy) {
          proxy.on("proxyReqWs", (request, req) => {
            if (req.headers.origin === "http://localhost:5173")
              request.setHeader("origin", backend);
          });
        },
      },
    },
  },
  build: {
    outDir: "../crates/dashboard/src/dist",
    emptyOutDir: true,
    license: { fileName: "licenses.md" },
    rollupOptions: {
      output: { entryFileNames: "dashboard.js", assetFileNames: "dashboard.[ext]" },
    },
  },
  test: { environment: "jsdom", include: ["src/**/*.test.{ts,tsx}"] },
});
