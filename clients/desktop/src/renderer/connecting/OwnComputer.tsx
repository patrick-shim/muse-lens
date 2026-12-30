import { useState } from 'react';
import { Button, Dialog, SettingRow, TextField } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { ask } from '../parts/bridge';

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
      <TextField label="이 컴퓨터 이름" note="서버 화면과 다른 컴퓨터의 앱에 이 이름으로 보입니다." value={wish} maxLength={64} autoComplete="off" spellCheck={false} onChange={(event) => setWish(event.target.value)} />
      <Button type="submit" disabled={!wanted || wanted === name}>
        이름 바꾸기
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
      <SettingRow title="연결 끊기" note={collects ? '사진을 받는 중에는 끊을 수 없습니다. 먼저 일시정지해 주세요.' : '이 컴퓨터를 더 쓰지 않을 때 서버에서 뺍니다.'}>
        <Button disabled={collects || view.engine.connection !== 'connected'} onClick={() => setSure(true)}>
          연결 끊기
        </Button>
      </SettingRow>
      <Dialog
        open={sure}
        title="이 컴퓨터의 연결을 끊을까요?"
        onClose={() => setSure(false)}
        footer={
          <>
            <Button onClick={() => setSure(false)}>그대로 두기</Button>
            <Button
              tone="primary"
              onClick={() => {
                setSure(false);
                ask({ type: 'disconnect' });
              }}
            >
              연결 끊기
            </Button>
          </>
        }
      >
        <p>이 앱은 더 이상 사진을 받지 않습니다. 하던 프로필은 다른 컴퓨터가 이어서 받을 수 있고, 주기마다 받던 묶음은 서버에 남아 있습니다.</p>
        <p className="sui-muted">저장한 사진은 그대로 있습니다. 다시 쓰려면 연결을 요청하고 서버에서 수락하면 됩니다.</p>
      </Dialog>
    </>
  );
}
