// The files in the trash. They stay there until the owner takes them back, or chooses them and
// removes them for good. Nothing leaves it by itself.
import { useState } from 'react';
import { Button, Empty, Icon, Tag, date, fileSize } from 'muselens-ui';
import type { TrashedPhoto } from '../../../generated/web-v1';
import { changes, useChange, type Pages } from './data';
import { Choosing } from './for-good';
import { Refused } from '../base/reading';
import { End, MoveProblem, Picture } from './parts';
import { say } from '../words/say';

function About({ file, chosen }: { file: TrashedPhoto; chosen?: boolean }) {
  return (
    <>
      <span className="cln-picture">
        <Picture photo={file.photo} alt="" />
        {chosen ? (
          <span className="cln-mark" data-leaves="">
            <Icon name="check" />
            {say('To delete')}
          </span>
        ) : (
          file.only_here && <span className="cln-mark">{say('Only copy')}</span>
        )}
      </span>
      <b className="cln-name">{file.name}</b>
      <span className="cln-folder">
        <Icon name="folder" />
        {file.folder || say('Top folder')}
      </span>
      <span className="cln-size">
        <span className="sui-small sui-muted">
          {file.trashed_at ? say('Moved {day}', { day: date(new Date(file.trashed_at)) }) : say('Day not known')}
        </span>
        <Tag>{fileSize(file.bytes)}</Tag>
      </span>
    </>
  );
}

export function Trash({ list }: { list: Pages<TrashedPhoto> }) {
  const { busy, refused, run } = useChange(list.again);
  /** The files that are chosen, while the owner chooses. */
  const [places, setPlaces] = useState<ReadonlySet<number>>();
  if (list.rows?.length === 0 && !list.problem)
    return (
      <Empty icon="trash-2" title={say('The trash is empty')}>
        <p>{say('Photos that you move to the trash can be put back here.')}</p>
      </Empty>
    );
  const rows = list.rows ?? [];
  const free = rows.filter((file) => !file.moving && !file.deleting);
  const choose = (files: readonly TrashedPhoto[]) => setPlaces(new Set(files.map((file) => file.place)));
  const chosen = free.filter((file) => places?.has(file.place));
  const toggle = (file: TrashedPhoto) =>
    choose(chosen.includes(file) ? chosen.filter((one) => one !== file) : [...chosen, file]);
  return (
    <>
      {places ? (
        <Choosing
          all={free}
          chosen={chosen}
          busy={busy}
          onChoose={choose}
          onStop={() => setPlaces(undefined)}
          onDelete={async (files) => {
            if (await run(() => changes.deleteForGood(files))) setPlaces(undefined);
          }}
        />
      ) : (
        <div className="cln-choosing">
          <Button icon="trash-2" disabled={busy || free.length === 0} onClick={() => choose([])}>
            {say('Choose photos to delete for good')}
          </Button>
        </div>
      )}
      <Refused problem={refused} />
      <ul className="cln-trash" aria-label={say('Trash')}>
        {rows.map((file) => (
          <li key={file.place}>
            {places && free.includes(file) ? (
              <label>
                <input
                  type="checkbox"
                  className="sui-sr"
                  aria-label={file.name}
                  checked={places.has(file.place)}
                  disabled={busy}
                  onChange={() => toggle(file)}
                />
                <About file={file} chosen={places.has(file.place)} />
              </label>
            ) : (
              <About file={file} />
            )}
            <MoveProblem code={file.problem} />
            {file.moving || file.deleting ? (
              <span className="sui-small sui-muted">{file.deleting ? say('Deleting') : say('Putting back')}</span>
            ) : (
              !places && (
                <Button
                  icon="rotate-ccw"
                  disabled={busy}
                  aria-label={say('Put back {name}', { name: file.name })}
                  onClick={() => void run(() => changes.restore(file.place))}
                >
                  {say('Put back')}
                </Button>
              )
            )}
          </li>
        ))}
      </ul>
      <End list={list} height={320} />
    </>
  );
}
