// Asks the server which photo stands for each profile, and fetches the pictures that are not on
// this computer, a few at a time. A server from before this has no answer, and then the photos of
// this computer stand for the profiles, as before.
import { ticks } from '../../host/base/ticks';
import type { Face, FacePictures, Faces as Chosen } from '../../../../../server/generated/web-v1';
import type { FaceFiles } from './face-files';
import type { AskServer } from '../server/server-routes';

/** They hardly ever change. */
const EVERY = 60 * 60_000;
/** After no answer, or one from a server that does not know the question. */
const LATER = 10 * 60_000;
/** The server draws no more in one answer. */
const AT_ONCE = 8;

const isFace = (value: unknown): value is Face => {
  const { username, photo, sha256 } = (value ?? {}) as Partial<Face>;
  return typeof username === 'string' && typeof photo === 'number' && typeof sha256 === 'string';
};

export class Faces {
  #next = 0;
  #asking: Promise<boolean> | undefined;
  /** Only an answer of the present server counts. */
  #turn = 0;

  constructor(
    readonly files: FaceFiles | undefined,
    readonly ask: AskServer,
    readonly changed: () => void,
  ) {}

  /** With the photos of this computer for the profiles that the server has none for. */
  over(own: Readonly<Record<string, string>> = {}): Readonly<Record<string, string>> {
    return { ...own, ...this.files?.addresses };
  }

  /** Another server, or one that is there again. */
  again() {
    this.#turn += 1;
    this.#next = 0;
    this.#asking = undefined;
  }

  /** Call often while somebody looks. It asks the server when it is time. */
  look() {
    if (this.files && !this.#asking && ticks.now() >= this.#next) void this.now();
  }

  /** Asks at once, or waits for the answer that is on its way. Whether the server told all of it. */
  now(): Promise<boolean> {
    return (this.#asking ??= this.#read(this.#turn));
  }

  async #read(turn: number): Promise<boolean> {
    const well = await this.#fetch(turn).catch((error: unknown) => {
      console.error(error);
      return false;
    });
    if (turn !== this.#turn) return false;
    this.#asking = undefined;
    this.#next = ticks.now() + (well ? EVERY : LATER);
    return well;
  }

  async #fetch(turn: number): Promise<boolean> {
    const { files } = this;
    if (!files) return false;
    const { status, body } = await this.ask({ method: 'GET', path: '/faces' });
    const { faces } = (body ?? {}) as Partial<Chosen>;
    if (turn !== this.#turn || status !== 200 || !Array.isArray(faces)) return false;
    const all = faces.filter(isFace);
    const missing = files.missing(all);
    let well = true;
    for (let from = 0; from < missing.length && well; from += AT_ONCE) {
      const some = missing.slice(from, from + AT_ONCE);
      const answer = await this.ask({ method: 'POST', path: '/faces/pictures', body: { photos: some.map(({ photo }) => photo) } });
      if (turn !== this.#turn) return false;
      const { pictures } = (answer.body ?? {}) as Partial<FacePictures>;
      well = answer.status === 200 && Array.isArray(pictures);
      if (!well || !pictures) break;
      for (const { photo, jpeg } of pictures) {
        const face = some.find((one) => one.photo === photo);
        if (face && typeof jpeg === 'string') files.keep(face.sha256, jpeg);
      }
      this.#choose(files, all);
    }
    this.#choose(files, all);
    return well;
  }

  #choose(files: FaceFiles, all: readonly Face[]) {
    files.choose(all);
    this.changed();
  }
}
