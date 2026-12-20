import { defineConfig } from 'vite';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export default defineConfig({
  build: {
    lib: {
      entry: fileURLToPath(new URL('./src/widget.ts', import.meta.url)),
      name: 'HoponWidget',
      formats: ['iife'],
      fileName: () => 'newsletter-widget.js',
    },
    target: 'es2020',
  },
  plugins: [{
    name: 'demo-page',
    buildStart() {
      this.addWatchFile(fileURLToPath(new URL('./demo.html', import.meta.url)));
    },
    generateBundle() {
      this.emitFile({
        type: 'asset',
        fileName: 'demo.html',
        source: readFileSync(new URL('./demo.html', import.meta.url), 'utf8'),
      });
    },
  }],
});
