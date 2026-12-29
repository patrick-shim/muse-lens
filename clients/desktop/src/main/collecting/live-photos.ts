// What the engine tells of one photo goes to the screen, the line, the unsaved ones and the numbers.
import type { Live } from '../../host/base/types';
import type { Collections } from '../photos/collections';
import type { Dropped } from '../photos/dropped';
import type { Judged } from '../photos/judged';
import type { PhotoFeed } from '../photos/photos';
import type { Pictures } from '../photos/pictures';
import type { Followed } from './followed';

type PhotoNews = Parameters<Live['photo']>[0];
type Parts = {
  photos: PhotoFeed;
  collections: Collections;
  followed: Followed;
  pictures: Pictures | undefined;
  judged: Judged | undefined;
  dropped: Dropped | undefined;
  /** A photo is on the server. */
  sent(): void;
};

export class LivePhotos {
  readonly #parts: Parts;
  /** What the detector said of the photo at hand. The engine tells it before it says what becomes of it. */
  #sure: { id: string; score: number } | undefined;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  photo({ post, slide, step, picture, person, outline, posted, sha256 }: PhotoNews, profile: string | undefined) {
    const { pictures, photos, judged, dropped, collections, followed, sent } = this.#parts;
    const address = picture ? pictures?.live(picture) : undefined;
    const id = `${post}:${slide}`;
    const at = posted === null ? NaN : Date.parse(posted);
    const shown = photos.photo({
      id,
      slide,
      step,
      ...(address ? { picture: address } : {}),
      ...(person === null ? {} : { person }),
      ...(outline ? { outline } : {}),
      ...(Number.isFinite(at) ? { posted: at } : {}),
      ...(sha256 ? { sha256 } : {}),
    });
    const small = shown && pictures?.read(shown);
    if (person !== null) {
      this.#sure = { id, score: person };
      if (small) judged?.add(id, small, person);
    }
    // One that the server judged in an earlier try comes without a score. It is here already,
    // unless the app ended between the answer of the server and this news.
    if (step === 'no_person' && small && profile && this.#sure?.id === id) dropped?.add({ profile, post, slide }, small, this.#sure.score);
    if ((step === 'sent' || step === 'kept') && profile) dropped?.saved({ profile, post, slide });
    if (step === 'sent') {
      if (shown && profile && pictures) photos.moved(shown, pictures.keep(profile, shown, sha256 ?? undefined));
      if (profile) collections.saved(profile, followed.name);
      sent();
    }
  }
}
