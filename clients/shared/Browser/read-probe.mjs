// The script that reads a page of Instagram, for tests and packages. Its parts in `probe/` are one
// script, joined in the order of their names. The engine embeds the same ones (`host_files.rs`).
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const PROBE_PARTS = fileURLToPath(new URL('./probe/', import.meta.url));

export const readProbe = (folder = PROBE_PARTS) =>
  readdirSync(folder)
    .filter((name) => name.endsWith('.js'))
    .sort()
    .map((name) => readFileSync(join(folder, name), 'utf8'))
    .join('');
