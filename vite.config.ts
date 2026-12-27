import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath } from "node:url";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;
// @ts-expect-error process is a nodejs global
const platform = process.env.TAURI_ENV_PLATFORM;
const bundleWebm = platform !== "android" && platform !== "ios" && platform !== "darwin";
const bundleMp4 = platform !== "windows" && platform !== "android";

function conditionalVideoAssets() {
  const splashId = "virtual:splash-videos";
  const onboardingId = "virtual:onboarding-videos";
  return {
    name: "lfmusic-conditional-videos",
    resolveId(id: string) {
      if (id === splashId || id === onboardingId) return "\0" + id;
    },
    load(id: string) {
      if (id === "\0" + splashId) {
        return [
          bundleWebm ? `import webm from "/src/assets/splash_screen_dark.webm";` : `const webm = undefined;`,
          bundleMp4 ? `import mp4 from "/src/assets/splash_screen_dark.mp4";` : `const mp4 = undefined;`,
          `export default { webm, mp4 };`,
        ].join("\n");
      }
      if (id === "\0" + onboardingId) {
        const parts: string[] = [];
        if (bundleWebm) {
          parts.push(`const w = import.meta.glob("/src/assets/onboarding/*.webm", { eager: true, query: "?url", import: "default" });`);
        } else {
          parts.push(`const w = {};`);
        }
        if (bundleMp4) {
          parts.push(`const m = import.meta.glob("/src/assets/onboarding/*.mp4", { eager: true, query: "?url", import: "default" });`);
        } else {
          parts.push(`const m = {};`);
        }
        parts.push(`export default { ...w, ...m };`);
        return parts.join("\n");
      }
    },
  };
}

export default defineConfig(async ({ command }) => ({
  plugins: [vue(), conditionalVideoAssets()],

  resolve: {
    alias: command === "serve" ? [
      // App invokes go through a wrapper that dev mode can hook (src/utils/tauriCore.ts).
      {
        find: /^@tauri-apps\/api\/core$/,
        replacement: fileURLToPath(new URL("./src/utils/tauriCore.ts", import.meta.url)),
      },
    ] : [],
  },

  build: {
    // WebView2 / WKWebView are modern engines: no legacy transpiling.
    target:
      process.env.TAURI_ENV_PLATFORM === "windows" || process.env.TAURI_ENV_PLATFORM === "android"
        ? "chrome105"
        : "safari13",
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },

  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: true,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
