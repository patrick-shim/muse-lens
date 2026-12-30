// Another password for the administrator. It ends every session, so the page asks to sign in again.
import { useState } from 'react';
import { Button, Panel, TextField } from 'muselens-ui';
import { Refused } from '../base/reading';
import { say } from '../words/say';
import { usePassword } from './data';

const AT_LEAST = 14;

export function PasswordPanel() {
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [again, setAgain] = useState('');
  const { busy, refused, change } = usePassword();
  const differs = again !== '' && again !== next;
  const ready = current !== '' && [...next].length >= AT_LEAST && next === again;
  return (
    <Panel title={say('Password of the administrator')}>
      <p className="sui-muted">{say('Afterwards every browser has to sign in again. Connected computers stay connected.')}</p>
      <Refused problem={refused} />
      <form
        className="set-password"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && !busy) void change(current, next);
        }}
      >
        <TextField label={say('Present password')} type="password" autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} />
        <TextField label={say('New password')} type="password" autoComplete="new-password" note={say('At least {count} characters', { count: AT_LEAST })} value={next} onChange={(event) => setNext(event.target.value)} />
        <TextField
          label={say('New password once more')}
          type="password"
          autoComplete="new-password"
          {...(differs && { problem: say('It differs from the new password above') })}
          value={again}
          onChange={(event) => setAgain(event.target.value)}
        />
        <Button type="submit" tone="primary" disabled={!ready || busy}>
          {say('Change the password')}
        </Button>
      </form>
    </Panel>
  );
}
