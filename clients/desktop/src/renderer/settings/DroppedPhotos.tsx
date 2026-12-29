import { useState } from 'react';
import { Button, Dialog, Empty, PageHead, Photo, PhotoCard, PhotoCards, ago, count, ProblemNotice, requestProblem } from '../../../../../ui/src';
import type { AppView, DroppedPhoto } from '../../shared/view';
import { useDropped } from '../parts/hooks';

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
        title="받지 않은 사진"
        lead="사람이 보이지 않아 받지 않은 사진입니다. 사람이 있을 것 같은 사진부터 보여 줍니다. 받고 싶은 사진은 눌러서 받을 수 있습니다. 이 컴퓨터에만 최근 300장까지 2주 동안 남습니다."
        before={
          <Button tone="quiet" icon="chevron-left" onClick={onBack}>
            설정
          </Button>
        }
      />
      {photos?.length === 0 && (
        <Empty icon="images" title="받지 않은 사진이 없습니다">
          <p>사진을 받다가 사람이 보이지 않아 뺀 사진이 있으면 여기에 보입니다.</p>
        </Empty>
      )}
      {photos && photos.length > 0 && (
        <PhotoCards>
          {photos.slice(0, most).map((photo) => (
            <PhotoCard key={photo.src} src={photo.src} onOpen={() => look(photo)}>
              <span className="dropped-of sui-small sui-muted" title={photo.profile}>
                {photo.profile}
              </span>
              <span className="sui-small sui-faint">{photo.asked ? '받을 예정' : ago(new Date(photo.at))}</span>
            </PhotoCard>
          ))}
        </PhotoCards>
      )}
      {photos && photos.length > most && <Button onClick={() => setMost(most + FEW)}>{count(photos.length - most)}장 더 있습니다</Button>}
      <Dialog open={large !== undefined} title={large ? `${large.profile}의 사진` : '사진'} onClose={() => !asking && look()}
        footer={
          large?.asked ? (
            <p className="sui-muted">다음 수집 때 이 포스트를 다시 열어 받습니다.</p>
          ) : (
            <Button tone="primary" disabled={asking} onClick={() => large && void want(large)}>
              {asking ? '부탁하는 중' : '이 사진 받기'}
            </Button>
          )
        }
      >
        {words && (
          <ProblemNotice words={words} />
        )}
        {large && <Photo whole className="line-large" src={large.src} alt="크게 본 사진" />}
      </Dialog>
    </main>
  );
}
