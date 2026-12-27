import { spawn } from 'node:child_process';
import type { AutomaticCaptionSettings, CaptionPlan } from '../contracts';
import { ClientFault, exact, object } from '../protocol';

/** What the settings begin with. Only this computer can start without a saved destination. */
const LOCAL = { origin: 'http://127.0.0.1:11434', model: 'qwen4:35b-a3b' };

/** Until the owner saves others: this computer, or nothing that may be used in a test. */
export const defaultRouting = (local = true): AutomaticCaptionSettings => ({
  enabled: true,
  threshold: null,
  targets: [0, 1, 2].map((id) => ({
    id,
    ...(id === 0 ? LOCAL : { origin: '', model: '' }),
    digest: '',
    approved: local && id === 0,
  })),
});
export function routingSettings(value: unknown): AutomaticCaptionSettings {
  const s = object(value);
  exact(s, ['enabled', 'threshold', 'targets']);
  if (
    typeof s['enabled'] !== 'boolean' ||
    !(
      s['threshold'] === null ||
      (Number.isInteger(s['threshold']) &&
        Number(s['threshold']) > 0 &&
        Number(s['threshold']) <= 300)
    ) ||
    !Array.isArray(s['targets']) ||
    s['targets'].length !== 3
  )
    throw new ClientFault('configuration');
  const targets = s['targets'].map((value, id) => {
    const t = object(value);
    exact(t, ['id', 'origin', 'model', 'digest', 'approved']);
    if (
      t['id'] !== id ||
      typeof t['origin'] !== 'string' ||
      typeof t['model'] !== 'string' ||
      typeof t['digest'] !== 'string' ||
      typeof t['approved'] !== 'boolean'
    )
      throw new ClientFault('configuration');
    if (t['origin']) {
      const u = new URL(t['origin']);
      const host = u.hostname;
      const numeric =
        /^(?:[0-9]{1,3}\.){3}[0-9]{1,3}$/.test(host) &&
        host.split('.').every((part) => Number(part) <= 255);
      const privateHost = numeric && /^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.)/.test(host);
      if (
        u.origin !== t['origin'] ||
        u.username ||
        u.password ||
        !['http:', 'https:'].includes(u.protocol) ||
        !(['127.0.0.1', '[::1]'].includes(host) || privateHost) ||
        !/^[^\s\x00-\x1f]{1,128}$/.test(t['model']) ||
        !(
          /^(sha256:)?[a-f0-9]{64}$/.test(t['digest']) ||
          (t['digest'] === '' &&
            (!t['approved'] ||
              (t['origin'] === LOCAL.origin && t['model'] === LOCAL.model)))
        )
      )
        throw new ClientFault('configuration');
    } else if (t['approved']) throw new ClientFault('configuration');
    return {
      id,
      origin: t['origin'],
      model: t['model'],
      digest: t['digest'],
      approved: t['approved'],
    };
  });
  return { enabled: s['enabled'], threshold: s['threshold'] as number | null, targets };
}

export function discoverRoutes(
  engine: string,
  dir: string,
  settings: AutomaticCaptionSettings,
): Promise<
  CaptionPlan & { targets: { id: number; origin: string; model: string; digest: string }[] }
> {
  return new Promise((resolve, reject) => {
    const child = spawn(engine, ['--caption-plan'], {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    let bytes = '';
    const timer = setTimeout(() => {
      child.kill();
      reject(new ClientFault('timeout'));
    }, 75_000);
    child.stdout.on('data', (data: Buffer) => {
      bytes += data.toString('utf8');
      if (bytes.length > 32768) child.kill();
    });
    child.once('error', () => {
      clearTimeout(timer);
      reject(new ClientFault('unavailable'));
    });
    child.once('close', (code) => {
      clearTimeout(timer);
      try {
        if (code !== 0 || bytes.length > 32768) throw new Error();
        const p = object(JSON.parse(bytes));
        exact(p, ['order', 'observations', 'targets']);
        const ids = settings.targets.filter((t) => t.approved).map((t) => t.id);
        if (
          !Array.isArray(p['order']) ||
          p['order'].some((id) => !ids.includes(id as number)) ||
          new Set(p['order']).size !== p['order'].length ||
          !Array.isArray(p['observations']) ||
          !Array.isArray(p['targets'])
        )
          throw new Error();
        const pinned = p['targets'].map((value) => {
          const t = object(value);
          exact(t, ['id', 'origin', 'model', 'digest']);
          const source = settings.targets.find(
            (source) => source.id === t['id'] && source.approved,
          );
          if (
            !source ||
            source.origin !== t['origin'] ||
            source.model !== t['model'] ||
            typeof t['digest'] !== 'string' ||
            (source.digest
              ? source.digest !== t['digest']
              : !(source.origin === LOCAL.origin && source.model === LOCAL.model))
          )
            throw new Error();
          return t;
        });
        resolve({ ...p, targets: pinned } as unknown as CaptionPlan & {
          targets: { id: number; origin: string; model: string; digest: string }[];
        });
      } catch {
        reject(new ClientFault('configuration'));
      }
    });
    child.stdin.on('error', () => {});
    child.stdin.end(
      JSON.stringify({
        dir,
        targets: settings.targets.filter((t) => t.approved).map(({ approved: _, ...t }) => t),
        threshold: settings.threshold,
      }),
    );
  });
}

export function lookupModel(engine: string, origin: string, model: string): Promise<string> {
  // Reuse exact numeric origin validation with no photo-transfer approval.
  const candidate = defaultRouting();
  candidate.targets[0] = { id: 0, origin, model, digest: '', approved: false };
  routingSettings(candidate);
  return new Promise((resolve, reject) => {
    const child = spawn(engine, ['--caption-model'], {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    let bytes = '';
    const timer = setTimeout(() => {
      child.kill();
      reject(new ClientFault('timeout'));
    }, 5_000);
    child.stdout.on('data', (data: Buffer) => {
      bytes += data.toString('utf8');
      if (bytes.length > 4096) child.kill();
    });
    child.once('error', () => {
      clearTimeout(timer);
      reject(new ClientFault('unavailable'));
    });
    child.once('close', (code) => {
      clearTimeout(timer);
      try {
        const value = object(JSON.parse(bytes));
        exact(value, ['digest']);
        if (
          code !== 0 ||
          typeof value['digest'] !== 'string' ||
          !/^(sha256:)?[a-f0-9]{64}$/i.test(value['digest'])
        )
          throw new Error();
        resolve(value['digest']);
      } catch {
        reject(new ClientFault('configuration'));
      }
    });
    child.stdin.on('error', () => {});
    child.stdin.end(JSON.stringify({ origin, model }));
  });
}
