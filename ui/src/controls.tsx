import { useId, useRef } from 'react';
import type {
  ButtonHTMLAttributes,
  CSSProperties,
  InputHTMLAttributes,
  KeyboardEvent,
  PointerEvent,
} from 'react';
import { classes } from './classes';
import { Icon, type IconName } from './icons';
import { radioKeys } from './keys';

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  tone?: 'plain' | 'primary' | 'quiet' | 'danger';
  icon?: IconName;
};

export function Button({ tone = 'plain', icon, children, className, ...props }: ButtonProps) {
  return (
    <button
      type="button"
      data-tone={tone}
      {...props}
      className={classes('sui-button', className)}
    >
      {icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

/** A button that shows only a drawing. `label` is what it does, in words. */
export function IconButton({
  label,
  icon,
  tone = 'quiet',
  className,
  ...props
}: Omit<ButtonProps, 'children' | 'icon'> & { label: string; icon: IconName }) {
  return (
    <button
      type="button"
      data-tone={tone}
      data-icon-only=""
      aria-label={label}
      title={label}
      {...props}
      className={classes('sui-button', className)}
    >
      <Icon name={icon} />
    </button>
  );
}

export function Switch({
  label,
  checked,
  onChange,
  disabled = false,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      className="sui-switch"
      aria-label={label}
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <span />
    </button>
  );
}

/** A few answers side by side, one of them chosen. */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: readonly { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      className="sui-segmented"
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
          aria-checked={option.value === value}
          tabIndex={option.value === value ? 0 : -1}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

/** A labelled input. `problem` says what is wrong and what to do about it. */
export function TextField({
  label,
  hideLabel = false,
  icon,
  note,
  problem,
  raised = false,
  ...input
}: Omit<InputHTMLAttributes<HTMLInputElement>, 'className'> & {
  label: string;
  hideLabel?: boolean;
  icon?: IconName;
  note?: string;
  problem?: string;
  raised?: boolean;
}) {
  const id = useId();
  const noteId = `${id}-note`;
  const text = problem ?? note;
  return (
    <div className="sui-field">
      <label htmlFor={id} className={hideLabel ? 'sui-sr' : undefined}>
        {label}
      </label>
      <div
        className="sui-input"
        data-raised={raised ? '' : undefined}
        data-invalid={problem ? '' : undefined}
      >
        {icon && <Icon name={icon} />}
        <input
          id={id}
          aria-invalid={problem ? true : undefined}
          aria-describedby={text ? noteId : undefined}
          {...input}
        />
      </div>
      {text && (
        <p id={noteId} className="sui-field-note" data-invalid={problem ? '' : undefined}>
          {text}
        </p>
      )}
    </div>
  );
}

/** A value on a line, moved by dragging or with the arrow keys. */
export function DragLine({
  label,
  value,
  min,
  max,
  step = 1,
  atLeast = min,
  text,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  /** The lowest value that can be chosen, when the line starts below it. */
  atLeast?: number;
  text: (value: number) => string;
  onChange: (value: number) => void;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const clamp = (next: number) => {
    const stepped = min + Math.round((next - min) / step) * step;
    return Math.min(max, Math.max(atLeast, Number(stepped.toFixed(6))));
  };
  const set = (next: number) => {
    if (clamp(next) !== value) onChange(clamp(next));
  };
  const drag = (event: PointerEvent) => {
    const box = rail.current?.getBoundingClientRect();
    if (box && box.width > 0) set(min + ((event.clientX - box.left) / box.width) * (max - min));
  };
  const keys = (event: KeyboardEvent) => {
    const to = {
      ArrowRight: value + step,
      ArrowUp: value + step,
      ArrowLeft: value - step,
      ArrowDown: value - step,
      PageUp: value + step * 10,
      PageDown: value - step * 10,
      Home: atLeast,
      End: max,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    set(to);
  };
  const at = ((clamp(value) - min) / (max - min || 1)) * 100;
  return (
    <div
      className="sui-line"
      ref={rail}
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        drag(event);
      }}
      onPointerMove={(event) => {
        if (event.currentTarget.hasPointerCapture(event.pointerId)) drag(event);
      }}
    >
      <div className="sui-line-rail" />
      <div
        role="slider"
        tabIndex={0}
        className="sui-line-thumb"
        style={{ '--at': at } as CSSProperties}
        aria-label={label}
        aria-valuemin={atLeast}
        aria-valuemax={max}
        aria-valuenow={value}
        aria-valuetext={text(value)}
        onKeyDown={keys}
      >
        <Icon name="grip-vertical" />
        {text(value)}
      </div>
    </div>
  );
}
