import { constants } from 'node:fs';
import { lstat, open, readdir, rename, unlink } from 'node:fs/promises';
import type { FileHandle } from 'node:fs/promises';
import { isAbsolute, join, parse, resolve, sep } from 'node:path';
import type { TraceStatus } from './contracts';
import { isPlace, parseStrict, traceEnvelope, type TraceInput } from './protocol';
import type { PrivateFiles } from './system';

export type { TraceInput } from './protocol';

/** Windows has no such flag, so links are looked for beside it. */
const NO_LINK = constants.O_NOFOLLOW ?? 0;
const LIMIT = 16 * 1024 * 1024;
const SEGMENT = 2 * 1024 * 1024;
const QUEUE_LIMIT = 256 * 1024;
const RING_LIMIT = 64 * 1024;
const buckets = {
  events: ['events-0.ndjson', 'events-1.ndjson', 'events-2.ndjson', 'events-3.ndjson'],
  failures: ['failures-0.ndjson', 'failures-1.ndjson'],
  context: ['context-0.ndjson', 'context-1.ndjson'],
} as const;
const names: string[] = Object.values(buckets).flat();
type Rule =
  | { kind: 'uuid' | 'profile' | 'shortcode' | 'boolean' | 'place' }
  | { kind: 'integer'; min: number; max: number }
  | { kind: 'enum'; values: Set<string> };
interface Contract {
  stages: Set<string>;
  events: Set<string>;
  levels: Set<string>;
  context: Map<string, Rule>;
  facts: Map<string, Rule>;
}
interface Queued {
  bytes: Buffer;
  preceding: Buffer[];
  cost: number;
  priority: boolean;
}

function record(value: unknown): Record<string, unknown> {
  if (
    value === null ||
    typeof value !== 'object' ||
    Array.isArray(value) ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  )
    throw Error('trace_shape');
  const result: Record<string, unknown> = Object.create(null);
  for (const key of Object.keys(value)) {
    const descriptor = Object.getOwnPropertyDescriptor(value, key);
    if (!descriptor || !Object.hasOwn(descriptor, 'value')) throw Error('trace_accessor');
    result[key] = descriptor.value;
  }
  return result;
}
function exact(value: Record<string, unknown>, keys: string[]): void {
  if (Object.keys(value).sort().join('\0') !== keys.sort().join('\0')) throw Error('trace_shape');
}
function words(value: unknown): string[] {
  if (
    !Array.isArray(value) ||
    value.length === 0 ||
    value.length > 256 ||
    value.some((item) => typeof item !== 'string' || !/^[a-z0-9_.-]{1,64}$/.test(item)) ||
    new Set(value).size !== value.length
  )
    throw Error('trace_contract');
  return value as string[];
}
function addRules(target: Map<string, Rule>, group: unknown, kind: Rule['kind']): void {
  const items =
    kind === 'integer' || kind === 'enum'
      ? record(group)
      : Object.fromEntries(words(group).map((key) => [key, null]));
  for (const [key, value] of Object.entries(items)) {
    if (!/^[a-z_]{1,40}$/.test(key) || target.has(key)) throw Error('trace_contract');
    if (kind === 'integer') {
      if (
        !Array.isArray(value) ||
        value.length !== 2 ||
        !value.every(Number.isSafeInteger) ||
        value[0] > value[1]
      )
        throw Error('trace_contract');
      target.set(key, { kind, min: value[0] as number, max: value[1] as number });
    } else if (kind === 'enum') target.set(key, { kind, values: new Set(words(value)) });
    else target.set(key, { kind });
  }
}
function contract(value: unknown): Contract {
  const source = record(value);
  exact(source, ['format', 'max_frame_bytes', 'stages', 'events', 'levels', 'context', 'facts']);
  if (source['format'] !== 1 || source['max_frame_bytes'] !== 8192) throw Error('trace_contract');
  const context = record(source['context']),
    facts = record(source['facts']);
  exact(context, ['uuid', 'profile', 'shortcode', 'integers']);
  exact(facts, ['booleans', 'integers', 'enums', 'places']);
  const result: Contract = {
    stages: new Set(words(source['stages'])),
    events: new Set(words(source['events'])),
    levels: new Set(words(source['levels'])),
    context: new Map(),
    facts: new Map(),
  };
  for (const kind of ['uuid', 'profile', 'shortcode'] as const)
    addRules(result.context, context[kind], kind);
  addRules(result.context, context['integers'], 'integer');
  addRules(result.facts, facts['booleans'], 'boolean');
  addRules(result.facts, facts['integers'], 'integer');
  addRules(result.facts, facts['enums'], 'enum');
  addRules(result.facts, facts['places'], 'place');
  return result;
}
function matches(value: unknown, rule: Rule): boolean {
  switch (rule.kind) {
    case 'boolean':
      return typeof value === 'boolean';
    case 'integer':
      return (
        typeof value === 'number' &&
        Number.isSafeInteger(value) &&
        value >= rule.min &&
        value <= rule.max
      );
    case 'enum':
      return typeof value === 'string' && rule.values.has(value);
    case 'place':
      return isPlace(value);
    case 'uuid':
      return (
        typeof value === 'string' &&
        /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(value) &&
        value !== '00000000-0000-0000-0000-000000000000'
      );
    case 'profile':
      return (
        typeof value === 'string' &&
        /^[a-z0-9._]{1,30}$/.test(value) &&
        value !== '.' &&
        value !== '..'
      );
    case 'shortcode':
      return typeof value === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(value);
  }
}
function checked(value: unknown, schema: Contract): TraceInput {
  const frame = record(value);
  const keys = ['v', 'type', 'stage', 'event', 'level', 'context', 'facts'];
  if (Object.hasOwn(frame, 'duration_ms')) keys.push('duration_ms');
  exact(frame, keys);
  if (
    typeof frame['stage'] !== 'string' ||
    !schema.stages.has(frame['stage']) ||
    typeof frame['event'] !== 'string' ||
    !schema.events.has(frame['event']) ||
    typeof frame['level'] !== 'string' ||
    !schema.levels.has(frame['level'])
  )
    throw Error('trace_value');
  for (const group of ['context', 'facts'] as const) {
    const values = record(frame[group]);
    for (const [key, item] of Object.entries(values)) {
      const rule = schema[group].get(key);
      if (!rule || !matches(item, rule)) throw Error('trace_value');
    }
    frame[group] = values;
  }
  return traceEnvelope(frame);
}
function count(value: number): number {
  return Math.min(Number.MAX_SAFE_INTEGER, value);
}
function missing(error: unknown): boolean {
  return (
    error !== null &&
    typeof error === 'object' &&
    Object.getOwnPropertyDescriptor(error, 'code')?.value === 'ENOENT'
  );
}

/** Opt-in auxiliary storage. No method can change a primary operation's result. */
export class TraceLog {
  private enabled = false;
  private healthy = false;
  private failed = false;
  private closed = false;
  private schema: Contract | null = null;
  private ancestry: { path: string; dev: bigint; ino: bigint }[] = [];
  private sizes = new Map<string, number>();
  private queue: Queued[] = [];
  private queueBytes = 0;
  private ring: Buffer[] = [];
  private ringBytes = 0;
  private dropped = 0;
  private written = 0;
  private sequence = 0;
  private pumping: Promise<void> | null = null;
  private control: Promise<void> = Promise.resolve();
  private initial: Promise<void>;
  private notification: ReturnType<typeof setTimeout> | null = null;
  private notifiedAt = 0;
  constructor(
    private readonly directory: string,
    private readonly files: PrivateFiles,
    private readonly contractPath: string,
    private readonly onChange?: (status: TraceStatus) => void,
  ) {
    this.initial = Promise.resolve()
      .then(() => this.initialize())
      .catch(() => this.unavailable());
  }
  status(): TraceStatus {
    return {
      enabled: this.enabled,
      state: this.failed
        ? 'unavailable'
        : this.enabled
          ? this.healthy
            ? 'recording'
            : 'unavailable'
          : 'off',
      storedBytes: count([...this.sizes.values()].reduce((sum, size) => sum + size, 0)),
      limitBytes: LIMIT,
      droppedEvents: this.dropped,
      writtenEvents: this.written,
    };
  }
  setEnabled(enabled: boolean): Promise<void> {
    if (this.closed) return Promise.resolve();
    this.enabled = enabled === true;
    this.notify(true);
    return this.serial(async () => {
      await this.initial;
      if (this.enabled && !this.healthy) await this.initialize();
      if (this.enabled) this.schedule();
      else await this.pumping;
      this.notify(true);
    });
  }
  close(): Promise<void> {
    this.closed = true;
    this.enabled = false;
    this.notify(true);
    return this.serial(async () => {
      await this.initial;
      await this.pumping;
      await this.closeDirectories();
      if (this.notification) clearTimeout(this.notification);
      this.notification = null;
    });
  }
  recordNative(frame: unknown): void {
    this.capture(frame, 'native');
  }
  recordHost(input: TraceInput): void {
    this.capture(input, 'host');
  }
  private capture(input: unknown, source: 'host' | 'native'): void {
    if (!this.enabled || this.closed) return;
    if (!this.healthy || !this.schema) {
      this.drop(1);
      return;
    }
    try {
      const frame = checked(input, this.schema);
      if (source === 'native' && typeof frame.facts['dropped_count'] === 'number')
        this.drop(frame.facts['dropped_count']);
      const bytes = Buffer.from(
        JSON.stringify({
          recorded_at: new Date().toISOString(),
          source,
          sequence: ++this.sequence,
          record: frame,
        }) + '\n',
      );
      const priority = frame.level !== 'info';
      const preceding = priority ? [...this.ring] : [];
      const cost = bytes.length + preceding.reduce((sum, line) => sum + line.length, 0);
      while ((this.queue.length >= 256 || this.queueBytes + cost > QUEUE_LIMIT) && priority) {
        const index = this.queue.findIndex((item) => !item.priority);
        if (index < 0) break;
        const removed = this.queue.splice(index, 1)[0];
        if (removed) this.queueBytes -= removed.cost;
        this.drop(1);
      }
      if (this.queue.length >= 256 || this.queueBytes + cost > QUEUE_LIMIT) this.drop(1);
      else {
        this.queue.push({ bytes, preceding, cost, priority });
        this.queueBytes += cost;
      }
      this.ring.push(bytes);
      this.ringBytes += bytes.length;
      while (this.ring.length > 128 || this.ringBytes > RING_LIMIT)
        this.ringBytes -= this.ring.shift()?.length ?? 0;
      this.schedule();
    } catch {
      this.drop(1);
    }
  }
  private serial(action: () => Promise<void>): Promise<void> {
    const task = this.control.then(action).catch(() => this.unavailable());
    this.control = task;
    return task;
  }
  private drop(number: number): void {
    this.dropped = count(this.dropped + number);
    this.notify();
  }
  private notify(immediate = false): void {
    const deliver = (): void => {
      this.notification = null;
      this.notifiedAt = Date.now();
      try {
        this.onChange?.(this.status());
      } catch {
        /* Auxiliary observer only. */
      }
    };
    if (immediate) {
      if (this.notification) clearTimeout(this.notification);
      deliver();
    } else if (!this.notification) {
      this.notification = setTimeout(deliver, Math.max(0, 500 - (Date.now() - this.notifiedAt)));
      this.notification.unref();
    }
  }
  private schedule(): void {
    if (this.pumping || !this.healthy || this.queue.length === 0) return;
    this.pumping = Promise.resolve()
      .then(() => this.pump())
      .catch(() => this.unavailable())
      .finally(() => {
        this.pumping = null;
        if (!this.closed) this.schedule();
      });
  }
  private async pump(): Promise<void> {
    let batch = 0;
    while (this.queue.length && this.healthy) {
      const item = this.queue.shift();
      if (!item) break;
      this.queueBytes -= item.cost;
      try {
        await this.append('events', item.bytes);
        if (item.priority) {
          await this.append('failures', item.bytes);
          for (const line of [...item.preceding, item.bytes]) await this.append('context', line);
        }
      } catch (error) {
        this.drop(1);
        throw error;
      }
      this.written = count(this.written + 1);
      this.notify();
      if (++batch % 16 === 0) await new Promise<void>((done) => setImmediate(done));
    }
  }
  private async unavailable(): Promise<void> {
    this.failed = true;
    this.healthy = false;
    this.drop(this.queue.length);
    this.queue = [];
    this.queueBytes = 0;
    this.ring = [];
    this.ringBytes = 0;
    await this.closeDirectories();
    this.notify(true);
  }
  private bound(name = ''): string {
    if (!this.ancestry.length || (name && !names.includes(name))) throw Error('trace_directory');
    return join(this.directory, name);
  }
  private closeDirectories(): void {
    this.ancestry = [];
  }
  private async initialize(inspectContents = true): Promise<void> {
    await this.closeDirectories();
    if (
      !isAbsolute(this.directory) ||
      resolve(this.directory) !== this.directory ||
      !isAbsolute(this.contractPath)
    )
      throw Error('trace_path');
    const schemaFile = await open(this.contractPath, constants.O_RDONLY | NO_LINK);
    try {
      const before = await schemaFile.stat(),
        visible = await lstat(this.contractPath);
      if (
        !before.isFile() ||
        before.nlink !== 1 ||
        visible.isSymbolicLink() ||
        before.size > 65536 ||
        before.dev !== visible.dev ||
        before.ino !== visible.ino
      )
        throw Error('trace_contract');
      this.schema = contract(parseStrict(await schemaFile.readFile('utf8'), 65537));
      const after = await schemaFile.stat();
      if (
        after.size !== before.size ||
        after.mtimeMs !== before.mtimeMs ||
        after.ctimeMs !== before.ctimeMs
      )
        throw Error('trace_contract');
    } finally {
      await schemaFile.close();
    }
    // The files of this system validate the owner, the rights and every
    // ancestor. Below that private root, pin the in-process file identities
    // around each asynchronous operation. A same-user writer is out of scope.
    this.files.directory(this.directory, true);
    let current = parse(this.directory).root;
    const parts = this.directory.slice(current.length).split(sep);
    for (const part of ['', ...parts]) {
      current = join(current, part);
      const value = await lstat(current, { bigint: true });
      if (!value.isDirectory() || value.isSymbolicLink()) throw Error('trace_directory');
      this.ancestry.push({ path: current, dev: value.dev, ino: value.ino });
    }
    await this.bindings();
    await this.scan(inspectContents);
    this.healthy = true;
    this.failed = false;
    this.notify(true);
  }
  private async bindings(): Promise<void> {
    if (!this.ancestry.length) throw Error('trace_directory');
    for (const item of this.ancestry) {
      const visible = await lstat(item.path, { bigint: true });
      if (
        !visible.isDirectory() ||
        visible.isSymbolicLink() ||
        item.dev !== visible.dev ||
        item.ino !== visible.ino
      )
        throw Error('trace_directory');
    }
  }
  private async file(name: string, create: boolean): Promise<FileHandle | null> {
    await this.bindings();
    const target = this.bound(name);
    let handle: FileHandle;
    try {
      const existing = await lstat(target).catch((error: unknown) => {
        if (missing(error)) return null;
        throw error;
      });
      if (existing && (!existing.isFile() || existing.isSymbolicLink() || existing.nlink !== 1))
        throw Error('trace_file');
      if (!existing && !create) return null;
      handle = await open(target, constants.O_RDWR | constants.O_APPEND | NO_LINK |
        (existing ? 0 : constants.O_CREAT | constants.O_EXCL), 0o600);
    } catch (error) {
      if (!create && missing(error)) return null;
      throw error;
    }
    try {
      const actual = await handle.stat(),
        visible = await lstat(this.bound(name));
      if (
        !actual.isFile() ||
        actual.nlink !== 1 ||
        visible.isSymbolicLink() ||
        actual.dev !== visible.dev ||
        actual.ino !== visible.ino
      )
        throw Error('trace_file');
      await this.bindings();
      return handle;
    } catch (error) {
      await handle.close();
      throw error;
    }
  }
  private async scan(inspectContents = true): Promise<void> {
    await this.bindings();
    const entries = await readdir(this.bound());
    if (entries.some((name) => !names.includes(name))) throw Error('trace_unknown_file');
    this.sizes.clear();
    for (const name of names) {
      if (entries.includes(name)) this.files.check(this.bound(name));
      const handle = await this.file(name, false);
      if (!handle) continue;
      try {
        const info = await handle.stat();
        this.sizes.set(name, info.size);
        if (inspectContents && info.size > SEGMENT) throw Error('trace_limit');
        if (inspectContents && info.size) {
          const tail = Buffer.alloc(1);
          await handle.read(tail, 0, 1, info.size - 1);
          if (tail[0] !== 10) throw Error('trace_partial');
        }
      } finally {
        await handle.close();
      }
    }
    await this.bindings();
  }
  private async rotate(bucket: keyof typeof buckets): Promise<void> {
    const files = buckets[bucket];
    for (let index = files.length - 1; index >= 0; index--) {
      const name = files[index];
      if (!name) continue;
      const handle = await this.file(name, false);
      if (!handle) {
        this.sizes.delete(name);
        continue;
      }
      try {
        if (index === files.length - 1) await unlink(this.bound(name));
        else {
          const target = files[index + 1];
          if (!target) throw Error('trace_rotation');
          await rename(this.bound(name), this.bound(target));
          this.sizes.set(target, this.sizes.get(name) ?? 0);
        }
        this.sizes.delete(name);
        await this.bindings();
      } finally {
        await handle.close();
      }
    }
  }
  private async append(bucket: keyof typeof buckets, bytes: Buffer): Promise<void> {
    await this.bindings();
    const name = buckets[bucket][0];
    const handle = await this.file(name, true);
    if (!handle) throw Error('trace_file');
    let rotate = false;
    try {
      const before = await handle.stat();
      if (before.size !== (this.sizes.get(name) ?? 0)) throw Error('trace_changed');
      if (before.size + bytes.length > SEGMENT) rotate = true;
      else {
        for (let offset = 0; offset < bytes.length;) {
          const result = await handle.write(bytes, offset, bytes.length - offset, null);
          if (result.bytesWritten <= 0) throw Error('trace_write');
          offset += result.bytesWritten;
        }
        const after = await handle.stat(),
          visible = await lstat(this.bound(name));
        if (
          after.nlink !== 1 ||
          after.size !== before.size + bytes.length ||
          after.dev !== visible.dev ||
          after.ino !== visible.ino
        )
          throw Error('trace_changed');
        this.sizes.set(name, after.size);
        await this.bindings();
      }
    } finally {
      await handle.close();
    }
    if (rotate) {
      await this.rotate(bucket);
      await this.append(bucket, bytes);
    }
  }
}
