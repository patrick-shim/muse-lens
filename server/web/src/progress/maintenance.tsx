// One button stops all work, so that the NAS or the computers may be restarted, and one starts
// it again.
import { useState } from 'react';
import { Button, Dialog, Notice, Panel, Status } from 'muselens-ui';
import type { Maintenance } from '../../../generated/web-v1';
import { useWish } from '../base/live';

const count = (value: number) => value.toLocaleString('ko-KR');

/** What is still being finished, in one line. */
function left({ left }: Maintenance): string {
  const parts = [
    left.computers > 0 && `수집을 마치는 컴퓨터 ${count(left.computers)}대`,
    left.photos > 0 && `저장할 사진 ${count(left.photos)}장`,
    left.captions > 0 && `쓰고 있는 캡션 ${count(left.captions)}개`,
  ].filter(Boolean);
  return parts.length ? `남은 일: ${parts.join(', ')}.` : '';
}

/** Above every screen while the work stands still, so that nobody forgets it. */
export function MaintenanceNotice({ maintenance, read }: { maintenance: Maintenance | undefined; read: () => void }) {
  const wish = useWish(read);
  if (!maintenance || maintenance.state === 'working') return null;
  const failed = wish.failed && <span role="alert"> {wish.failed}</span>;
  const again = (
    <Button tone="primary" disabled={wish.busy} onClick={() => void wish.send(false)}>
      다시 시작
    </Button>
  );
  if (maintenance.state === 'starting')
    return (
      <Notice
        tone="warn"
        title="다시 시작하고 있습니다"
        actions={
          <Button disabled={wish.busy} onClick={() => void wish.send(true)}>
            계속 멈춤
          </Button>
        }
      >
        NAS에 쓸 수 있는지 확인합니다. 확인되면 하던 일을 저절로 이어서 합니다.{failed}
      </Notice>
    );
  return maintenance.state === 'stopping' ? (
    <Notice tone="warn" title="하던 일을 마치고 있습니다" actions={again}>
      {left(maintenance)} 다 마치면 여기에 알려 드립니다. 그때까지 NAS를 끄지 마세요.{failed}
    </Notice>
  ) : (
    <Notice tone="ok" title="모두 멈췄습니다. 이제 NAS나 컴퓨터를 꺼도 됩니다" actions={again}>
      수집, 캡션, 매일 하는 백업과 업데이트가 기다립니다. 점검이 끝나면 다시 시작을 눌러 주세요.{failed}
    </Notice>
  );
}

export function MaintenancePanel({ maintenance, read }: { maintenance: Maintenance; read: () => void }) {
  const wish = useWish(read);
  const [asks, setAsks] = useState(false);
  const works = maintenance.state === 'working';
  return (
    <Panel title="점검" action={<Status tone={works ? 'ok' : 'warn'}>{works ? '일하는 중' : '멈춤'}</Status>}>
      <p>NAS나 컴퓨터를 다시 켜기 전에 모든 일을 안전하게 멈춥니다. 하던 저장은 마치고 멈춥니다.</p>
      {works && (
        <Button disabled={wish.busy} onClick={() => setAsks(true)}>
          모두 멈추기
        </Button>
      )}
      {wish.failed && <p role="alert">{wish.failed}</p>}
      <Dialog
        open={asks}
        title="모든 일을 멈출까요?"
        onClose={() => setAsks(false)}
        footer={
          <>
            <Button onClick={() => setAsks(false)}>취소</Button>
            <Button
              tone="primary"
              onClick={() => {
                setAsks(false);
                void wish.send(true);
              }}
            >
              멈추기
            </Button>
          </>
        }
      >
        <p>모든 컴퓨터의 수집과 캡션이 멈추고, 다시 시작을 누를 때까지 기다립니다. 받은 사진은 그대로 있습니다.</p>
      </Dialog>
    </Panel>
  );
}
