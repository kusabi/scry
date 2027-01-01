import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { scry } from "./dev.ts";

export default defineConfig({
  plugins: [react(), scry()],
  // Errors of the Rust side stay in sight.
  clearScreen: false,
  build: { target: "chrome120" },
  server: {
    host: "127.0.0.1",
    // The same as in tauri.conf.json.
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/gen/**"],
      // Else a file that is still being written shows as an empty one, and stays so.
      awaitWriteFinish: { stabilityThreshold: 60, pollInterval: 20 },
    },
  },
});
