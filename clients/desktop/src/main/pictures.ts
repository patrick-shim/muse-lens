// The small pictures of the screen. The screen asks for each one by its address, so a picture
// crosses to it once and not with every change. The photos saved last are also kept on this
// computer, a few of each profile, to be shown before the next work begins.
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const HOST = 'app://muselens/photo/';
/** More than the screen shows of a run at any time. */
const LIVE = 64;
export const KEPT = 60;
const PROFILE = /^[a-z0-9._]{1,64}$/i;
/** The second part names a photo as the archive does. */
const FILE = /^\d{13}-\d{4}(-[0-9a-f]{64})?\.jpg$/;

export class Pictures {
  #faces: Record<string, string> | undefined;
  readonly #live = new Map<string, Buffer>();
  #made = 0;

  constructor(readonly folder: string) {}

  /** A photo that is worked on. */
  live(base64: string): string {
    const name = String(++this.#made);
    this.#live.set(name, Buffer.from(base64, 'base64'));
    for (const old of this.#live.keys()) {
      if (this.#live.size <= LIVE) break;
      this.#live.delete(old);
    }
    return `${HOST}live/${name}`;
  }

  /** A photo of `live` that is on the NAS now, under its name there. */
  keep(profile: string, address: string, sha256?: string): string {
    const bytes = this.read(address);
    if (!bytes || !this.#known(profile)) return address;
    try {
      const folder = join(this.folder, profile);
      mkdirSync(folder, { recursive: true });
      const name = `${Date.now()}-${String(++this.#made % 10_000).padStart(4, '0')}${sha256 ? `-${sha256}` : ''}.jpg`;
      writeFileSync(join(folder, name), bytes);
      if (sha256) this.#named()[sha256] = `${HOST}kept/${profile}/${name}`;
      const address = `${HOST}kept/${profile}/${name}`;
      const faces = this.#all();
      for (const old of this.#files(profile).slice(KEPT)) {
        rmSync(join(folder, old), { force: true });
        const gone = FILE.exec(old)?.[1]?.slice(1);
        if (gone && this.#named()[gone]?.endsWith(`/${old}`)) delete this.#named()[gone];
        if (faces[profile]?.endsWith(`/${old}`)) delete faces[profile];
      }
      faces[profile] ??= address;
      return address;
    } catch {
      // Only the look of the screen depends on it.
      return address;
    }
  }

  /** The kept picture of a photo by its name in the archive. */
  named(sha256: string): string | undefined {
    return this.#named()[sha256];
  }

  #names: Record<string, string> | undefined;
  #named(): Record<string, string> {
    this.#names ??= Object.fromEntries(
      this.#profiles().flatMap((name) =>
        this.#files(name).flatMap((file) => {
          const sha256 = FILE.exec(file)?.[1]?.slice(1);
          return sha256 ? [[sha256, `${HOST}kept/${name}/${file}`]] : [];
        }),
      ),
    );
    return this.#names;
  }

  /** Newest first. Without a name, of all profiles together. */
  latest(profile = ''): string[] {
    const files = (name: string) => this.#files(name).map((file) => ({ file, address: `${HOST}kept/${name}/${file}` }));
    const all = profile ? files(profile) : this.#profiles().flatMap(files);
    return all
      .sort((a, b) => (a.file < b.file ? 1 : -1))
      .slice(0, KEPT)
      .map(({ address }) => address);
  }

  /**
   * One photo stands for each profile. It stays while new ones come in, so it does not flicker.
   * The folder is read once.
   */
  faces = (): Readonly<Record<string, string>> => this.#all();

  #all(): Record<string, string> {
    this.#faces ??= Object.fromEntries(
      this.#profiles().flatMap((name) => {
        const [newest] = this.#files(name);
        return newest ? [[name, `${HOST}kept/${name}/${newest}`]] : [];
      }),
    );
    return this.#faces;
  }

  read(address: string): Buffer | undefined {
    const [kind = '', first = '', file = '', ...more] = address.startsWith(HOST) ? address.slice(HOST.length).split('/') : [];
    if (kind === 'live' && !file) return this.#live.get(first);
    if (kind !== 'kept' || more.length || !this.#known(first) || !FILE.test(file)) return undefined;
    try {
      return readFileSync(join(this.folder, first, file));
    } catch {
      return undefined;
    }
  }

  #known = (profile: string) => PROFILE.test(profile) && !/^\.+$/.test(profile);

  #profiles(): string[] {
    try {
      return readdirSync(this.folder).filter(this.#known);
    } catch {
      return [];
    }
  }

  #files(profile: string): string[] {
    if (!this.#known(profile)) return [];
    try {
      return readdirSync(join(this.folder, profile))
        .filter((name) => FILE.test(name))
        .sort()
        .reverse();
    } catch {
      return [];
    }
  }
}
