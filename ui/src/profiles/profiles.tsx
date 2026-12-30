import type { ReactNode } from 'react';
import { Switch } from '../parts/controls';
import { Avatar, PhotoStrip } from '../parts/display';
import { say } from '../words/say';

/**
 * One profile in a list. `photos` only on pages that open at home. `state` is what is
 * going on: words, a tag, a progress bar.
 */
export function ProfileRow({
  name,
  detail,
  avatar,
  photos,
  state,
  enabled,
  onEnabled,
  onOpen,
  end,
  selected = false,
  choosing,
}: {
  name: string;
  detail: string;
  avatar?: string;
  photos?: readonly string[];
  state?: ReactNode;
  enabled: boolean;
  /** Left out for a profile that cannot be switched, such as an archived one. */
  onEnabled?: (enabled: boolean) => void;
  onOpen: () => void;
  /** One more thing to do in the row, before its switch. */
  end?: ReactNode;
  selected?: boolean;
  /** Several are being chosen: the row is one of them or not, and opens nothing. */
  choosing?: { chosen: boolean; disabled: boolean } | undefined;
}) {
  return (
    <li
      className="sui-row"
      data-selected={selected ? '' : undefined}
      data-off={enabled ? undefined : ''}
    >
      <Avatar name={name} {...(avatar ? { src: avatar } : {})} size={52} />
      <button
        type="button"
        className="sui-row-open"
        onClick={onOpen}
        {...(choosing && { role: 'checkbox', 'aria-checked': choosing.chosen, disabled: choosing.disabled })}
      >
        <b>{name}</b>
        <span className="sui-small sui-muted">{detail}</span>
      </button>
      <div className="sui-row-middle">{photos && <PhotoStrip photos={photos} />}</div>
      <div className="sui-row-state">{state}</div>
      <div className="sui-row-end">
        {end}
        {onEnabled && <Switch label={say('Collect {name}', { name })} checked={enabled} onChange={onEnabled} />}
      </div>
    </li>
  );
}

export function ProfileList({ label, children }: { label: string; children: ReactNode }) {
  return (
    <ul className="sui-rows" aria-label={label}>
      {children}
    </ul>
  );
}
