// Another password for the administrator. It ends every session, so the page asks to sign in again.
import { useState } from 'react';
import { Button, Panel, TextField } from 'muselens-ui';
import { Refused } from '../base/reading';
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
    <Panel title="관리자 비밀번호" className="set-panel">
      <p className="sui-muted">바꾸면 모든 브라우저에서 다시 로그인해야 합니다. 연결된 컴퓨터는 그대로입니다.</p>
      <Refused problem={refused} />
      <form
        className="set-password"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && !busy) void change(current, next);
        }}
      >
        <TextField label="지금 비밀번호" type="password" autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} />
        <TextField label="새 비밀번호" type="password" autoComplete="new-password" note={`${AT_LEAST}자 이상`} value={next} onChange={(event) => setNext(event.target.value)} />
        <TextField
          label="새 비밀번호 한 번 더"
          type="password"
          autoComplete="new-password"
          {...(differs && { problem: '위의 새 비밀번호와 다릅니다' })}
          value={again}
          onChange={(event) => setAgain(event.target.value)}
        />
        <Button type="submit" tone="primary" disabled={!ready || busy}>
          바꾸기
        </Button>
      </form>
    </Panel>
  );
}
