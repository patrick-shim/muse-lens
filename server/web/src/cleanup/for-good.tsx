// Removing chosen files of the trash for good. Choosing is a state of its own, in which nothing
// can be taken back, so that neither button is pressed for the other. Then the owner is told
// what is lost and has to say that it is meant.
import { useState } from 'react';
import { Button, Dialog, Icon, Switch, count, fileSize } from 'muselens-ui';
import type { TrashedPhoto } from '../../../generated/web-v1';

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
      <div className="cln-choosing" role="group" aria-label="아주 지울 사진 고르기">
        <b role="status">{chosen.length === 0 ? `아주 지울 사진을 고르세요. 한 번에 ${count(MOST)}장까지 됩니다` : `${count(chosen.length)}장, ${fileSize(sizeOf(chosen))}`}</b>
        <Button disabled={busy || all.length === 0} onClick={() => onChoose(everything ? [] : most)}>
          {everything && all.length > 0 ? '모두 풀기' : '보이는 사진 모두'}
        </Button>
        <Button disabled={busy} onClick={onStop}>
          그만두기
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
          아주 지우기
        </Button>
      </div>
      <Dialog
        open={Boolean(asked)}
        title={`사진 ${count(files.length)}장을 아주 지울까요?`}
        onClose={close}
        footer={
          <>
            <Button
              tone="danger"
              icon="trash-2"
              disabled={busy || !meant}
              onClick={() => void onDelete(files).then(() => setAsked(undefined))}
            >
              아주 지우기
            </Button>
            <Button disabled={busy} onClick={close}>
              취소
            </Button>
          </>
        }
      >
        <ul className="cln-files">
          <li>
            <Icon name="trash-2" />
            <span>
              <b>
                {count(files.length)}장, {fileSize(sizeOf(files))}를 NAS에서 지웁니다
              </b>
              <span className="sui-small sui-muted">휴지통에서도 사라지고, 되돌릴 수 없습니다. 캡션과 기록은 남고, 같은 사진이 다시 받아지면 그 캡션이 그대로 붙습니다.</span>
            </span>
          </li>
          {only > 0 && (
            <li>
              <Icon name="triangle-alert" />
              <span>
                <b>{count(only)}장은 NAS에 이것뿐입니다</b>
                <span className="sui-small sui-muted">지우면 같은 사진이 남지 않습니다.</span>
              </span>
            </li>
          )}
          {back > 0 && (
            <li>
              <Icon name="refresh-cw" />
              <span>
                <b>{count(back)}장은 다시 받아질 수 있습니다</b>
                <span className="sui-small sui-muted">인스타그램 포스트에 아직 있으면 다음 수집 때 다시 저장합니다.</span>
              </span>
            </li>
          )}
        </ul>
        <div className="cln-meant">
          <span aria-hidden="true">되돌릴 수 없다는 것을 확인했습니다</span>
          <Switch label="되돌릴 수 없다는 것을 확인했습니다" checked={meant} disabled={busy} onChange={setMeant} />
        </div>
      </Dialog>
    </>
  );
}
