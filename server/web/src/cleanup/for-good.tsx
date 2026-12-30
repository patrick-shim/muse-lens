// Removing chosen files of the trash for good. Choosing is a state of its own, in which nothing
// can be taken back, so that neither button is pressed for the other. Then the owner is told
// what is lost and has to say that it is meant.
import { useState } from 'react';
import { Button, Dialog, Icon, Switch, count, fileSize } from 'muselens-ui';
import type { TrashedPhoto } from '../../../generated/web-v1';
import { say } from '../words/say';

/** As many as one request may name. */
const MOST = 500;
const sizeOf = (files: readonly TrashedPhoto[]) => files.reduce((sum, file) => sum + file.bytes, 0);

export function Choosing({
  all,
  chosen,
  busy,
  onChoose,
  onStop,
  onDelete,
}: {
  /** What the page shows and can go. */
  all: readonly TrashedPhoto[];
  chosen: readonly TrashedPhoto[];
  busy: boolean;
  onChoose: (files: readonly TrashedPhoto[]) => void;
  onStop: () => void;
  onDelete: (files: readonly TrashedPhoto[]) => Promise<void>;
}) {
  /** What is asked about. What the list becomes meanwhile does not change the question. */
  const [asked, setAsked] = useState<readonly TrashedPhoto[]>();
  const [meant, setMeant] = useState(false);
  const files = asked ?? [];
  const only = files.filter((file) => file.only_here).length;
  const back = files.filter((file) => file.comes_back).length;
  const most = all.slice(0, MOST);
  const everything = chosen.length >= most.length;
  const close = () => !busy && setAsked(undefined);
  return (
    <>
      <div className="cln-choosing" role="group" aria-label={say('Choose photos to delete for good')}>
        <b role="status">{chosen.length === 0 ? say('Choose the photos to delete for good, up to {most} at once', { most: count(MOST) }) : say('{count} photo, {size}|{count} photos, {size}', { count: chosen.length, size: fileSize(sizeOf(chosen)) })}</b>
        <Button disabled={busy || all.length === 0} onClick={() => onChoose(everything ? [] : most)}>
          {everything && all.length > 0 ? say('Choose none') : say('All that are shown')}
        </Button>
        <Button disabled={busy} onClick={onStop}>
          {say('Stop choosing')}
        </Button>
        <Button
          tone="danger"
          icon="trash-2"
          disabled={busy || chosen.length === 0 || chosen.length > MOST}
          onClick={() => {
            setMeant(false);
            setAsked(chosen);
          }}
        >
          {say('Delete for good')}
        </Button>
      </div>
      <Dialog
        open={Boolean(asked)}
        title={say('Delete {count} photo for good?|Delete {count} photos for good?', { count: files.length })}
        onClose={close}
        footer={
          <>
            <Button
              tone="danger"
              icon="trash-2"
              disabled={busy || !meant}
              onClick={() => void onDelete(files).then(() => setAsked(undefined))}
            >
              {say('Delete for good')}
            </Button>
            <Button disabled={busy} onClick={close}>
              {say('Cancel')}
            </Button>
          </>
        }
      >
        <ul className="cln-files">
          <li>
            <Icon name="trash-2" />
            <span>
              <b>
                {say('{count} photo, {size}, is deleted from the NAS|{count} photos, {size}, are deleted from the NAS', { count: files.length, size: fileSize(sizeOf(files)) })}
              </b>
              <span className="sui-small sui-muted">{say('They leave the trash too and cannot be taken back. Captions and records stay, and a photo that is collected again gets its caption back.')}</span>
            </span>
          </li>
          {only > 0 && (
            <li>
              <Icon name="triangle-alert" />
              <span>
                <b>{say('{count} photo is the only copy on the NAS|{count} photos are the only copy on the NAS', { count: only })}</b>
                <span className="sui-small sui-muted">{say('Once deleted, no copy is left.')}</span>
              </span>
            </li>
          )}
          {back > 0 && (
            <li>
              <Icon name="refresh-cw" />
              <span>
                <b>{say('{count} photo may be collected again|{count} photos may be collected again', { count: back })}</b>
                <span className="sui-small sui-muted">{say('If the post on Instagram still has them, the next collection saves them again.')}</span>
              </span>
            </li>
          )}
        </ul>
        <div className="cln-meant">
          <span aria-hidden="true">{say('I know that this cannot be taken back')}</span>
          <Switch label={say('I know that this cannot be taken back')} checked={meant} disabled={busy} onChange={setMeant} />
        </div>
      </Dialog>
    </>
  );
}
