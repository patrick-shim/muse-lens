import { useState } from 'react';
import { Button, Dialog, SettingRow, TextField } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { ask } from '../parts/bridge';
import { say } from '../../shared/words/say';

/** What the server and the other computers call this one. */
export function OwnName({ name }: { name: string }) {
  const [wish, setWish] = useState(name);
  const wanted = wish.trim();
  return (
    <form
      className="own-name"
      onSubmit={(event) => {
        event.preventDefault();
        ask({ type: 'computer-name', name: wanted });
      }}
    >
      <TextField label={say('Name of this computer')} note={say('The server screens and the app on other computers show this name.')} value={wish} maxLength={64} autoComplete="off" spellCheck={false} onChange={(event) => setWish(event.target.value)} />
      <Button type="submit" disabled={!wanted || wanted === name}>
        {say('Change the name')}
      </Button>
    </form>
  );
}

/** Takes this computer out of the server, after one more question. */
export function Leaving({ view }: { view: AppView }) {
  const [sure, setSure] = useState(false);
  const collects = ['working', 'waiting'].includes(view.run.state);
  return (
    <>
      <SettingRow title={say('Disconnect')} note={collects ? say('You cannot disconnect while photos are being collected. Pause first.') : say('Takes this computer off the server when you no longer use it.')}>
        <Button disabled={collects || view.engine.connection !== 'connected'} onClick={() => setSure(true)}>
          {say('Disconnect')}
        </Button>
      </SettingRow>
      <Dialog
        open={sure}
        title={say('Disconnect this computer?')}
        onClose={() => setSure(false)}
        footer={
          <>
            <Button onClick={() => setSure(false)}>{say('Leave it')}</Button>
            <Button
              tone="primary"
              onClick={() => {
                setSure(false);
                ask({ type: 'disconnect' });
              }}
            >
              {say('Disconnect')}
            </Button>
          </>
        }
      >
        <p>{say('This app no longer collects photos. Another computer can continue with the current profile, and sets that are collected at intervals stay on the server.')}</p>
        <p className="sui-muted">{say('The saved photos stay as they are. To use it again, ask to connect and accept it on the server.')}</p>
      </Dialog>
    </>
  );
}
