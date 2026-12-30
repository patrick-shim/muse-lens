import { Avatar, Icon, IconButton, ORDERS, ProgressBar, count } from '../../../../../ui/src';
import type { ComputerView } from '../../shared/view';
import { ask } from '../parts/bridge';
import { say } from '../../shared/words/say';

/** This computer and the others beside each other: whom each collects from, and how far it is. */
export function Computers({ computers }: { computers: readonly ComputerView[] }) {
  return (
    <ul className="computers" aria-label={say('What each computer does')} data-count={computers.length}>
      {computers.map((one) => (
        <Computer key={one.id} {...one} />
      ))}
    </ul>
  );
}

function Computer({ id, takes, name, own, state, words, profile, folder, face, done, total }: ComputerView) {
  const who = folder ?? profile;
  return (
    <li data-own={own ? '' : undefined} data-state={state}>
      {profile ? (
        <Avatar name={profile} letter={folder} {...(face ? { src: face } : {})} size={44} />
      ) : (
        <span className="computer-mark" aria-hidden="true">
          <Icon name={state === 'away' ? 'power' : 'monitor'} />
        </span>
      )}
      <div>
        <p>
          <span className="computer-name">{name}</span>
          {own && <em>{say('This computer')}</em>}
          {who && <small title={words}>{words}</small>}
        </p>
        {who ? (
          <>
            <p>
              <b title={who}>{who}</b>
              <span className="computer-count">
                {total ? (
                  <>
                    <b>{count(done ?? 0)}</b> {say('/ {posts}', { posts: count(total) })}
                  </>
                ) : (
                  state === 'working' && say('Counting the posts')
                )}
              </span>
            </p>
            <ProgressBar still={state !== 'working'} label={say('Progress of {name}', { name })} {...(total ? { value: done ?? 0, max: total } : { value: 0 })} />
          </>
        ) : (
          <p>
            <small title={words}>{words}</small>
          </p>
        )}
      </div>
      {takes?.map((order) => (
        <IconButton key={order} icon={ORDERS[order].icon} label={`${name}: ${ORDERS[order].name}`} onClick={() => ask({ type: 'order-computer', computer: id, order })} />
      ))}
    </li>
  );
}
