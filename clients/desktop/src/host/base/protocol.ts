import { isAbsolute, normalize } from 'node:path';
import type { Situation } from '../../../../../ui/src/words/words';
import { HOST, isPostAddress, profileAddress } from '../instagram/instagram';
import type { ProcessingStatus, Profile, Progress, Recovery } from './contracts';

export class ClientFault extends Error {
  constructor(
    readonly code:
      | 'protocol'
      | 'busy'
      | 'browser_quarantined'
      | 'cancelled'
      | 'timeout'
      | 'navigation_failed'
      | 'post_route_refused'
      | 'other_site'
      | 'account_switch_failed'
      | 'processing_failed'
      | 'stale_session'
      | 'unavailable'
      | 'configuration',
    /** What did not fit, for the log. It names a part, never what the part holds. */
    readonly detail = '',
  ) {
    super(code);
  }
}
export function object(value: unknown): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value))
    throw new ClientFault('protocol');
  return value as Record<string, unknown>;
}
export function exact(value: Record<string, unknown>, keys: string[]): void {
  const wrong = [
    ...keys.filter((key) => !Object.hasOwn(value, key)),
    ...Object.keys(value).filter((key) => !keys.includes(key)),
  ];
  if (wrong.length > 0) throw new ClientFault('protocol', `fields ${wrong.join(', ')}`);
}
export const integer = (value: unknown, max = Number.MAX_SAFE_INTEGER): value is number =>
  Number.isSafeInteger(value) && typeof value === 'number' && value >= 0 && value <= max;
export const username = (value: unknown): value is string =>
  typeof value === 'string' && /^[a-z0-9._]{1,30}$/.test(value) && value !== '.' && value !== '..';

function folderComponent(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    Buffer.byteLength(value) <= 255 &&
    value === value.trim() &&
    value === value.normalize('NFC') &&
    !value.endsWith('.') &&
    !/[<>:"/\\|?*\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/u.test(value) &&
    !/^(?:con|prn|aux|nul|clock\$|com[1-9]|lpt[1-9])(?:\.|$)/i.test(value) &&
    !/^\.instagram-(?:tmp|archive-id)$/iu.test(value)
  );
}
export const uuid = (value: unknown): value is string =>
  typeof value === 'string' &&
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(value) &&
  value !== '00000000-0000-0000-0000-000000000000';

/** Auxiliary diagnostics carry only closed scalar facts, never execution work. */
export interface TraceInput {
  v: 1;
  type: 'trace';
  stage: string;
  event: string;
  level: 'info' | 'warning' | 'error';
  context: Record<string, string | number>;
  facts: Record<string, string | number | boolean>;
  duration_ms?: number;
}

export function traceEnvelope(value: unknown): TraceInput {
  const frame = object(value);
  const keys = ['v', 'type', 'stage', 'event', 'level', 'context', 'facts'];
  if (Object.hasOwn(frame, 'duration_ms')) keys.push('duration_ms');
  exact(frame, keys);
  if (
    frame['v'] !== 1 ||
    frame['type'] !== 'trace' ||
    typeof frame['stage'] !== 'string' ||
    !/^[a-z_]{1,32}$/.test(frame['stage']) ||
    typeof frame['event'] !== 'string' ||
    !/^[a-z_]{1,32}$/.test(frame['event']) ||
    !['info', 'warning', 'error'].includes(String(frame['level']))
  )
    throw new ClientFault('protocol');
  const context = object(frame['context']);
  const facts = object(frame['facts']);
  if (Object.keys(context).length > 16 || Object.keys(facts).length > 64)
    throw new ClientFault('protocol');
  for (const [key, item] of Object.entries(context)) {
    if (['campaign_id', 'job_id', 'run_id', 'mutation_id'].includes(key)) {
      if (!uuid(item)) throw new ClientFault('protocol');
    } else if (key === 'profile') {
      if (!username(item) || String(item).toLowerCase() !== item) throw new ClientFault('protocol');
    } else if (key === 'shortcode') {
      if (typeof item !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(item))
        throw new ClientFault('protocol');
    } else if (
      !['slide', 'request_id', 'generation', 'document', 'invocation'].includes(key) ||
      !integer(item) ||
      (key === 'slide' && (item < 1 || item > 10000))
    )
      throw new ClientFault('protocol');
  }
  for (const [key, item] of Object.entries(facts)) {
    if (
      !/^[a-z_]{1,40}$/.test(key) ||
      !(
        typeof item === 'boolean' ||
        (typeof item === 'number' && Number.isSafeInteger(item)) ||
        (typeof item === 'string' && /^[a-z0-9_.-]{1,64}$/.test(item)) ||
        (key === 'misfit' && isPlace(item))
      )
    )
      throw new ClientFault('protocol');
  }
  if (Object.hasOwn(frame, 'duration_ms') && !integer(frame['duration_ms'], 86400000))
    throw new ClientFault('protocol');
  if (Buffer.byteLength(JSON.stringify(frame)) > 8192) throw new ClientFault('protocol');
  return frame as unknown as TraceInput;
}

/** A damaged diagnostic line cannot poison the primary stdout protocol. */
export class TraceLines {
  private buffer = Buffer.alloc(0);
  private skipping = false;
  /** `panicked` hears where the engine broke down. */
  constructor(private readonly panicked: (place: string, thread: string) => void = () => {}) {}
  *accept(chunk: Buffer): Generator<TraceInput | null> {
    let offset = 0;
    while (offset < chunk.length) {
      const newline = chunk.indexOf(10, offset);
      const end = newline < 0 ? chunk.length : newline;
      if (!this.skipping) {
        if (this.buffer.length + end - offset > 8192) {
          this.buffer = Buffer.alloc(0);
          this.skipping = true;
          yield null;
        } else this.buffer = Buffer.concat([this.buffer, chunk.subarray(offset, end)]);
      }
      if (newline < 0) break;
      if (!this.skipping && this.buffer.length > 0) {
        try {
          const value = parseStrict(this.buffer.toString('utf8'), 8193);
          const { type, place, thread } = object(value);
          if (type === 'trace') yield traceEnvelope(value);
          else if (type === 'panic') this.panicked(safeText(place, 1024), safeText(thread, 256));
        } catch {
          yield null;
        }
      }
      this.buffer = Buffer.alloc(0);
      this.skipping = false;
      offset = newline + 1;
    }
  }
  finish(): boolean {
    const partial = this.buffer.length > 0 || this.skipping;
    this.buffer = Buffer.alloc(0);
    this.skipping = false;
    return partial;
  }
}
export function safeText(value: unknown, limit: number): string {
  if (
    typeof value !== 'string' ||
    Buffer.byteLength(value) > limit ||
    /[\x00-\x1f\x7f]/.test(value)
  )
    throw new ClientFault('protocol');
  return value;
}
/** Bounded syntax pass rejects duplicate keys before JSON.parse can overwrite them. */
export function parseStrict(text: string, limit = 1_048_576): unknown {
  if (Buffer.byteLength(text) >= limit || !text) throw new ClientFault('protocol');
  let i = 0;
  const space = (): void => {
    while (/[\t\r\n ]/.test(text[i] ?? 'x')) i++;
  };
  const string = (): string => {
    if (text[i] !== '"') throw new ClientFault('protocol');
    const start = i++;
    while (i < text.length) {
      const c = text[i++];
      if (c === '"') return JSON.parse(text.slice(start, i)) as string;
      if (c === '\\') i++;
    }
    throw new ClientFault('protocol');
  };
  const value = (depth: number): void => {
    if (depth > 32) throw new ClientFault('protocol');
    space();
    const c = text[i];
    if (c === '"') {
      string();
      return;
    }
    if (c === '{') {
      i++;
      space();
      const keys = new Set<string>();
      if (text[i] === '}') {
        i++;
        return;
      }
      for (;;) {
        space();
        const key = string();
        if (keys.has(key) || keys.size >= 4096) throw new ClientFault('protocol');
        keys.add(key);
        space();
        if (text[i++] !== ':') throw new ClientFault('protocol');
        value(depth + 1);
        space();
        const next = text[i++];
        if (next === '}') return;
        if (next !== ',') throw new ClientFault('protocol');
      }
    }
    if (c === '[') {
      i++;
      space();
      if (text[i] === ']') {
        i++;
        return;
      }
      for (let count = 0; count < 10_000; count++) {
        value(depth + 1);
        space();
        const next = text[i++];
        if (next === ']') return;
        if (next !== ',') throw new ClientFault('protocol');
      }
      throw new ClientFault('protocol');
    }
    const start = i;
    while (i < text.length && !/[\s,\]}]/.test(text[i] ?? '')) i++;
    if (start === i) throw new ClientFault('protocol');
    const scalar: unknown = JSON.parse(text.slice(start, i));
    if (typeof scalar === 'number' && !Number.isFinite(scalar)) throw new ClientFault('protocol');
  };
  try {
    value(0);
    space();
    if (i !== text.length) throw new ClientFault('protocol');
    return JSON.parse(text) as unknown;
  } catch {
    throw new ClientFault('protocol');
  }
}
export class Lines {
  private buffer = Buffer.alloc(0);
  constructor(private readonly maximum = 1_048_576) {}
  accept(chunk: Buffer): string[] {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    const lines: string[] = [];
    for (;;) {
      const at = this.buffer.indexOf(10);
      if (at < 0) break;
      if (at === 0 || at >= this.maximum) throw new ClientFault('protocol');
      const line = this.buffer.subarray(0, at);
      const text = new TextDecoder('utf-8', { fatal: true }).decode(line);
      lines.push(text);
      this.buffer = this.buffer.subarray(at + 1);
    }
    if (this.buffer.length >= this.maximum) throw new ClientFault('protocol');
    return lines;
  }
  finish(): void {
    if (this.buffer.length !== 0) throw new ClientFault('protocol');
  }
}
export type Operation =
  | 'begin'
  | 'evaluate'
  | 'navigate'
  | 'reload'
  | 'replace'
  | 'close'
  | 'processing_readiness'
  | 'analyze_image'
  | 'inspect_image'
  | 'pace_facts';
export interface Request {
  v: 1;
  type: 'request';
  id: number;
  generation: number;
  op: Operation;
  args: Record<string, unknown>;
  timeout: number;
}
export function ownershipDocument(value: unknown): {
  url: string;
  profile: string;
  entry: 'direct' | 'profile_link' | 'profile_grid' | 'membership_check';
} {
  const binding = object(value);
  exact(binding, ['url', 'profile', 'entry']);
  const { url, profile, entry } = binding;
  if (
    typeof url !== 'string' ||
    !username(profile) ||
    (entry !== 'direct' &&
      entry !== 'profile_link' &&
      entry !== 'profile_grid' &&
      entry !== 'membership_check') ||
    (entry === 'profile_grid'
      ? url !== profileAddress(profile)
      : !isPostAddress(url))
  )
    throw new ClientFault('protocol');
  return { url, profile, entry };
}
export interface Result {
  v: 1;
  type: 'result';
  ok: boolean;
  /** For the log. */
  message: string;
  /** Why the work was not completed, for the owner. */
  situation?: Situation;
  /** Where a message of the server or to it broke its contract. For the log. */
  misfit?: string;
  summary: Record<string, number>;
}
/** The names of the fields that lead to it, never what stood in them. */
export const isPlace = (value: unknown): value is string =>
  typeof value === 'string' && /^[A-Za-z0-9_.:]{1,120}$/.test(value);
const cooldownReadiness = [
  'ready',
  'pending_processing',
  'temporarily_unverified',
  'blocked',
] as const;
export interface Catalog {
  profiles: Profile[];
  recovery: Recovery | null;
  saved_runs: Recovery[];
  can_save_current: boolean;
  cooldown_readiness: (typeof cooldownReadiness)[number];
}
export function request(
  frame: Record<string, unknown>,
  role: 'engine' | 'native' = 'engine',
): Request {
  exact(frame, ['v', 'type', 'id', 'generation', 'op', 'args', 'timeout']);
  if (
    frame['v'] !== 1 ||
    frame['type'] !== 'request' ||
    !integer(frame['id']) ||
    frame['id'] === 0 ||
    !integer(frame['generation']) ||
    typeof frame['timeout'] !== 'number' ||
    !Number.isFinite(frame['timeout']) ||
    frame['timeout'] < 0.1 ||
    frame['timeout'] > 600
  )
    throw new ClientFault('protocol');
  const op = frame['op'],
    a = object(frame['args']);
  if (
    typeof op !== 'string' ||
    ![
      'begin',
      'evaluate',
      'navigate',
      'reload',
      'replace',
      'close',
      'processing_readiness',
      'analyze_image',
      ...(role === 'native' ? ['inspect_image'] : ['pace_facts']),
    ].includes(op)
  )
    throw new ClientFault('protocol');
  if (
    ['processing_readiness', 'analyze_image', 'inspect_image', 'pace_facts'].includes(op) !==
    (frame['generation'] === 0)
  )
    throw new ClientFault('protocol');
  if (op === 'begin') {
    exact(a, ['profile']);
    if (!username(a['profile'])) throw new ClientFault('protocol');
  } else if (op === 'evaluate') {
    const guarded = Object.hasOwn(a, 'ownership_document');
    exact(a, guarded ? ['script', 'ownership_document'] : ['script']);
    if (!safeTextScript(a['script'])) throw new ClientFault('protocol');
    if (guarded) ownershipDocument(a['ownership_document']);
  } else if (op === 'navigate' || op === 'reload') {
    exact(a, ['url']);
    const u = new URL(safeText(a['url'], 4096));
    if (
      u.protocol !== 'https:' ||
      u.hostname !== HOST ||
      u.username ||
      u.password ||
      u.port ||
      u.search ||
      u.hash
    )
      throw new ClientFault('protocol');
  } else if (op === 'replace') {
    exact(a, ['previous_generation']);
    if (!integer(a['previous_generation']) || a['previous_generation'] === 0)
      throw new ClientFault('protocol');
  } else if (op === 'analyze_image' || op === 'inspect_image') {
    exact(a, [
      'path',
      'declared_mime',
      'expected_sha256',
      'expected_byte_size',
      ...(op === 'analyze_image' ? ['policy'] : []),
    ]);
    if (
      !isAbsolute(safeText(a['path'], 4096)) ||
      normalize(a['path'] as string) !== a['path'] ||
      typeof a['declared_mime'] !== 'string' ||
      ![
        'image/jpeg',
        'image/png',
        'image/webp',
        'image/avif',
        'image/heic',
        'image/heif',
        ...(op === 'inspect_image' ? ['application/octet-stream'] : []),
      ].includes(a['declared_mime']) ||
      typeof a['expected_sha256'] !== 'string' ||
      !/^[a-f0-9]{64}$/.test(a['expected_sha256']) ||
      !integer(a['expected_byte_size'], 52_428_800) ||
      a['expected_byte_size'] === 0 ||
      (op === 'analyze_image' && Buffer.byteLength(JSON.stringify(object(a['policy']))) > 262_144)
    )
      throw new ClientFault('protocol');
  } else exact(a, []);
  return frame as unknown as Request;
}
function safeTextScript(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && Buffer.byteLength(value) <= 900_000;
}
export function progress(value: unknown): Progress {
  const p = object(value),
    counters = [
      'discovered',
      'unresolved_count',
      'history_terminal',
      'posts_processed',
      'posts_deferred',
      'human',
      'uncertain',
      'non_human',
      'analysis_disabled',
      'analysis_errors',
      'saved',
      'filtered',
      'pending',
      'failed',
    ];
  const hasOwnershipSkips = Object.hasOwn(p, 'ownership_skipped_count');
  const hasAcquisitionSkips = Object.hasOwn(p, 'acquisition_skipped_count');
  const hasFolder = Object.hasOwn(p, 'folder');
  // Only a visit leaves posts for the next one, and an engine of before knows no visits. They are
  // none of the posts of the job: it is complete without them.
  const hasLeft = Object.hasOwn(p, 'posts_left');
  exact(p, [
    'profile',
    'phase',
    'profile_total',
    'scope_total',
    'coverage_closed',
    ...counters,
    ...(hasOwnershipSkips ? ['ownership_skipped_count', 'ownership_skipped'] : []),
    ...(hasAcquisitionSkips ? ['acquisition_skipped_count', 'acquisition_skipped'] : []),
    ...(hasFolder ? ['folder'] : []),
    ...(hasLeft ? ['posts_left'] : []),
  ]);
  const skipped = p['ownership_skipped_count'];
  const codes = p['ownership_skipped'];
  if (
    hasOwnershipSkips &&
    (!integer(skipped, 1e9) ||
      skipped === 0 ||
      !Array.isArray(codes) ||
      codes.length !== Math.min(Number(skipped), 500) ||
      codes.some((code) => typeof code !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(code)) ||
      new Set(codes).size !== codes.length)
  )
    throw new ClientFault('protocol');
  if (hasAcquisitionSkips) {
    const count = p['acquisition_skipped_count'],
      entries = p['acquisition_skipped'];
    if (
      !integer(count, 1e9) ||
      count === 0 ||
      !Array.isArray(entries) ||
      entries.length !== Math.min(Number(count), 500)
    )
      throw new ClientFault('protocol');
    const seen = new Set<string>();
    const reasons: Record<string, string> = {
      navigation: 'navigation_failed',
      publication: 'publication_unavailable',
      media: 'media_unavailable',
      carousel: 'carousel_incomplete',
      download: 'download_failed',
      analysis: 'analysis_failed',
    };
    for (const value of entries) {
      const skip = object(value);
      exact(skip, ['shortcode', 'stage', 'reason']);
      const code = skip['shortcode'],
        stage = skip['stage'];
      if (
        typeof code !== 'string' ||
        !/^[A-Za-z0-9_-]{1,64}$/.test(code) ||
        seen.has(code) ||
        (Array.isArray(codes) && codes.includes(code)) ||
        typeof stage !== 'string' ||
        (stage === 'membership'
          ? skip['reason'] !== 'membership_unverified' &&
            skip['reason'] !== 'membership_unavailable'
          : !Object.hasOwn(reasons, stage) || skip['reason'] !== reasons[stage])
      )
        throw new ClientFault('protocol');
      seen.add(code);
    }
  }
  if (
    !username(p['profile']) ||
    (hasFolder && !folderComponent(p['folder'])) ||
    typeof p['coverage_closed'] !== 'boolean' ||
    typeof p['phase'] !== 'string' ||
    ![
      'preparing',
      'discovery',
      'posts',
      'download',
      'analysis',
      'upload',
      'verification',
      'completed',
      'stopped',
      'needs_attention',
    ].includes(p['phase']) ||
    counters.some((k) => !integer(p[k], 1e9)) ||
    (hasLeft && !integer(p['posts_left'], 1e9)) ||
    ['profile_total', 'scope_total'].some((k) => p[k] !== null && !integer(p[k], 1e9))
  )
    throw new ClientFault('protocol');
  const q = p as unknown as Progress,
    completed =
      q.history_terminal +
      q.posts_processed +
      (q.ownership_skipped_count ?? 0) +
      (q.acquisition_skipped_count ?? 0);
  if (
    q.analysis_errors > q.human + q.uncertain + q.non_human + q.analysis_disabled ||
    (q.scope_total === null
      ? completed + q.posts_deferred + q.unresolved_count !== 0 || q.coverage_closed
      : completed + q.posts_deferred + q.unresolved_count > q.scope_total) ||
    (q.coverage_closed && q.unresolved_count !== 0) ||
    (q.phase === 'completed' &&
      (!q.coverage_closed ||
        q.scope_total === null ||
        completed !== q.scope_total ||
        q.posts_deferred !== 0 ||
        q.pending !== 0 ||
        q.failed !== 0))
  )
    throw new ClientFault('protocol');
  return q;
}
export function processing(value: unknown): ProcessingStatus {
  const snapshot = object(value);
  exact(snapshot, ['provider', 'confidence_threshold', 'uncertain_threshold', 'device']);
  const lower = snapshot['uncertain_threshold'];
  if (
    typeof snapshot['provider'] !== 'string' ||
    !['onnx_cpu', 'onnx_cuda', 'onnx_coreml'].includes(snapshot['provider']) ||
    (snapshot['confidence_threshold'] !== null &&
      (typeof snapshot['confidence_threshold'] !== 'number' ||
        !Number.isFinite(snapshot['confidence_threshold']) ||
        snapshot['confidence_threshold'] <= 0 ||
        snapshot['confidence_threshold'] > 1)) ||
    (lower !== null &&
      (typeof lower !== 'number' ||
        !(lower > 0) ||
        snapshot['confidence_threshold'] === null ||
        lower >= snapshot['confidence_threshold'])) ||
    (snapshot['device'] !== null &&
      (typeof snapshot['device'] !== 'string' || !['auto', 'cpu'].includes(snapshot['device']))) ||
    (snapshot['device'] === null) !== (snapshot['confidence_threshold'] === null) ||
    (snapshot['device'] === 'cpu' && snapshot['provider'] !== 'onnx_cpu')
  )
    throw new ClientFault('protocol');
  return snapshot as unknown as ProcessingStatus;
}
function recovery(value: unknown): Recovery {
  const r = object(value);
  exact(r, ['profile_username', 'campaign_id', 'job_id', 'disposition']);
  if (
    (r['profile_username'] !== null && !username(r['profile_username'])) ||
    !uuid(r['campaign_id']) ||
    (r['job_id'] !== null && !uuid(r['job_id'])) ||
    typeof r['disposition'] !== 'string' ||
    !['resumable', 'retryable_failed', 'cancelled', 'needs_attention'].includes(r['disposition'])
  )
    throw new ClientFault('protocol', 'recovery');
  return r as unknown as Recovery;
}
export function catalog(frame: Record<string, unknown>): Catalog {
  exact(frame, [
    'v',
    'type',
    'profiles',
    'recovery',
    'saved_runs',
    'can_save_current',
    'cooldown_readiness',
  ]);
  const readiness = cooldownReadiness.find((state) => state === frame['cooldown_readiness']);
  if (
    frame['v'] !== 1 ||
    frame['type'] !== 'profiles' ||
    readiness === undefined ||
    !Array.isArray(frame['profiles']) ||
    frame['profiles'].length > 10_000 ||
    !Array.isArray(frame['saved_runs']) ||
    frame['saved_runs'].length > 768 ||
    typeof frame['can_save_current'] !== 'boolean'
  )
    throw new ClientFault('protocol', 'profiles frame');
  let prior = 0;
  const names = new Set<string>();
  const profiles = frame['profiles'].map((v) => {
    const p = object(v);
    const hasFolder = Object.hasOwn(p, 'folder');
    exact(p, hasFolder ? ['id', 'username', 'folder'] : ['id', 'username']);
    if (
      !integer(p['id']) ||
      p['id'] <= prior ||
      !username(p['username']) ||
      (hasFolder && !folderComponent(p['folder'])) ||
      names.has(p['username'])
    )
      throw new ClientFault('protocol', 'profile');
    prior = p['id'];
    names.add(p['username']);
    return p as unknown as Profile;
  });
  const current = frame['recovery'] === null ? null : recovery(frame['recovery']),
    saved = frame['saved_runs'].map(recovery),
    ids = new Set<string>();
  for (const r of [...(current ? [current] : []), ...saved]) {
    if (ids.has(r.campaign_id)) throw new ClientFault('protocol', 'the same run twice');
    ids.add(r.campaign_id);
  }
  // A run over all profiles has no profile here, and it waits and goes on like any other.
  if (
    readiness !== 'blocked' &&
    (current === null ||
      current.job_id === null ||
      (readiness === 'temporarily_unverified'
        ? current.disposition !== 'needs_attention'
        : current.disposition !== 'resumable'))
  )
    throw new ClientFault('protocol', `${readiness} does not fit the present run`);
  return {
    profiles,
    recovery: current,
    saved_runs: saved,
    can_save_current: frame['can_save_current'],
    cooldown_readiness: readiness,
  };
}
