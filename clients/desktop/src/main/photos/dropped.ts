// The photos that were not saved because nobody was seen in them, small, so the owner can look
// for one that should have been. The server and the NAS have no picture of them. They stay on
// this computer, and only for a while.
import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { DroppedPhoto } from '../../shared/view';

const HOST = 'app://muselens/dropped/';
const MOST = 300;
const KEPT = 14 * 86_400_000;
/** When, a count, the score in thousandths, the place in the post, the post, its profile, and
 * `!` when the owner asked for it. */
const FILE = /^(\d{13})-\d{4}-(\d{4})-(\d{1,4})-([\w-]{1,64})@([\w.]{1,64})(!?)\.jpg$/;

type Kept = DroppedPhoto & { file: string };
type Place = { profile: string; post: string; slide: number };

const same = (one: Place, other: Place) => one.post === other.post && one.slide === other.slide && one.profile === other.profile;

export class Dropped {
  #photos: Kept[] | undefined;
  #made = 0;
  /** Another program held them. They are deleted with the next change. */
  #held: string[] = [];

  constructor(readonly folder: string) {}

  /** Newest first. */
  #all(): Kept[] {
    if (!this.#photos) {
      let files: string[] = [];
      try {
        files = readdirSync(this.folder);
      } catch {
        // Nothing was dropped yet.
      }
      this.#photos = files.sort().reverse().flatMap(photoOf);
    }
    this.#forget((photo, index) => index >= MOST || photo.at < Date.now() - KEPT);
    return this.#photos;
  }

  #forget(gone: (photo: Kept, index: number) => boolean) {
    const photos = this.#photos!;
    if (!photos.some(gone)) return;
    this.#photos = photos.filter((photo, index) => !gone(photo, index));
    this.#delete(photos.filter(gone).map((photo) => photo.file));
  }

  #delete(files: string[]) {
    this.#held = [...this.#held, ...files].filter((file) => {
      try {
        rmSync(join(this.folder, file), { force: true });
        return false;
      } catch {
        return true;
      }
    });
  }

  add(photo: Place, picture: Buffer, score: number) {
    const now = Date.now();
    const thousandths = String(Math.floor(Math.min(1, Math.max(0, score)) * 1000)).padStart(4, '0');
    const file = `${now}-${String(++this.#made % 10_000).padStart(4, '0')}-${thousandths}-${photo.slide}-${photo.post}@${photo.profile}.jpg`;
    const [made] = photoOf(file);
    if (!made) return;
    this.saved(photo);
    try {
      mkdirSync(this.folder, { recursive: true, mode: 0o700 });
      // A picture that was cut off never gets the name.
      writeFileSync(join(this.folder, 'partial'), picture);
      renameSync(join(this.folder, 'partial'), join(this.folder, file));
      this.#photos = [made, ...this.#all()];
    } catch {
      // Only this look back depends on it.
    }
  }

  /** It is on the NAS after all, so it does not belong here any more. */
  saved(place: Place) {
    this.#all();
    this.#delete([]);
    this.#forget((photo) => same(photo, place));
  }

  /** The server took it that the owner wants this photo. */
  asked(place: Place) {
    this.#photos = this.#all().map((photo) => {
      if (photo.asked || !same(photo, place)) return photo;
      const file = photo.file.replace(/\.jpg$/, '!.jpg');
      try {
        renameSync(join(this.folder, photo.file), join(this.folder, file));
      } catch {
        // Another program holds it. Only the mark is lost, with the end of the app.
        return { ...photo, asked: true };
      }
      return { ...photo, file, src: HOST + file, asked: true };
    });
  }

  get count(): number {
    return this.#all().length;
  }

  /** Those most like a photo with a person first. */
  get photos(): readonly Kept[] {
    return [...this.#all()].sort((a, b) => b.score - a.score);
  }

  read(address: string): Buffer | undefined {
    const file = address.startsWith(HOST) ? address.slice(HOST.length) : '';
    if (!FILE.test(file)) return undefined;
    // An open screen may not know yet that the owner asked for it on the command line.
    for (const name of [file, file.replace(/\.jpg$/, '!.jpg')]) {
      try {
        return readFileSync(join(this.folder, name));
      } catch {
        // Not under this name.
      }
    }
    return undefined;
  }
}

function photoOf(file: string): Kept[] {
  const [, at, score, slide, post, profile, asked] = FILE.exec(file) ?? [];
  if (!post || !profile) return [];
  return [{ file, src: HOST + file, at: Number(at), score: Number(score) / 1000, slide: Number(slide), post, profile, asked: asked === '!' }];
}
