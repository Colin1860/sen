import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // Monaco is large; it is served from the local binary, never over a network.
    chunkSizeWarningLimit: 6000,
  },
});
