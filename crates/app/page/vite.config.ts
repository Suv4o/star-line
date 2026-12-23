import { defineConfig } from "vite";

export default defineConfig({
  build: {
    // What Tauri uses on each system: Safari's engine on macOS and Linux, and Edge's on Windows.
    target: ["safari18", "chrome120"],
    // The window only allows files of its own, and no data inside other files.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
});
