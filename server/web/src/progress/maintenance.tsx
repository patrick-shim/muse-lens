// One button stops all work, so that the NAS or the computers may be restarted, and one starts
// it again.
import { useState } from 'react';
import { Button, Dialog, Notice, Panel, Status } from 'muselens-ui';
import type { Maintenance } from '../../../generated/web-v1';
import { useWish } from '../base/live';
import { say } from '../words/say';

/** What is still being finished, in one line. */
function left({ left }: Maintenance): string {
  const parts = [
    left.computers > 0 && say('{count} computer to finish|{count} computers to finish', { count: left.computers }),
    left.photos > 0 && say('{count} photo to save|{count} photos to save', { count: left.photos }),
    left.captions > 0 && say('{count} caption to write|{count} captions to write', { count: left.captions }),
  ].filter(Boolean);
  return parts.length ? say('Still to do: {work}.', { work: parts.join(', ') }) : '';
}

/** Above every screen while the work stands still, so that nobody forgets it. */
export function MaintenanceNotice({ maintenance, read }: { maintenance: Maintenance | undefined; read: () => void }) {
  const wish = useWish(read);
  if (!maintenance || maintenance.state === 'working') return null;
  const failed = wish.failed && <span role="alert"> {wish.failed}</span>;
  const again = (
    <Button tone="primary" disabled={wish.busy} onClick={() => void wish.send(false)}>
      {say('Start again')}
    </Button>
  );
  if (maintenance.state === 'starting')
    return (
      <Notice
        tone="warn"
        title={say('Starting again')}
        actions={
          <Button disabled={wish.busy} onClick={() => void wish.send(true)}>
            {say('Stay stopped')}
          </Button>
        }
      >
        {say('It checks whether the NAS can be written to. Then the work continues by itself.')}{failed}
      </Notice>
    );
  return maintenance.state === 'stopping' ? (
    <Notice tone="warn" title={say('Finishing the work at hand')} actions={again}>
      {left(maintenance)} {say('You are told here when it is done. Leave the NAS on until then.')}{failed}
    </Notice>
  ) : (
    <Notice tone="ok" title={say('Everything has stopped. The NAS and the computers may be turned off')} actions={again}>
      {say('Collecting, captions, the daily backup and updates are waiting. Press Start again when you are done.')}{failed}
    </Notice>
  );
}

export function MaintenancePanel({ maintenance, read }: { maintenance: Maintenance; read: () => void }) {
  const wish = useWish(read);
  const [asks, setAsks] = useState(false);
  const works = maintenance.state === 'working';
  return (
    <Panel title={say('Maintenance')} action={<Status tone={works ? 'ok' : 'warn'}>{works ? say('Working') : say('Stopped')}</Status>}>
      <p>{say('Stops all work safely before the NAS or a computer is restarted. What is being saved is finished first.')}</p>
      {works && (
        <Button disabled={wish.busy} onClick={() => setAsks(true)}>
          {say('Stop everything')}
        </Button>
      )}
      {wish.failed && <p role="alert">{wish.failed}</p>}
      <Dialog
        open={asks}
        title={say('Stop all work?')}
        onClose={() => setAsks(false)}
        footer={
          <>
            <Button onClick={() => setAsks(false)}>{say('Cancel')}</Button>
            <Button
              tone="primary"
              onClick={() => {
                setAsks(false);
                void wish.send(true);
              }}
            >
              {say('Stop')}
            </Button>
          </>
        }
      >
        <p>{say('Collecting and captions stop on every computer and wait until you press Start again. The photos you have stay.')}</p>
      </Dialog>
    </Panel>
  );
}
