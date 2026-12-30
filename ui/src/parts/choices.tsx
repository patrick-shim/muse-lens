import { Icon, type IconName } from '../base/icons';
import { radioKeys } from '../base/keys';
import { Tag } from './display';
import { say } from '../words/say';

/** Answers that each need a sentence. */
export function ChoiceCards<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: readonly {
    value: T;
    icon: IconName;
    title: string;
    text: string;
    recommended?: boolean;
  }[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      className="sui-choices"
      onKeyDown={radioKeys(
        options.map((o) => o.value),
        value,
        onChange,
      )}
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          className="sui-choice"
          aria-checked={option.value === value}
          tabIndex={option.value === value ? 0 : -1}
          onClick={() => onChange(option.value)}
        >
          <span>
            <Icon name={option.icon} />
          </span>
          <span>
            <b>
              {option.title} {option.recommended && <Tag tone="ok">{say('Recommended')}</Tag>}
            </b>
            <span className="sui-small sui-muted">{option.text}</span>
          </span>
        </button>
      ))}
    </div>
  );
}
