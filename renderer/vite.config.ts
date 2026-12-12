import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  // Tauri 以 tauri://localhost 加载本地文件，必须用相对路径，
  // 否则 /assets/xxx 会被解析到协议根目录而 404
  base: "./",
  plugins: [react()],
  resolve: {
    // 用 "/src" 而非 node:url，避免为一个别名引入 @types/node
    alias: {
      "@": "/src",
    },
  },
  // Tauri 需要固定端口，且不清屏（否则会吞掉 cargo 的输出）
  server: {
    port: 5173,
    strictPort: true,
  },
  clearScreen: false,
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "chrome110",
  },
});
