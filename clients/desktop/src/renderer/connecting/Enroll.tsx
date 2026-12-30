import { useState } from 'react';
import { Button, Notice, TextField } from '../../../../../ui/src';
import type { Joining } from '../../shared/view';
import { ask } from '../parts/bridge';
import { say } from '../../shared/words/say';

/** Connects this computer: the address of the server, then its owner accepts the number there. */
export function Enroll({ joining }: { joining: Joining }) {
  const [address, setAddress] = useState(joining.server);
  const [computer, setComputer] = useState(joining.computer);
  if (joining.busy)
    return (
      <div className="enroll" role="status">
        {joining.givingUp ? (
          <p className="sui-muted">{say('Taking back the request to connect.')}</p>
        ) : joining.digits ? (
          <>
            <p className="sui-muted">{say("Under 'Computers' on the server screens, check that the number is the same and press 'Accept'. Then it continues by itself.")}</p>
            <output className="enroll-digits" aria-label={say('Number to compare {digits}', { digits: [...joining.digits].join(' ') })}>
              {joining.digits.slice(0, 3)} {joining.digits.slice(3)}
            </output>
            <p className="sui-small sui-faint">{say('If it is not accepted within 10 minutes, you have to ask again.')}</p>
          </>
        ) : (
          <p className="sui-muted">{say('Asking the server to connect.')}</p>
        )}
        {!joining.givingUp && (
          <div className="enroll-end">
            <Button onClick={() => ask({ type: 'enroll-stop' })}>{say('Cancel')}</Button>
          </div>
        )}
      </div>
    );
  return (
    <form
      className="enroll"
      onSubmit={(event) => {
        event.preventDefault();
        ask({ type: 'enroll', code: address.trim(), computer: computer.trim() });
      }}
    >
      {joining.problem && (
        <Notice tone="warn" title={say('It could not connect')}>
          {joining.problem}
        </Notice>
      )}
      <p className="sui-muted">{say('Enter the address of the server and accept this computer on the server screens. That is all. {more}', { more: joining.server ? say('If only the address of a server you used before has changed, it continues right away without being accepted.') : say('All other settings come from the server.') })}</p>
      <TextField label={say('Address of the server')} note={say('The address that you use to open the server screens in the browser. You can paste it as it is.')} value={address} autoFocus autoComplete="off" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
      <TextField label={say('Name of this computer')} note={say('The server screens show this name.')} value={computer} maxLength={64} onChange={(e) => setComputer(e.target.value)} />
      <Button tone="primary" type="submit" disabled={!address.trim() || !computer.trim()}>
        {say('Ask to connect')}
      </Button>
    </form>
  );
}
