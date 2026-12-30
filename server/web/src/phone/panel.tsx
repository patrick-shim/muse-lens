// The phones that are notified when the owner has something to do.
import { Button, Panel, Status, ago } from 'muselens-ui';
import type { Phone } from '../../../generated/web-v1';
import type { Ability } from './browser';
import { usePhones } from './data';

const HELP: Record<Exclude<Ability, 'ready'>, string> = {
  needs_https: '이 기기에서 받으려면 https로 시작하는 주소로 이 화면을 열어 주세요.',
  in_app: '이 앱은 스스로 알려 드립니다. 휴대폰에서 받으려면 휴대폰의 브라우저로 이 화면을 열어 주세요.',
  needs_home_screen:
    '아이폰에서는 먼저 홈 화면에 추가해야 합니다. Safari의 공유 버튼을 누르고 "홈 화면에 추가"를 고른 뒤, 홈 화면의 MuseLens를 열어 여기서 알림을 켜 주세요.',
  denied: '이 기기에서 알림이 꺼져 있습니다. 기기의 설정에서 MuseLens의 알림을 허용한 뒤 다시 열어 주세요.',
  cannot: '이 브라우저는 알림을 받지 못합니다. 다른 브라우저로 열어 주세요.',
};

function standing(phone: Phone, now: Date) {
  if (phone.failed) return '마지막 알림이 가지 않았습니다';
  return phone.reached_at ? `마지막 알림 ${ago(new Date(phone.reached_at), now)}` : '아직 보낸 알림이 없습니다';
}

export function PhonesPanel({ now }: { now: Date }) {
  const { known, own, can, busy, told, add, attempt, remove } = usePhones();
  // At home there is no https, and there is no other address. So nobody is sent to look for one.
  if (!known || ((can === 'needs_https' || can === 'in_app') && !known.phones.length)) return null;
  const here = known.phones.some((phone) => phone.id === own);
  return (
    <Panel
      title="휴대폰 알림"
      action={<Status tone={known.phones.length ? 'ok' : 'off'}>{known.phones.length ? `${known.phones.length}대` : '꺼짐'}</Status>}
    >
      <p>직접 하셔야 할 일이 생기면 휴대폰으로 알려 드립니다. 저절로 풀리는 일은 알리지 않습니다.</p>
      {known.phones.length > 0 && (
        <ul className="phones" aria-label="알림을 받는 기기">
          {known.phones.map((phone) => (
            <li key={phone.id}>
              <span>
                <b>{phone.name}</b>
                {phone.id === own && ' (이 기기)'}
                <small>{standing(phone, now)}</small>
              </span>
              <Button disabled={busy} onClick={() => void attempt(phone)}>
                시험
              </Button>
              <Button disabled={busy} onClick={() => void remove(phone)}>
                끄기
              </Button>
            </li>
          ))}
        </ul>
      )}
      {!here &&
        (can === 'ready' ? (
          <Button tone="primary" disabled={busy} onClick={() => void add(known.key)}>
            이 기기로 알림 받기
          </Button>
        ) : (
          <p>{HELP[can]}</p>
        ))}
      {told && <p role={told.bad ? 'alert' : 'status'}>{told.text}</p>}
    </Panel>
  );
}
