import { Fragment, useId, useState } from 'react';
import { Avatar } from './display';
import { TextField } from './controls';
import { Icon } from '../base/icons';
import { radioKeys } from '../base/keys';
import { say } from '../words/say';

export type PickerItem = {
  /** Unique, and what `onPick` gives back. */
  id: string;
  label: string;
  note?: string | undefined;
  avatar?: string | undefined;
  /** Stands for many, so it gets a drawing and not a letter. */
  group?: boolean;
  /** Work on it was stopped and can go on. */
  mark?: string | undefined;
  /** What it is told under. Items of one section follow each other. */
  section?: string | undefined;
};

const MANY = 8;

/**
 * One out of a list that can be long. Searches by itself when there are many. `locked` says
 * why nothing can be chosen now: a row that does nothing without a reason is a broken row.
 */
export function Picker({
  label,
  items,
  value,
  locked,
  onPick,
}: {
  label: string;
  items: readonly PickerItem[];
  value: string;
  locked?: string | undefined;
  onPick: (id: string) => void;
}) {
  const [search, setSearch] = useState('');
  const note = useId();
  const wanted = search.trim().replace(/^@/, '').normalize('NFC').toLowerCase();
  const shown = wanted ? items.filter((item) => item.label.normalize('NFC').toLowerCase().includes(wanted)) : items;
  const reachable = shown.some((item) => item.id === value) ? value : shown[0]?.id;
  return (
    <div className="sui-picker" data-locked={locked ? '' : undefined}>
      {locked && (
        <p id={note} className="sui-picker-note">
          <Icon name="lock" />
          {locked}
        </p>
      )}
      {items.length > MANY && (
        <TextField
          label={say('Find: {label}', { label })}
          hideLabel
          icon="search"
          placeholder={say('Find by name or folder')}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      )}
      <div
        className="sui-picker-list"
        role="radiogroup"
        aria-label={label}
        aria-describedby={locked ? note : undefined}
        onKeyDown={
          locked
            ? undefined
            : radioKeys(
                shown.map((item) => item.id),
                value,
                onPick,
              )
        }
      >
        {shown.map((item, index) => (
          <Fragment key={item.id}>
            {item.section && item.section !== shown[index - 1]?.section && <h3 className="sui-picker-section">{item.section}</h3>}
            <button
              type="button"
              role="radio"
              aria-checked={item.id === value}
              disabled={locked !== undefined && item.id !== value}
              tabIndex={item.id === reachable ? 0 : -1}
              onClick={() => !locked && item.id !== value && onPick(item.id)}
            >
              {item.group ? (
                <span className="sui-picker-group" aria-hidden="true">
                  <Icon name="users" />
                </span>
              ) : (
                <Avatar name={item.label} {...(item.avatar ? { src: item.avatar } : {})} size={40} />
              )}
              <span className="sui-picker-words">
                <b title={item.label}>{item.label}</b>
                {(item.mark || item.note) && (
                  <span>
                    {item.mark && <em>{item.mark}</em>}
                    {item.note}
                  </span>
                )}
              </span>
              <span className="sui-picker-check" aria-hidden="true">
                <Icon name="check" />
              </span>
            </button>
          </Fragment>
        ))}
        {shown.length === 0 && <p className="sui-picker-none">{say('No such name.')}</p>}
      </div>
    </div>
  );
}
