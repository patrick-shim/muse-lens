import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { PROBE_PARTS, readProbe } from '../../shared/Browser/read-probe.mjs';

// The engine embeds the probe of the Instagram page when it is compiled. An older engine
// beside a new app would read the page with older rules, so a package is refused then.
export async function verifyBrowserProbeBinding({
  engine,
  source = PROBE_PARTS,
  execute = execFileSync,
}) {
  let sourceDigest;
  try {
    sourceDigest = createHash('sha256').update(readProbe(source)).digest('hex');
  } catch {
    throw Error('Browser probe source is unavailable.');
  }

  let output;
  try {
    output = execute(engine, ['--browser-probe-sha256'], {
      encoding: 'utf8',
      timeout: 5000,
      killSignal: 'SIGKILL',
      maxBuffer: 65,
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });
  } catch {
    throw Error('Embedded browser probe identity command failed.');
  }
  if (typeof output !== 'string' || output.length !== 65 || !/^[0-9a-f]{64}\n$/.test(output))
    throw Error('Embedded browser probe identity is malformed.');
  if (output.slice(0, -1) !== sourceDigest)
    throw Error('Embedded browser probe does not match current source.');
}
