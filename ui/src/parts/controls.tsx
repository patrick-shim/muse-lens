import { useId, useRef } from 'react';
import type {
  AnchorHTMLAttributes,
  ButtonHTMLAttributes,
  CSSProperties,
  InputHTMLAttributes,
  KeyboardEvent,
  PointerEvent,
  Ref,
  TextareaHTMLAttributes,
} from 'react';
import { classes } from '../base/classes';
import { Icon, type IconName } from '../base/icons';
import { radioKeys } from '../base/keys';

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

/** Looks like a button and leads to another page or a file. */
export function ButtonLink({ tone = 'plain', icon, children, className, ...props }: AnchorHTMLAttributes<HTMLAnchorElement> & Pick<ButtonProps, 'tone' | 'icon'>) {
  return (
    <a data-tone={tone} {...props} className={classes('sui-button', className)}>
      {icon && <Icon name={icon} />}
      {children}
    </a>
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
          data-first={input.autoFocus ? '' : undefined}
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

/** Several lines to write in. */
export function TextArea({ label, ...input }: Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, 'className' | 'aria-label'> & { label: string; ref?: Ref<HTMLTextAreaElement> }) {
  return <textarea className="sui-textarea" aria-label={label} {...input} />;
}

/** One of many answers, in the list of the system. */
export function Select<T extends string | number>({
  label,
  hideLabel = false,
  options,
  value,
  onChange,
  disabled = false,
}: {
  label: string;
  hideLabel?: boolean;
  options: readonly { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  const select = (
    <select
      className="sui-select"
      aria-label={hideLabel ? label : undefined}
      value={value}
      disabled={disabled}
      onChange={(event) => onChange(options[event.target.selectedIndex]!.value)}
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
  if (hideLabel) return select;
  return (
    <label className="sui-select-line">
      <span>{label}</span>
      {select}
    </label>
  );
}

/** A day and a time, in the calendar of the system. `value` is as in `2026-12-28T10:00`. */
export function TimeField({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  return <input className="sui-select" type="datetime-local" aria-label={label} value={value} onChange={(event) => onChange(event.target.value)} />;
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
