import { Button, Icon, Notice } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import type { Place } from '../parts/hooks';
import { say } from '../../shared/words/say';

/** What a new owner does before the first photo, one after the other. */
export function FirstSteps({ view: { engine, signedIn }, go }: { view: AppView; go: (to: Place) => void }) {
  const { joining } = engine;
  const connected = engine.connection !== 'needs_code';
  const steps = [
    {
      title: say('Connect to the server'),
      text: joining.busy
        ? joining.digits
          ? say("Under 'Computers' on the server screens, accept the number {first} {second}.", { first: joining.digits.slice(0, 3), second: joining.digits.slice(3) })
          : say('Asking the server to connect.')
        : say('Enter the address of the server, and accept this computer on the server screens.'),
      done: connected,
      action: { label: joining.busy ? say('Show the connection') : say('Connect'), to: 'settings' as const },
    },
    {
      title: say('Add profiles to collect'),
      text: say('Choose the name of the Instagram account and the folder for its photos. Profiles that the server already has appear once you connect.'),
      done: false,
      action: { label: say('Add a profile'), to: 'new-profile' as const },
    },
    {
      title: say('Get new photos'),
      text: signedIn ? say('One button gets only the new photos.') : say('The first time, the login page of Instagram opens. Sign in there yourself, and collecting continues.'),
      done: false,
    },
  ];
  const now = steps.findIndex((step) => !step.done);
  return (
    <>
      {joining.problem && (
        <Notice tone="warn" title={say('It could not connect to the server')}>
          {joining.problem}
        </Notice>
      )}
      <ol className="first-steps" aria-label={say('First steps')}>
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
