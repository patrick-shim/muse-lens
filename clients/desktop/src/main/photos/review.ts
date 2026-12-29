// The judged photos that the owner looks through: those of a trial, and those that were not saved
// lately because nobody was seen in them.
import { join } from 'node:path';
import { compare } from '../../shared/line';
import type { AppView, DroppedPhoto, Judgement } from '../../shared/view';
import type { Dropped } from './dropped';
import { photoOf, type PhotoTrial } from './photo-trial';

export class Review {
  readonly #trial: PhotoTrial | undefined;
  readonly #dropped: Dropped | undefined;
  readonly #view: () => Pick<AppView, 'choice' | 'trial'>;

  constructor(trial: PhotoTrial | undefined, dropped: Dropped | undefined, view: () => Pick<AppView, 'choice' | 'trial'>) {
    this.#trial = trial;
    this.#dropped = dropped;
    this.#view = view;
  }

  /** The photos of the last trial, and those that were not saved lately, which the server has
   * not. The highest score first. */
  trial(): readonly Judgement[] {
    if (!this.#trial?.photos.length) return [];
    return [...this.#trial.photos, ...this.dropped()].sort((a, b) => b.score - a.score);
  }

  /** Those most like a photo with a person first. */
  dropped(): readonly DroppedPhoto[] {
    return this.#dropped?.photos ?? [];
  }

  /** The same for the command line: where each small picture lies instead of its address. */
  droppedInFiles() {
    return { photos: (this.#dropped?.photos ?? []).map(({ src: _, file, at, ...photo }) => ({ ...photo, at: new Date(at).toISOString(), file: join(this.#dropped!.folder, file) })) };
  }

  /** `trial` for the command line: the numbers of the photos on the server instead of their
   * pictures, and what the line `from` would save of them beside the present one. */
  trialInNumbers(from?: number) {
    const { choice, trial } = this.#view();
    const line = choice?.line;
    const photos = this.trial();
    return {
      trial,
      line,
      ...(line ? { counts: compare(photos, line.now, from ?? line.now) } : {}),
      photos: photos.map(({ src, score }) => ({ photo: photoOf(src) ?? null, score })),
    };
  }
}
