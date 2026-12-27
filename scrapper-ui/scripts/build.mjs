// Builds the gallery of parts into out/gallery, which opens from a file.
import { copyFile, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
await rm(at('out'), { recursive: true, force: true });
await build({
  entryPoints: [at('gallery/main.tsx')],
  outdir: at('out/gallery'),
  bundle: true,
  format: 'iife',
  platform: 'browser',
  jsx: 'automatic',
  loader: { '.woff2': 'file' },
  define: { 'process.env.NODE_ENV': '"production"' },
  logLevel: 'warning',
});
await copyFile(at('gallery/index.html'), at('out/gallery/index.html'));
