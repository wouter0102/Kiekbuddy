import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// Single source of truth for the version shown in the browser mock.
const tauriConf = JSON.parse(
  readFileSync(new URL('../crates/kiekbuddy-desktop/tauri.conf.json', import.meta.url), 'utf-8'),
) as { version: string };

// Tauri expects a fixed dev port; the same build also runs in a normal browser
// with the built-in mock backend for design review and Linux development.
export default defineConfig({
  plugins: [svelte()],
  define: { __APP_VERSION__: JSON.stringify(tauriConf.version) },
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: { target: 'es2022', outDir: 'dist', emptyOutDir: true },
});
