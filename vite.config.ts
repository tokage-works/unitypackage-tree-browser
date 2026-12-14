// 画面のビルド。出力は dist/（tauri.conf.json の frontendDist）
import { tmpdir } from "node:os";
import { join } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // Dropbox 内に依存のキャッシュを置くと、rename が EBUSY で失敗して画面が真っ白になる
  cacheDir: join(tmpdir(), "unitypackage-tree-browser-vite-cache"),
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // WebView2（Chromium）だけで動けばよい
    target: "chrome120",
  },
  test: {
    include: ["src/**/*.test.ts"],
  },
});
