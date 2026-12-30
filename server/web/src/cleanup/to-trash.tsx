// The button beside a file of an opened photo that sends it to the trash, after a question.
import { useState } from 'react';
import { Button, Dialog } from 'muselens-ui';
import type { PhotoDetail, PhotoPlace } from '../../../generated/web-v1';
import { changes, useChange } from './data';
import { Refused } from '../base/reading';
import { MoveProblem } from './parts';
import { say } from '../words/say';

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
        {file.moving ? say('Moving to the trash') : say('To the trash')}
      </Button>
      <MoveProblem code={file.problem} />
      <Refused problem={refused} />
      <Dialog
        open={Boolean(asked)}
        title={say('Move this file to the trash?')}
        onClose={() => !busy && setAsked(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => setAsked(undefined)}>
              {say('Cancel')}
            </Button>
            <Button tone="primary" icon="trash-2" disabled={busy} onClick={() => void move()}>
              {say('Move to the trash')}
            </Button>
          </>
        }
      >
        <p>
          <b>{file.name}</b>
        </p>
        {last ? (
          <p>
            {say('It is the only copy on the NAS, so the photo leaves the gallery.')}
            {photo.posts.length > 0 && ` ${say('It is part of a post, so the next collection may get it again.')}`}
          </p>
        ) : (
          <p>{say('The same photo stays in another place.')}</p>
        )}
        <p>{say('You can put it back from the trash at any time.')}</p>
      </Dialog>
    </div>
  );
}
