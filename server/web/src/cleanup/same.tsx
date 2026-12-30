// Photos of which the archive holds the same file more than once. The owner chooses which
// one stays, and is asked once more before any file moves.
import { useState } from 'react';
import { Button, Dialog, Empty, Icon, Panel, Tag, fileSize, inEachLanguage, type IconName } from 'muselens-ui';
import type { PhotoCopy, SamePhoto } from '../../../generated/web-v1';
import { changes, useChange, type Pages } from './data';
import { Refused } from '../base/reading';
import { End, MoveProblem, Picture } from './parts';
import { say } from '../words/say';

const AFTER: readonly { icon: IconName; title: string; text: string }[] = inEachLanguage(() => [
  { icon: 'images', title: say('One photo stays'), text: say('Its caption and its post stay with it') },
  { icon: 'trash-2', title: say('The others go to the trash'), text: say('You can put them back at any time') },
  { icon: 'history', title: say('Name and place are kept'), text: say('Put back, they return to their folder') },
]);
const isMoving = (photo: SamePhoto) => photo.copies.some((copy) => copy.moving);

function Copy({ photo, copy, kept, onKeep }: { photo: SamePhoto; copy: PhotoCopy; kept: boolean; onKeep: () => void }) {
  return (
    <li className="cln-copy" data-kept={kept ? '' : undefined}>
      <label>
        <input
          type="radio"
          className="sui-sr"
          name={`keep-${photo.id}`}
          checked={kept}
          disabled={copy.moving}
          onChange={onKeep}
        />
        <span className="cln-picture">
          <Picture photo={photo.id} alt={photo.caption ?? say('Photo without a caption')} large />
          <span className="cln-mark" data-kept={kept ? '' : undefined}>
            {kept && <Icon name="check" />}
            {copy.moving ? say('Moving') : kept ? say('Stays') : say('Same photo')}
          </span>
        </span>
        <b>{copy.name}</b>
        <span className="cln-folder">
          <Icon name="folder" />
          {copy.folder || say('Top folder')}
        </span>
        <span className="sui-small sui-muted">
          {[copy.standard_name && say('Standard name'), copy.usernames.length > 0 && say('Folder of {names}', { names: copy.usernames.join(', ') })]
            .filter(Boolean)
            .join(', ')}
        </span>
      </label>
      <MoveProblem code={copy.problem} />
    </li>
  );
}

function Choice({ photo, again, onDone }: { photo: SamePhoto; again: () => Promise<void>; onDone: () => void }) {
  const staying = photo.copies.filter((copy) => !copy.moving);
  const [chosen, setChosen] = useState<number>();
  /** What is asked about. A file that arrives or goes meanwhile does not change the question. */
  const [asked, setAsked] = useState<{ keep: PhotoCopy; leaving: PhotoCopy[] }>();
  const { busy, refused, run } = useChange(again);
  const keep = staying.find((copy) => copy.place === chosen) ?? staying[0];
  const leaving = staying.filter((copy) => copy !== keep);
  const send = async (decision: () => Promise<unknown>) => {
    const done = await run(decision);
    setAsked(undefined);
    if (done) onDone();
  };
  return (
    <>
      <Panel className="cln-choice">
        <Refused problem={refused} />
        <ul className="cln-copies" role="radiogroup" aria-label={say('Choose the photo that stays')}>
          {photo.copies.map((copy) => (
            <Copy key={copy.place} photo={photo} copy={copy} kept={copy === keep} onKeep={() => setChosen(copy.place)} />
          ))}
        </ul>
        <div className="cln-actions">
          <Tag tone="ok">
            <Icon name="shield-check" />
            {say('Exactly the same file')}
          </Tag>
          <span className="sui-small sui-muted">
            {photo.width && photo.height ? `${photo.width} × ${photo.height}, ` : ''}
            {fileSize(photo.bytes)}
          </span>
          <div>
            <Button
              icon="layers-2"
              disabled={busy || leaving.length === 0}
              onClick={() => void send(() => changes.keepAll(photo.id, staying.map((copy) => copy.place)))}
            >
              {say('Keep all')}
            </Button>
            <Button tone="primary" icon="check" disabled={busy || leaving.length === 0} onClick={() => keep && setAsked({ keep, leaving })}>
              {say('Keep the chosen one')}
            </Button>
          </div>
        </div>
      </Panel>
      <Dialog
        open={Boolean(asked)}
        title={say('Move {count} file to the trash?|Move {count} files to the trash?', { count: asked?.leaving.length ?? 0 })}
        onClose={() => !busy && setAsked(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => setAsked(undefined)}>
              {say('Cancel')}
            </Button>
            <Button
              tone="primary"
              icon="trash-2"
              disabled={busy}
              onClick={() =>
                asked && void send(() => changes.keepOne(photo.id, asked.keep.place, asked.leaving.map((copy) => copy.place)))
              }
            >
              {say('Move to the trash')}
            </Button>
          </>
        }
      >
        <ul className="cln-files">
          {asked?.leaving.map((copy) => (
            <li key={copy.place}>
              <Icon name="trash-2" />
              <span>
                <b>{copy.name}</b>
                <span className="sui-small sui-muted">{copy.folder}</span>
              </span>
            </li>
          ))}
          {asked && (
            <li data-kept="">
              <Icon name="check" />
              <span>
                <b>{asked.keep.name}</b>
                <span className="sui-small sui-muted">{say('{folder}, stays as it is', { folder: asked.keep.folder })}</span>
              </span>
            </li>
          )}
        </ul>
        <p>{say('You can put it back from the trash at any time.')}</p>
      </Dialog>
    </>
  );
}

export function Same({ list }: { list: Pages<SamePhoto> }) {
  // The place in the list stays when the photo leaves it.
  const [chosen, setChosen] = useState({ id: 0, at: 0 });
  const photos = list.rows ?? [];
  const photo = photos.find((one) => one.id === chosen.id) ?? photos[Math.min(chosen.at, photos.length - 1)];
  const next = () => {
    const at = photos.findIndex((one) => one === photo);
    const following = [...photos.slice(at + 1), ...photos.slice(0, at)].find((one) => !isMoving(one));
    if (following) setChosen({ id: following.id, at: photos.indexOf(following) });
  };
  if (list.rows?.length === 0 && !list.problem)
    return (
      <Empty icon="copy-check" title={say('No identical photos')}>
        <p>{say('A file that is in two places is shown here.')}</p>
      </Empty>
    );
  if (!list.rows && list.problem) return <End list={list} />;
  return (
    <div className="cln-same">
      <div className="cln-list">
        <ul aria-label={say('Identical photos')}>
          {photos.map((one, at) => (
            <li key={one.id}>
              <button
                type="button"
                aria-current={one === photo ? 'true' : undefined}
                onClick={() => setChosen({ id: one.id, at })}
              >
                <span className="cln-stack">
                  <Picture photo={one.id} alt="" />
                </span>
                <span>
                  <b>{say('{count} place|{count} places', { count: one.copies.length })}</b>
                  {isMoving(one) && <span className="sui-small sui-muted">{say('Moving')}</span>}
                </span>
              </button>
            </li>
          ))}
        </ul>
        <End list={list} height={320} />
      </div>
      {photo && <Choice key={photo.id} photo={photo} again={list.again} onDone={next} />}
      {photo && (
        <Panel className="cln-after" title={say('If you keep one')}>
          <ul>
            {AFTER.map(({ icon, title, text }) => (
              <li key={title}>
                <Icon name={icon} />
                <span>
                  <b>{title}</b>
                  <span className="sui-small sui-muted">{text}</span>
                </span>
              </li>
            ))}
          </ul>
        </Panel>
      )}
    </div>
  );
}
