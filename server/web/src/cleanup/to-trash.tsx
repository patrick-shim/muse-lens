// The button beside a file of an opened photo that sends it to the trash, after a question.
import { useState } from 'react';
import { Button, Dialog } from 'muselens-ui';
import type { PhotoDetail, PhotoPlace } from '../../../generated/web-v1';
import { changes, useChange } from './data';
import { Refused } from '../base/reading';
import { MoveProblem } from './parts';

export function ToTrash({ photo, file, readAgain }: { photo: PhotoDetail; file: PhotoPlace; readAgain: () => Promise<void> }) {
  /** What was asked: whether this is the last file of the photo. */
  const [asked, setAsked] = useState<{ last: boolean }>();
  const { busy, refused, run } = useChange(readAgain);
  const last = asked?.last ?? false;
  const move = async () => {
    await run(() => changes.toTrash(photo.id, file.place, last));
    setAsked(undefined);
  };
  return (
    <div className="cln-to-trash">
      <Button icon="trash-2" disabled={busy || file.moving} onClick={() => setAsked({ last: photo.places.filter((place) => !place.moving).length < 2 })}>
        {file.moving ? '휴지통으로 옮기는 중' : '휴지통으로'}
      </Button>
      <MoveProblem code={file.problem} />
      <Refused problem={refused} />
      <Dialog
        open={Boolean(asked)}
        title="이 파일을 휴지통으로 옮길까요?"
        onClose={() => !busy && setAsked(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => setAsked(undefined)}>
              취소
            </Button>
            <Button tone="primary" icon="trash-2" disabled={busy} onClick={() => void move()}>
              휴지통으로 옮기기
            </Button>
          </>
        }
      >
        <p>
          <b>{file.name}</b>
        </p>
        {last ? (
          <p>
            NAS에 이 사진은 이것뿐이라 갤러리에서 사라집니다.
            {photo.posts.length > 0 && ' 포스트에 있는 사진이라 다음 수집 때 다시 받을 수 있습니다.'}
          </p>
        ) : (
          <p>같은 사진이 다른 자리에 남습니다.</p>
        )}
        <p>휴지통에서 언제든 되돌릴 수 있습니다.</p>
      </Dialog>
    </div>
  );
}
