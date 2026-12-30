import { useState } from 'react';
import { Button, Dialog, Empty, PageHead, Photo, PhotoCard, PhotoCards, ago, count, ProblemNotice, requestProblem } from '../../../../../ui/src';
import type { AppView, DroppedPhoto } from '../../shared/view';
import { useDropped } from '../parts/hooks';
import { say } from '../../shared/words/say';

const FEW = 60;

/** The photos that were not saved because nobody was seen in them, so the owner finds one that
 * should have been. `now` grows with each of this collection. */
export function DroppedPhotos({ profiles, found, now, onBack }: { profiles: AppView['directory']; found: number; now: number; onBack: () => void }) {
  const { photos, asking, problem, get, forget } = useDropped(profiles, found, now);
  const [most, setMost] = useState(FEW);
  const [large, setLarge] = useState<DroppedPhoto>();
  const look = (photo?: DroppedPhoto) => {
    forget();
    setLarge(photo);
  };
  const want = async (photo: DroppedPhoto) => {
    if (await get(photo)) setLarge((shown) => (shown === photo ? { ...photo, asked: true } : shown));
  };
  const words = problem && requestProblem(problem);
  return (
    <main className="settings-page line-page" data-screen="">
      <PageHead
        title={say('Photos left out')}
        lead={say('These photos were left out because nobody was seen in them. Those most likely to show a person come first. Click the ones you want, and they are collected. Up to 300 recent photos are kept for 2 weeks, only on this computer.')}
        before={
          <Button tone="quiet" icon="chevron-left" onClick={onBack}>
            {say('Settings')}
          </Button>
        }
      />
      {photos?.length === 0 && (
        <Empty icon="images" title={say('No photos were left out')}>
          <p>{say('When a photo is left out because nobody is seen in it, it appears here.')}</p>
        </Empty>
      )}
      {photos && photos.length > 0 && (
        <PhotoCards>
          {photos.slice(0, most).map((photo) => (
            <PhotoCard key={photo.src} src={photo.src} onOpen={() => look(photo)}>
              <span className="dropped-of sui-small sui-muted" title={photo.profile}>
                {photo.profile}
              </span>
              <span className="sui-small sui-faint">{photo.asked ? say('To be collected') : ago(new Date(photo.at))}</span>
            </PhotoCard>
          ))}
        </PhotoCards>
      )}
      {photos && photos.length > most && <Button onClick={() => setMost(most + FEW)}>{say('{photos} more', { photos: count(photos.length - most) })}</Button>}
      <Dialog open={large !== undefined} title={large ? say('Photo of {name}', { name: large.profile }) : say('Photos')} onClose={() => !asking && look()}
        footer={
          large?.asked ? (
            <p className="sui-muted">{say('The next collection opens this post again and gets it.')}</p>
          ) : (
            <Button tone="primary" disabled={asking} onClick={() => large && void want(large)}>
              {asking ? say('Asking') : say('Get this photo')}
            </Button>
          )
        }
      >
        {words && (
          <ProblemNotice words={words} />
        )}
        {large && <Photo whole className="line-large" src={large.src} alt={say('Enlarged photo')} />}
      </Dialog>
    </main>
  );
}
