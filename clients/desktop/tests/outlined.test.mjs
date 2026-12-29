// The person stays in view, whatever the shape of the photo.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const { outputFiles } = await build({ entryPoints: [fileURLToPath(new URL('../src/renderer/collect/OutlinedPhoto.tsx', import.meta.url))], bundle: true, write: false, format: 'esm', jsx: 'automatic', external: ['react', 'react/jsx-runtime'] });
const { writeFileSync, rmSync } = await import('node:fs');
const file = new URL('../out/test/outlined.mjs', import.meta.url);
writeFileSync(file, outputFiles[0].text);
const { placed } = await import(file.href);
rmSync(file);
const PLACE = { width: 246, height: 330 };

test('the place is filled, and the person is in view', () => {
  for (const [photo, outline] of [
    [{ width: 1080, height: 1350 }, [0.1, 0.02, 0.8, 0.98]],
    [{ width: 1080, height: 1920 }, [0.2, 0.7, 0.4, 0.28]],
    [{ width: 1080, height: 1920 }, [0.1, 0.05, 0.8, 0.95]],
    [{ width: 1920, height: 1080 }, [0.75, 0.2, 0.2, 0.8]],
    [{ width: 1080, height: 1080 }, undefined],
  ]) {
    const at = placed(photo, PLACE, outline);
    assert.ok(at.left <= 0 && at.top <= 0 && at.left + at.width >= PLACE.width - 0.01 && at.top + at.height >= PLACE.height - 0.01);
    assert.ok(Math.abs(at.width / at.height - photo.width / photo.height) < 1e-9);
    if (!outline) continue;
    const [x, y, w] = outline;
    assert.ok(at.top + y * at.height >= 0, 'the head is not cut');
    const middle = at.left + (x + w / 2) * at.width;
    assert.ok(middle > 0 && middle < PLACE.width);
  }
});
