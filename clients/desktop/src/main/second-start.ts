// The app is opened while it already runs, or another copy of it with the same data. Chromium
// then asks the first one to show itself, and ends it by force when it does not answer for
// twenty seconds. That would break off a collection, so a first one that is only slow is found
// here before, over the channel of the command line, and is left alone.
import { readFileSync } from 'node:fs';
import { connect } from 'node:net';
import { join } from 'node:path';

const PATIENCE = 10_000;

/** Whether an app runs with this private folder that takes the question but does not answer. */
export async function runsSilently(folder: string, patience = PATIENCE): Promise<boolean> {
  let known: { address?: unknown; token?: unknown };
  try {
    known = JSON.parse(readFileSync(join(folder, 'Control', 'control.json'), 'utf8')) as typeof known;
  } catch {
    return false;
  }
  const { address, token } = known;
  if (typeof address !== 'string') return false;
  return new Promise((done) => {
    const socket = connect(address);
    const end = (silent: boolean) => {
      clearTimeout(timer);
      socket.destroy();
      done(silent);
    };
    const timer = setTimeout(() => end(true), patience);
    // Left by an app that was killed: nobody is there.
    socket.on('error', () => end(false));
    socket.on('close', () => end(false));
    socket.on('data', () => end(false));
    socket.on('connect', () => socket.write(`${JSON.stringify({ token, ask: 'view' })}\n`));
  });
}
