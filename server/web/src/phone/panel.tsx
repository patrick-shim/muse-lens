// The phones that are notified when the owner has something to do.
import { Button, Panel, Skeleton, Status, ago, inEachLanguage } from 'muselens-ui';
import type { Phone } from '../../../generated/web-v1';
import type { Ability } from './browser';
import { usePhones } from './data';
import { say } from '../words/say';

const HELP: Readonly<Record<Exclude<Ability, 'ready'>, string>> = inEachLanguage(() => ({
  needs_https: say('To get them on this device, open this page at an address that starts with https.'),
  in_app: say('This app tells you by itself. To get them on a phone, open this page in the browser of the phone.'),
  needs_home_screen:
    say('On an iPhone it has to be on the Home Screen first. Press the share button of Safari, choose "Add to Home Screen", open MuseLens from there and turn on notifications here.'),
  denied: say('Notifications are turned off on this device. Allow them for MuseLens in its settings and open this page again.'),
  cannot: say('This browser cannot get notifications. Use another one.'),
}));

function standing(phone: Phone, now: Date) {
  if (phone.failed) return say('The last notification did not arrive');
  return phone.reached_at ? say('Last notification {when}', { when: ago(new Date(phone.reached_at), now) }) : say('None was sent yet');
}

export function PhonesPanel({ now }: { now: Date }) {
  const { known, own, can, busy, told, add, attempt, remove } = usePhones();
  if (!known) return <Skeleton height={160} />;
  const here = known.phones.some((phone) => phone.id === own);
  return (
    <Panel
      title={say('Phones')}
      action={<Status tone={known.phones.length ? 'ok' : 'off'}>{known.phones.length ? say('{count} device|{count} devices', { count: known.phones.length }) : say('Off')}</Status>}
    >
      <p>{say('Your phone tells you when something needs you. What solves itself is not told.')}</p>
      {known.phones.length > 0 && (
        <ul className="phones" aria-label={say('Devices that are notified')}>
          {known.phones.map((phone) => (
            <li key={phone.id}>
              <span>
                <b>{phone.name}</b>
                {phone.id === own && ` ${say('(this device)')}`}
                <small>{standing(phone, now)}</small>
              </span>
              <Button disabled={busy} onClick={() => void attempt(phone)}>
                {say('Test')}
              </Button>
              <Button disabled={busy} onClick={() => void remove(phone)}>
                {say('Turn off')}
              </Button>
            </li>
          ))}
        </ul>
      )}
      {!here &&
        (can === 'ready' ? (
          <Button tone="primary" disabled={busy} onClick={() => void add(known.key)}>
            {say('Notify this device')}
          </Button>
        ) : (
          <p>{HELP[can]}</p>
        ))}
      {told && <p role={told.bad ? 'alert' : 'status'}>{told.text}</p>}
    </Panel>
  );
}
