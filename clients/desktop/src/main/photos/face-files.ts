// The small picture that the server chose for each profile, so that every computer shows the same
// one. They are kept here by what they are, so each is fetched once, and they are there before the
// server answers and while it is away.
import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Face } from '../../../../../server/generated/web-v1';
import { readSmall, writeSmall } from '../base/small-file';

const HOST = 'app://muselens/photo/face/';
const SHA256 = /^[0-9a-f]{64}$/;
const FILE = /^([0-9a-f]{64})\.jpg$/;
const LIST = 'faces.json';

export class FaceFiles {
  /** The photo of each profile, by the name of the profile. */
  #chosen: ReadonlyMap<string, string>;
  readonly #here: Set<string>;
  #addresses: Readonly<Record<string, string>> | undefined;

  constructor(readonly folder: string) {
    const chosen = Object.entries(readSmall(join(folder, LIST)));
    this.#chosen = new Map(chosen.filter((one): one is [string, string] => typeof one[1] === 'string' && SHA256.test(one[1])));
    this.#here = new Set(this.#files());
  }

  /** The address of the picture of each profile, as far as it is here. */
  get addresses(): Readonly<Record<string, string>> {
    return (this.#addresses ??= Object.fromEntries([...this.#chosen].flatMap(([name, sha256]) => (this.#here.has(sha256) ? [[name, `${HOST}${sha256}.jpg`]] : []))));
  }

  /** What the server chose now. Gives back those whose picture is not here. A profile keeps its
   * picture until the new one is there. */
  missing(faces: readonly Face[]): Face[] {
    return faces.filter(({ sha256 }) => SHA256.test(sha256) && !this.#here.has(sha256));
  }

  keep(sha256: string, jpeg: string) {
    try {
      mkdirSync(this.folder, { recursive: true });
      const file = join(this.folder, `${sha256}.jpg`);
      writeFileSync(`${file}.next`, Buffer.from(jpeg, 'base64'));
      renameSync(`${file}.next`, file);
      this.#here.add(sha256);
    } catch (error) {
      // Only the look of the screen depends on it, and it is fetched another time.
      console.error('The picture of a profile was not kept', error);
    }
  }

  /** From now on these stand for the profiles, as far as they are here. Whatever nobody needs any more goes. */
  choose(faces: readonly Face[]) {
    const now = new Map(
      faces.flatMap(({ username, sha256 }): [string, string][] => {
        const one = this.#here.has(sha256) ? sha256 : this.#chosen.get(username);
        return one ? [[username, one]] : [];
      }),
    );
    const same = now.size === this.#chosen.size && [...now].every(([name, sha256]) => this.#chosen.get(name) === sha256);
    this.#chosen = now;
    this.#addresses = undefined;
    if (!same) writeSmall(join(this.folder, LIST), Object.fromEntries(now));
    const needed = new Set(now.values());
    for (const sha256 of this.#here) {
      if (needed.has(sha256)) continue;
      rmSync(join(this.folder, `${sha256}.jpg`), { force: true });
      this.#here.delete(sha256);
    }
  }

  read(address: string): Buffer | undefined {
    const file = address.startsWith(HOST) ? address.slice(HOST.length) : '';
    if (!FILE.test(file)) return undefined;
    try {
      return readFileSync(join(this.folder, file));
    } catch {
      return undefined;
    }
  }

  #files(): string[] {
    try {
      return readdirSync(this.folder).flatMap((name) => FILE.exec(name)?.[1] ?? []);
    } catch {
      return [];
    }
  }
}
