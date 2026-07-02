import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const backend = 'http://127.0.0.1:8080';

export default defineConfig({
  plugins: [svelte()],
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      '/control': backend,
      '/control-all': backend,
      '/set-brightness-all': backend,
      '/set-color-all': backend,
      '/get-states': backend,
      '/get-devices': backend,
      '/get-locks': backend,
      '/get-selections': backend,
      '/toggle-lock': backend,
      '/toggle-select': backend,
      '/sunset-status': backend,
      '/sunset-timeline': backend,
      '/sunset-override': backend,
      '/sunset-toggle': backend
    }
  },
  preview: {
    port: 4173,
    strictPort: true
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts']
  }
});
