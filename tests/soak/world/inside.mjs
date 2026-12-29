// What the running app holds: the memory, windows and listeners of each of its programs. Only for
// an app that was started with `app.start({ open: true })`.
import { readdirSync } from 'node:fs';
import { until } from './waiting.mjs';

/** One line to a program or page of the app. `told` hears what it says unasked. */
export async function session(address, told) {
  const socket = new WebSocket(address);
  await new Promise((done, failed) => { socket.onopen = done; socket.onerror = () => failed(new Error(`no answer from ${address}`)); });
  const asked = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error, ...news } = JSON.parse(data);
    if (id === undefined) return told?.(news);
    const wait = asked.get(id);
    asked.delete(id);
    if (error) wait?.failed(new Error(error.message));
    else wait?.done(result);
  };
  return {
    ask: (method, params = {}) => new Promise((done, failed) => {
      asked.set(++last, { done, failed });
      socket.send(JSON.stringify({ id: last, method, params }));
    }),
    close: () => socket.close(),
  };
}
export const list = async (port) => (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const MiB = (bytes) => Math.round((bytes / 1024 / 1024) * 10) / 10;

/** The numbers of the app now, after it threw away what it no longer needs. */
export async function inside({ main, pages }, pid) {
  const [{ webSocketDebuggerUrl }] = await until('the program of the app', 30, () => list(main).catch(() => undefined));
  const program = await session(webSocketDebuggerUrl);
  const found = {};
  try {
    await program.ask('HeapProfiler.collectGarbage');
    const { result } = await program.ask('Runtime.evaluate', { returnByValue: true, expression: `(() => {
      const { heapUsed, external, arrayBuffers } = process.memoryUsage();
      const kinds = {};
      for (const kind of process.getActiveResourcesInfo()) kinds[kind] = (kinds[kind] ?? 0) + 1;
      return { heapUsed, external, arrayBuffers, kinds };
    })()` });
    const { heapUsed, external, arrayBuffers, kinds } = result.value;
    found.main = { heap: MiB(heapUsed), external: MiB(external), buffers: MiB(arrayBuffers), kinds };
  } finally {
    program.close();
  }
  if (process.platform === 'linux') found.main.files = readdirSync(`/proc/${pid}/fd`).length;
  for (const { type, url, webSocketDebuggerUrl: address } of await list(pages)) {
    if (type !== 'page') continue;
    const page = await session(address);
    try {
      await page.ask('HeapProfiler.collectGarbage');
      await page.ask('Performance.enable');
      const { metrics } = await page.ask('Performance.getMetrics');
      const of = (name) => metrics.find((one) => one.name === name)?.value ?? 0;
      found[url.startsWith('app:') ? 'screen' : 'instagram'] = { heap: MiB(of('JSHeapUsedSize')), nodes: of('Nodes'), listeners: of('JSEventListeners') };
      await page.ask('Performance.disable');
    } finally {
      page.close();
    }
  }
  return found;
}
