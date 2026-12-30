/** The photos that the screens show, each kind in its folder. */
import { Dropped } from './dropped';
import { Judged } from './judged';
import { PhotoTrial, type TrialNeeds } from './photo-trial';
import { Pictures } from './pictures';

export function keptPhotos(kept: (name: string) => string, needs: Omit<TrialNeeds, 'folder'>) {
  const pictures = new Pictures(kept('recent-photos'));
  const judged = new Judged(kept('judged-photos'));
  const dropped = new Dropped(kept('dropped-photos'));
  const trial = new PhotoTrial({ ...needs, folder: kept('photo-trial') });
  const pictureAt = (address: string) => pictures.read(address) ?? judged.read(address) ?? dropped.read(address) ?? trial.read(address);
  return { pictures, judged, dropped, trial, pictureAt };
}
