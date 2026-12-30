import { useState } from 'react';
import { Button, Notice, TextField } from '../../../../../ui/src';
import type { Joining } from '../../shared/view';
import { ask } from '../parts/bridge';

/** Connects this computer: the address of the server, then its owner accepts the number there. */
export function Enroll({ joining }: { joining: Joining }) {
  const [address, setAddress] = useState(joining.server);
  const [computer, setComputer] = useState(joining.computer);
  if (joining.busy)
    return (
      <div className="enroll" role="status">
        {joining.givingUp ? (
          <p className="sui-muted">연결 요청을 거두고 있습니다.</p>
        ) : joining.digits ? (
          <>
            <p className="sui-muted">서버 화면의 '컴퓨터'에서 같은 번호인지 보고 '수락'을 누르세요. 수락하면 저절로 이어집니다.</p>
            <output className="enroll-digits" aria-label={`확인 번호 ${[...joining.digits].join(' ')}`}>
              {joining.digits.slice(0, 3)} {joining.digits.slice(3)}
            </output>
            <p className="sui-small sui-faint">10분 안에 수락하지 않으면 다시 요청해야 합니다.</p>
          </>
        ) : (
          <p className="sui-muted">서버에 연결을 요청하고 있습니다.</p>
        )}
        {!joining.givingUp && (
          <div className="enroll-end">
            <Button onClick={() => ask({ type: 'enroll-stop' })}>그만두기</Button>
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
        <Notice tone="warn" title="연결하지 못했습니다">
          {joining.problem}
        </Notice>
      )}
      <p className="sui-muted">서버 주소를 넣고 서버 화면에서 이 컴퓨터를 수락하면 끝납니다. {joining.server ? '전에 연결한 서버의 주소만 바뀌었으면 수락 없이 바로 이어집니다.' : '나머지 설정은 서버에서 가져옵니다.'}</p>
      <TextField label="서버 주소" note="브라우저로 서버 화면을 열 때 쓰는 주소입니다. 그대로 붙여 넣어도 됩니다." value={address} autoFocus autoComplete="off" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
      <TextField label="이 컴퓨터 이름" note="서버 화면에 이 이름으로 보입니다." value={computer} maxLength={64} onChange={(e) => setComputer(e.target.value)} />
      <Button tone="primary" type="submit" disabled={!address.trim() || !computer.trim()}>
        연결 요청
      </Button>
    </form>
  );
}
