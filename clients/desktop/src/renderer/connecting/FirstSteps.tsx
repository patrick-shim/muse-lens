import { Button, Icon, Notice } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import type { Place } from '../parts/hooks';

/** What a new owner does before the first photo, one after the other. */
export function FirstSteps({ view: { engine, signedIn }, go }: { view: AppView; go: (to: Place) => void }) {
  const { joining } = engine;
  const connected = engine.connection !== 'needs_code';
  const steps = [
    {
      title: '서버에 연결하기',
      text: joining.busy
        ? joining.digits
          ? `서버 화면의 '컴퓨터'에서 확인 번호 ${joining.digits.slice(0, 3)} ${joining.digits.slice(3)}을 수락해 주세요.`
          : '서버에 연결을 요청하고 있습니다.'
        : '서버 주소를 넣고, 서버 화면에서 이 컴퓨터를 수락합니다.',
      done: connected,
      action: { label: joining.busy ? '연결 보기' : '연결하기', to: 'settings' as const },
    },
    {
      title: '받을 프로필 추가하기',
      text: '인스타그램 계정 이름과 사진을 저장할 폴더를 정합니다. 서버에 있던 프로필은 연결하면 그대로 나옵니다.',
      done: false,
      action: { label: '프로필 추가', to: 'new-profile' as const },
    },
    {
      title: '새 사진 받기',
      text: signedIn ? '버튼 하나로 새로 올라온 사진만 받습니다.' : '처음 받을 때 인스타그램 로그인 화면이 열립니다. 거기서 직접 로그인하면 이어서 받습니다.',
      done: false,
    },
  ];
  const now = steps.findIndex((step) => !step.done);
  return (
    <>
      {joining.problem && (
        <Notice tone="warn" title="서버에 연결하지 못했습니다">
          {joining.problem}
        </Notice>
      )}
      <ol className="first-steps" aria-label="처음 할 일">
      {steps.map(({ title, text, done, action }, i) => (
        <li key={title} data-state={done ? 'done' : i === now ? 'now' : undefined} aria-current={i === now ? 'step' : undefined}>
          <span>{done ? <Icon name="check" /> : i + 1}</span>
          <div>
            <b>{title}</b>
            {text}
          </div>
          {i === now && action && (
            <Button tone="primary" onClick={() => go(action.to)}>
              {action.label}
            </Button>
          )}
        </li>
      ))}
    </ol>
    </>
  );
}
